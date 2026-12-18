//! Shared lint-run orchestration for the CLI, Node API and embedders.
//!
//! This is the application service above the individual primitives in
//! [`super`]: it resolves option precedence from the config and overrides,
//! discovers configs, applies ignores and the file cache, lints code or files,
//! and returns canonical per-file results plus the config issues the caller
//! decides how to present.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{
    FileCache, Ignores, LintError, LintSettings, Linted, ProjectError, UsageError, absolute,
    lint_files_cached, lint_source,
};
use crate::{
    config::{ConfigPool, LoadedConfig},
    diagnostic::Issue,
    lint::LintPatch,
};

const DEFAULT_CACHE_STRATEGY: &str = "metadata";
const DEFAULT_CODE_LABEL: &str = "<input css 1>";

/// The built-in report formatter selected by a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formatter {
    Compact,
    Json,
    String,
    Tap,
    Unix,
    Verbose,
}

impl Formatter {
    /// Resolves a `--formatter` value.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "compact" => Some(Self::Compact),
            "json" => Some(Self::Json),
            "string" => Some(Self::String),
            "tap" => Some(Self::Tap),
            "unix" => Some(Self::Unix),
            "verbose" => Some(Self::Verbose),
            _ => None,
        }
    }

    /// The message reported when `--formatter` names nothing known. The CLI prints it
    /// without Node's stack trace (D21).
    #[must_use]
    pub fn invalid_option_message() -> &'static str {
        "You must use a valid formatter option: \"compact\", \"json\", \"string\", \"tap\", \"unix\", \"verbose\" or a function"
    }
}

impl std::str::FromStr for Formatter {
    type Err = UnknownFormatter;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::from_name(name).ok_or(UnknownFormatter)
    }
}

/// The error returned when a formatter name is not one of the six built-ins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnknownFormatter;

impl std::fmt::Display for UnknownFormatter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(Formatter::invalid_option_message())
    }
}

impl std::error::Error for UnknownFormatter {}

/// What a run lints.
#[derive(Debug)]
pub enum RunInput {
    /// In-memory code, optionally associated with a virtual filename.
    Code {
        text: String,
        filename: Option<PathBuf>,
    },
    /// Files, directories or globs, resolved by the ignore matcher and walker.
    Files(Vec<PathBuf>),
}

/// Where the configuration comes from.
#[derive(Debug)]
pub enum RunConfig {
    /// An explicit config file or config discovery starting at `cwd`.
    File {
        path: Option<PathBuf>,
        basedir: Option<PathBuf>,
    },
    /// An inline config object, resolved against `basedir` or `cwd`.
    Inline {
        value: Value,
        basedir: Option<PathBuf>,
    },
}

/// Frontend option overrides that beat the config file (`override > config > default`).
#[derive(Debug, Default)]
pub struct RunOverrides {
    pub formatter: Option<String>,
    pub max_warnings: Option<usize>,
    pub allow_empty_input: Option<bool>,
    pub cache: Option<bool>,
    pub validate: Option<bool>,
}

/// Run-wide ignore inputs.
#[derive(Debug)]
pub struct RunIgnores {
    pub paths: Vec<PathBuf>,
    pub patterns: Vec<String>,
    pub default_ignores: bool,
}

impl Default for RunIgnores {
    fn default() -> Self {
        Self {
            paths: Vec::new(),
            patterns: Vec::new(),
            default_ignores: true,
        }
    }
}

/// File cache inputs.
#[derive(Debug, Default)]
pub struct RunCache {
    pub location: Option<String>,
    pub strategy: Option<String>,
}

/// One complete lint run request.
#[derive(Debug)]
pub struct RunRequest {
    pub cwd: PathBuf,
    pub input: RunInput,
    pub config: RunConfig,
    pub patch: LintPatch,
    pub settings: LintSettings,
    pub overrides: RunOverrides,
    pub default_formatter: Formatter,
    pub ignores: RunIgnores,
    pub cache: RunCache,
    /// Abort before linting (and before fixing) when an error config issue is found
    /// and validation is enabled. The CLI uses this; the Node API reports issues per file.
    pub abort_on_config_error: bool,
}

/// One config issue with the config file it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunConfigIssue {
    /// `None` for inline or preset configs.
    pub config_path: Option<PathBuf>,
    pub issue: Issue,
}

/// One file's lint result.
#[derive(Debug)]
pub struct RunFile {
    /// The display label the result and formatters use as `source`.
    pub source: String,
    /// `None` when the config's `ignoreFiles` exclude the file.
    pub linted: Option<Linted>,
    /// Config issues reported as `invalidOptionWarnings` when validation is enabled.
    pub invalid_option_warnings: Vec<String>,
}

/// Summary of the effective `maxWarnings` check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaxWarningsExceeded {
    pub max_warnings: usize,
    pub found_warnings: usize,
}

/// The result of one lint run.
#[derive(Debug)]
pub struct RunOutput {
    pub cwd: PathBuf,
    pub formatter: Formatter,
    pub files: Vec<RunFile>,
    /// The fixed text for a [`RunInput::Code`] run, when fixing was requested.
    pub fixed_code: Option<String>,
    /// Config issues from every config loaded for the run.
    pub config_issues: Vec<RunConfigIssue>,
    /// Set when [`RunRequest::abort_on_config_error`] stopped the run before linting.
    pub config_error_path: Option<PathBuf>,
    pub max_warnings_exceeded: Option<MaxWarningsExceeded>,
}

#[derive(Default)]
struct Globals {
    formatter: Option<String>,
    max_warnings: Option<usize>,
    allow_empty_input: Option<bool>,
    cache: Option<bool>,
    validate: Option<bool>,
}

fn globals(config: &LoadedConfig) -> Globals {
    let config = config.config();
    Globals {
        formatter: config.formatter().map(str::to_owned),
        max_warnings: config.max_warnings(),
        allow_empty_input: config.allow_empty_input(),
        cache: config.cache(),
        validate: config.validate(),
    }
}

fn config_issues(inline: Option<&LoadedConfig>, pool: &ConfigPool) -> Vec<RunConfigIssue> {
    let mut issues = Vec::new();
    if let Some(config) = inline {
        issues.extend(config.issues().iter().cloned().map(|issue| RunConfigIssue {
            config_path: config.path().map(Path::to_path_buf),
            issue,
        }));
    }
    for config in pool.configs() {
        let config_path = config.path().map(Path::to_path_buf);
        issues.extend(config.issues().iter().cloned().map(|issue| RunConfigIssue {
            config_path: config_path.clone(),
            issue,
        }));
    }
    issues
}

fn first_config_error(issues: &[RunConfigIssue], validate: bool, abort: bool) -> Option<PathBuf> {
    if !validate || !abort {
        return None;
    }
    issues.iter().find_map(|entry| {
        (entry.issue.is_error() && entry.config_path.is_some())
            .then(|| entry.config_path.clone())
            .flatten()
    })
}

fn invalid_warnings(config: &LoadedConfig, validate: bool) -> Vec<String> {
    if validate {
        config.issues().iter().map(ToString::to_string).collect()
    } else {
        Vec::new()
    }
}

/// Runs one lint request through config discovery, ignores, cache and linting.
///
/// # Errors
///
/// Returns [`ProjectError`] for invalid options, missing or unreadable configs,
/// file walk/cache failures and missing inputs. Config *issues* are returned in
/// [`RunOutput::config_issues`] so each frontend can present them in its own shape.
pub fn run(request: RunRequest) -> Result<RunOutput, ProjectError> {
    let RunRequest {
        cwd,
        input,
        config,
        patch,
        settings,
        overrides,
        default_formatter,
        ignores: ignore_options,
        cache: cache_options,
        abort_on_config_error,
    } = request;

    let (inline, config_file, config_basedir) = match config {
        RunConfig::Inline { value, basedir } => {
            if !value.is_object() {
                return Err(ProjectError::Usage(UsageError::ConfigNotObject));
            }
            let base = basedir.map_or_else(|| cwd.clone(), |dir| absolute(&cwd, &dir));
            let loaded = LoadedConfig::from_json_with_cwd(value, &base, &cwd, patch.clone())?;
            (Some(loaded), None, None)
        }
        RunConfig::File { path, basedir } => (None, path, basedir.map(|dir| absolute(&cwd, &dir))),
    };

    let mut pool = ConfigPool::with_config_basedir(
        config_file.as_deref(),
        &cwd,
        patch.clone(),
        config_basedir.as_deref(),
    );

    let globals = match &inline {
        Some(config) => globals(config),
        None => match pool.maybe_config_index(&cwd, &cwd)? {
            Some(index) => globals(&pool.configs()[index]),
            None => Globals::default(),
        },
    };

    let formatter = match overrides.formatter.or(globals.formatter) {
        Some(name) => {
            Formatter::from_name(&name).ok_or(ProjectError::Lint(LintError::UnknownFormatter))?
        }
        None => default_formatter,
    };
    let max_warnings = overrides.max_warnings.or(globals.max_warnings);
    let allow_empty_input = overrides
        .allow_empty_input
        .or(globals.allow_empty_input)
        .unwrap_or(false);
    let use_cache = overrides.cache.or(globals.cache).unwrap_or(false);
    let validate = overrides.validate.or(globals.validate).unwrap_or(true);
    let cache_strategy = cache_options
        .strategy
        .as_deref()
        .unwrap_or(DEFAULT_CACHE_STRATEGY);
    let mut file_cache = FileCache::new(cache_options.location.as_deref(), cache_strategy, &cwd)?;
    if !use_cache {
        file_cache.destroy();
    }
    let ignores = Ignores::new(
        &cwd,
        &ignore_options.paths,
        &ignore_options.patterns,
        ignore_options.default_ignores,
    )?;

    let mut files = Vec::new();
    let mut fixed_code = None;
    let mut reported_issues = Vec::new();
    let mut config_error_path = None;

    match input {
        RunInput::Code { text, filename } => {
            let path = filename.map(|name| absolute(&cwd, &name));
            let label = path.as_ref().map_or_else(
                || DEFAULT_CODE_LABEL.to_owned(),
                |path| path.display().to_string(),
            );
            // Run-wide ignores win before any config lookup and do not report config issues.
            if !path
                .as_ref()
                .is_some_and(|path| ignores.ignores_path_only(path))
            {
                let search_dir = path.as_deref().and_then(Path::parent).unwrap_or(&cwd);
                let subject = path.as_deref().unwrap_or(&cwd);
                let config = match &inline {
                    Some(config) => config,
                    None => {
                        let index = pool.config_index(search_dir, subject)?;
                        &pool.configs()[index]
                    }
                };
                reported_issues = config_issues(inline.as_ref(), &pool);
                config_error_path =
                    first_config_error(&reported_issues, validate, abort_on_config_error);
                if config_error_path.is_none()
                    && !path
                        .as_ref()
                        .is_some_and(|path| ignores.ignores_input(path, config))
                {
                    let invalid_option_warnings = invalid_warnings(config, validate);
                    let linted = lint_source(&text, path.as_deref(), config, settings);
                    fixed_code = linted.fixed.clone();
                    files.push(RunFile {
                        source: label,
                        linted: Some(linted),
                        invalid_option_warnings,
                    });
                }
            }
        }
        RunInput::Files(paths) => {
            if paths.is_empty() {
                if !allow_empty_input {
                    return Err(ProjectError::Usage(UsageError::MissingInput));
                }
                lint_files_cached(&[], &[], settings, &mut file_cache, use_cache)?;
                reported_issues = config_issues(inline.as_ref(), &pool);
                config_error_path =
                    first_config_error(&reported_issues, validate, abort_on_config_error);
            } else {
                let matched = ignores.list_files(&paths, &cwd, allow_empty_input)?;
                let mut inputs = Vec::with_capacity(matched.len());
                for path in matched {
                    let index = if inline.is_some() {
                        0
                    } else {
                        pool.config_index(path.parent().unwrap_or(&cwd), &path)?
                    };
                    inputs.push((path, index));
                }
                reported_issues = config_issues(inline.as_ref(), &pool);
                config_error_path =
                    first_config_error(&reported_issues, validate, abort_on_config_error);
                if config_error_path.is_none() {
                    let configs: &[LoadedConfig] = match &inline {
                        Some(config) => std::slice::from_ref(config),
                        None => pool.configs(),
                    };
                    let statuses: Vec<Vec<String>> = if validate {
                        configs
                            .iter()
                            .map(|config| invalid_warnings(config, validate))
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let linted =
                        lint_files_cached(&inputs, configs, settings, &mut file_cache, use_cache)?;
                    for ((path, index), linted) in inputs.into_iter().zip(linted) {
                        let source = path.display().to_string();
                        match linted {
                            Some(linted) => files.push(RunFile {
                                source,
                                linted: Some(linted),
                                invalid_option_warnings: if validate {
                                    statuses.get(index).cloned().unwrap_or_default()
                                } else {
                                    Vec::new()
                                },
                            }),
                            None => files.push(RunFile {
                                source,
                                linted: None,
                                invalid_option_warnings: Vec::new(),
                            }),
                        }
                    }
                }
            }
        }
    }

    let found_warnings = files
        .iter()
        .filter_map(|file| file.linted.as_ref())
        .map(|linted| linted.warnings.len())
        .sum();
    let max_warnings_exceeded = max_warnings.and_then(|max| {
        (found_warnings > max).then_some(MaxWarningsExceeded {
            max_warnings: max,
            found_warnings,
        })
    });

    Ok(RunOutput {
        cwd,
        formatter,
        files,
        fixed_code,
        config_issues: reported_issues,
        config_error_path,
        max_warnings_exceeded,
    })
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    use serde_json::json;

    use super::*;
    use crate::{lint::LintPatch, project::runner::FixMode};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("oxstyle-run-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn request(cwd: &Path, input: RunInput, config: RunConfig) -> RunRequest {
        RunRequest {
            cwd: cwd.to_path_buf(),
            input,
            config,
            patch: LintPatch::default(),
            settings: LintSettings::default(),
            overrides: RunOverrides::default(),
            default_formatter: Formatter::String,
            ignores: RunIgnores::default(),
            cache: RunCache::default(),
            abort_on_config_error: false,
        }
    }

    #[test]
    fn run_code_lints_fixes_and_returns_labels() {
        let dir = TempDir::new("code");
        let mut request = request(
            dir.path(),
            RunInput::Code {
                text: "a { color: #ffffff; }".into(),
                filename: None,
            },
            RunConfig::Inline {
                value: json!({"rules": {"color-hex-length": "short"}}),
                basedir: None,
            },
        );
        request.settings.fix = Some(FixMode::Strict);

        let output = run(request).unwrap();
        assert_eq!(output.files.len(), 1);
        let file = &output.files[0];
        assert_eq!(file.source, "<input css 1>");
        let linted = file.linted.as_ref().unwrap();
        assert!(linted.autofixed);
        assert!(linted.warnings.is_empty());
        assert_eq!(output.fixed_code.as_deref(), Some("a { color: #fff; }"));
    }

    #[test]
    fn run_files_uses_adjacent_config_and_marks_config_ignored_files() {
        let dir = TempDir::new("files");
        fs::write(
            dir.path().join(".stylelintrc.json"),
            r#"{"rules":{"color-no-hex":true},"ignoreFiles":["ignored.css"]}"#,
        )
        .unwrap();
        fs::write(dir.path().join("a.css"), "a { color: #fff; }").unwrap();
        fs::write(dir.path().join("ignored.css"), "a { color: #fff; }").unwrap();

        let output = run(request(
            dir.path(),
            RunInput::Files(vec![PathBuf::from("*.css")]),
            RunConfig::File {
                path: None,
                basedir: None,
            },
        ))
        .unwrap();

        assert_eq!(output.files.len(), 2);
        let file = |name: &str| {
            output
                .files
                .iter()
                .find(|file| file.source == dir.path().join(name).display().to_string())
                .unwrap_or_else(|| panic!("missing result for {name}"))
        };
        let ignored = file("ignored.css");
        assert!(ignored.linted.is_none());
        let linted = file("a.css").linted.as_ref().unwrap();
        assert_eq!(linted.warnings.len(), 1);
        assert_eq!(linted.warnings[0].rule, "color-no-hex");
    }

    #[test]
    fn run_errors_carry_the_domain_kind() {
        use crate::ErrorKind;

        let dir = TempDir::new("error-kinds");
        let code = || RunInput::Code {
            text: "a {}".into(),
            filename: None,
        };
        let inline = || RunConfig::Inline {
            value: json!({}),
            basedir: None,
        };

        let error = run(request(
            dir.path(),
            code(),
            RunConfig::Inline {
                value: json!([]),
                basedir: None,
            },
        ))
        .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Usage);

        let error = run(request(dir.path(), RunInput::Files(Vec::new()), inline())).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Usage);

        let mut unknown_formatter = request(dir.path(), code(), inline());
        unknown_formatter.overrides.formatter = Some("nope".into());
        let error = run(unknown_formatter).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Lint);
        assert_eq!(
            error.to_string(),
            crate::project::Formatter::invalid_option_message()
        );

        let error = run(request(
            dir.path(),
            code(),
            RunConfig::File {
                path: None,
                basedir: None,
            },
        ))
        .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Config);
    }

    #[test]
    fn run_config_errors_abort_or_become_invalid_option_warnings() {
        let dir = TempDir::new("config-errors");
        let config = dir.path().join(".stylelintrc.json");
        fs::write(&config, r#"{"rules":{"not-a-rule":true}}"#).unwrap();
        let code = || RunInput::Code {
            text: "a {}".into(),
            filename: None,
        };
        let config_input = || RunConfig::File {
            path: None,
            basedir: None,
        };

        let mut abort = request(dir.path(), code(), config_input());
        abort.abort_on_config_error = true;
        let output = run(abort).unwrap();
        assert_eq!(output.config_error_path.as_deref(), Some(config.as_path()));
        assert!(output.files.is_empty());
        assert!(output.config_issues.iter().any(
            |entry| entry.issue.is_error() && entry.issue.to_string().contains("Unknown rule")
        ));

        let output = run(request(dir.path(), code(), config_input())).unwrap();
        assert!(output.config_error_path.is_none());
        assert_eq!(output.files.len(), 1);
        assert!(
            output.files[0]
                .invalid_option_warnings
                .iter()
                .any(|warning| warning.contains("Unknown rule"))
        );
    }
}
