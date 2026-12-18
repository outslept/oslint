use napi::{
    Env, Error, Result, Status, Task,
    bindgen_prelude::{AsyncTask, Either},
};
use napi_derive::napi;
use oxstyle::{
    ConfigPool, ErrorKind, IoError, LintError, LintFlags, LintSettings, LoadedConfig, ProjectError,
    RunCache, RunConfig, RunIgnores, RunInput, RunOutput, RunOverrides, RunRequest, Syntax,
    UsageError, absolute, file_kind::syntax_from_name, run, runner::FixMode,
};
use oxstyle_report::{
    ColorChoice, Deprecation, Fixable, FixedRule, Formatter,
    InvalidOptionWarning as ReportInvalidOption, LintResult as ReportLintResult,
    ParseError as ReportParseError, Report, RuleMetadata, Severity, Terminal,
    Warning as ReportWarning, WarningFix,
};
use serde_json::{Map, Value};
use std::{
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
};

/// Options controlling how `files` globs are expanded.
#[derive(Default)]
#[napi(object)]
pub struct GlobbyOptions {
    /// Enable brace expansion in glob patterns.
    pub brace_expansion: Option<bool>,
    /// Make glob matching case-sensitive.
    pub case_sensitive_match: Option<bool>,
    /// Match files and directories whose names start with a dot.
    pub dot: Option<bool>,
    /// Enable extended glob syntax.
    pub extglob: Option<bool>,
    /// Follow symbolic links while walking matched paths.
    pub follow_symbolic_links: Option<bool>,
    /// Glob pattern or patterns to ignore in addition to `ignorePattern`.
    pub ignore: Option<Either<String, Vec<String>>>,
}

/// Options accepted by `lint`, mirroring Stylelint's `LinterOptions`.
#[derive(Default)]
#[napi(object)]
pub struct LinterOptions {
    /// Files, directories or quoted globs to lint.
    pub files: Option<Either<String, Vec<String>>>,
    /// Options for the globby file walker.
    pub globby_options: Option<GlobbyOptions>,
    /// Store lint results in a cache file.
    pub cache: Option<bool>,
    /// Path to the cache file or directory.
    pub cache_location: Option<String>,
    /// Cache invalidation strategy: `"metadata"` or `"content"`.
    #[napi(ts_type = "CacheStrategy")]
    pub cache_strategy: Option<String>,
    /// In-memory source code to lint instead of files.
    pub code: Option<String>,
    /// Virtual filename for `code`, used for syntax and config overrides.
    pub code_filename: Option<String>,
    /// Inline Stylelint configuration object.
    #[napi(ts_type = "StylelintConfig")]
    pub config: Option<Value>,
    /// Path to an explicit Stylelint configuration file.
    pub config_file: Option<String>,
    /// Base directory for relative paths in the configuration.
    pub config_basedir: Option<String>,
    /// Working directory for resolving inputs and configuration.
    pub cwd: Option<String>,
    /// Ignore `stylelint-disable` comments.
    pub ignore_disables: Option<bool>,
    /// Path or paths to ignore files.
    pub ignore_path: Option<Either<String, Vec<String>>>,
    /// Glob pattern or patterns to ignore.
    pub ignore_pattern: Option<Either<String, Vec<String>>>,
    /// Report disable comments without a description.
    pub report_descriptionless_disables: Option<bool>,
    /// Report disable comments that suppress nothing.
    pub report_needless_disables: Option<bool>,
    /// Report disable comments for rules that are not enabled.
    pub report_invalid_scope_disables: Option<bool>,
    /// Report disable comments that are not scoped to a rule.
    pub report_unscoped_disables: Option<bool>,
    /// Maximum number of warnings tolerated before `maxWarningsExceeded` is reported.
    pub max_warnings: Option<u32>,
    /// Custom syntax name or module.
    pub custom_syntax: Option<String>,
    /// Built-in formatter used to render `report`.
    #[napi(ts_type = "FormatterName")]
    pub formatter: Option<String>,
    /// Whether to style `report` for a color terminal.
    pub color: Option<bool>,
    /// Do not ignore `node_modules` by default.
    pub disable_default_ignores: Option<bool>,
    /// Fix problems in place, or pass `"lax"` / `"strict"` for an explicit fix mode.
    #[napi(ts_type = "FixOption")]
    pub fix: Option<Either<bool, String>>,
    /// Attach edit info to warnings when not fixing.
    pub compute_edit_info: Option<bool>,
    /// Succeed when no files match.
    pub allow_empty_input: Option<bool>,
    /// Report only errors, not warnings.
    pub quiet: Option<bool>,
    /// Suppress deprecation warnings.
    pub quiet_deprecation_warnings: Option<bool>,
    /// Validate rule options while loading configuration.
    pub validate: Option<bool>,
    /// Suppress all warnings, Stylelint's `suppressAll` option.
    pub suppress_all: Option<bool>,
    /// Path to a Stylelint report-suppression file (`suppressLocation`).
    pub suppress_location: Option<String>,
    /// Rule names to suppress, Stylelint's `suppressRule` option.
    pub suppress_rule: Option<Vec<String>>,
}

/// Replacement text and source range for a fixable warning.
#[napi(object, object_from_js = false)]
pub struct EditInfo {
    /// Byte range `[start, end]` in the linted source where the fix applies.
    #[napi(ts_type = "TextRange")]
    pub range: Vec<u32>,
    /// Replacement text for the range.
    pub text: String,
}

/// One Stylelint-compatible lint warning.
#[napi(object, object_from_js = false)]
pub struct Warning {
    /// One-based line number at the start of the warning.
    pub line: u32,
    /// One-based column number at the start of the warning.
    pub column: u32,
    /// One-based line number at the end of the warning, when available.
    pub end_line: Option<u32>,
    /// One-based column number at the end of the warning, when available.
    pub end_column: Option<u32>,
    /// Fix edit attached when `computeEditInfo` is enabled.
    pub fix: Option<EditInfo>,
    /// Name of the rule that produced the warning.
    pub rule: String,
    /// Severity configured for the warning.
    #[napi(ts_type = "WarningSeverity")]
    pub severity: String,
    /// Warning text, including the `(rule)` suffix when Stylelint adds one.
    pub text: String,
    /// Documentation URL configured for the rule.
    pub url: Option<String>,
    /// Additional Stylelint warning category.
    #[napi(ts_type = "WarningStylelintType")]
    pub stylelint_type: Option<String>,
}

/// A Stylelint deprecation warning.
#[derive(Clone)]
#[napi(object, object_from_js = false)]
pub struct DeprecationWarning {
    /// Human-readable deprecation message.
    pub text: String,
    /// Optional reference URL for the deprecated feature.
    pub reference: Option<String>,
}

/// An invalid rule-option warning produced while validating configuration.
#[derive(Clone)]
#[napi(object, object_from_js = false)]
pub struct InvalidOptionWarning {
    /// Invalid-option warning text.
    pub text: String,
}

/// Input metadata for a CSS syntax error.
#[napi(object, object_from_js = false)]
pub struct CssSyntaxErrorInput {
    /// One-based column number of the syntax error.
    pub column: u32,
    /// Path of the file containing the syntax error, when known.
    pub file: Option<String>,
    /// One-based line number of the syntax error.
    pub line: u32,
    /// Full source text of the file that failed to parse.
    pub source: String,
}

/// A Stylelint-compatible `CssSyntaxError` parse error object.
#[napi(object, object_from_js = false)]
pub struct CssSyntaxError {
    /// Path of the file containing the syntax error, when known.
    pub file: Option<String>,
    /// Input metadata for the syntax error.
    pub input: CssSyntaxErrorInput,
    /// One-based line number of the syntax error.
    pub line: u32,
    /// One-based column number of the syntax error.
    pub column: u32,
    /// One-based end line of the syntax error, when available.
    pub end_line: Option<u32>,
    /// One-based end column of the syntax error, when available.
    pub end_column: Option<u32>,
    /// Full formatted error message.
    pub message: String,
    /// Error constructor name (`"CssSyntaxError"`).
    pub name: String,
    /// Short error reason.
    pub reason: String,
    /// Source text of the file that failed to parse.
    pub source: String,
}

/// Result for one linted file, mirroring Stylelint's `LintResult`.
#[napi(object, object_from_js = false)]
pub struct LintResult {
    /// Display path of the file, when known.
    pub source: Option<String>,
    /// Deprecation warnings reported for this file.
    pub deprecations: Vec<DeprecationWarning>,
    /// Invalid rule-option warnings reported for this file.
    pub invalid_option_warnings: Vec<InvalidOptionWarning>,
    /// Parse errors reported for this file.
    pub parse_errors: Vec<CssSyntaxError>,
    /// Whether this result contains an error-severity warning or invalid option.
    pub errored: bool,
    /// Warnings produced for this file.
    pub warnings: Vec<Warning>,
    /// `true` when the result was marked as ignored.
    pub ignored: Option<bool>,
    /// `true` when fixes were applied in place.
    pub autofixed: Option<bool>,
}

/// Summary reported when `maxWarnings` is exceeded.
#[napi(object, object_from_js = false)]
pub struct MaxWarningsExceeded {
    /// Configured warning limit.
    pub max_warnings: u32,
    /// Number of warnings found in the run.
    pub found_warnings: u32,
}

/// A range of lines reported by a needless/invalid disable report.
#[napi(object, object_from_js = false)]
pub struct DisableReportRange {
    /// Rule name associated with the reported range.
    pub rule: String,
    /// First line of the reported range.
    pub start: u32,
    /// Last line of the reported range, when available.
    pub end: Option<u32>,
}

/// Disable-report entries for one source file.
#[napi(object, object_from_js = false)]
pub struct DisableReportEntry {
    /// Source path of the reported file, when known.
    pub source: Option<String>,
    /// Reported ranges for this file.
    pub ranges: Vec<DisableReportRange>,
}

/// Metadata Stylelint exposes for each active rule.
#[napi(object, object_from_js = false)]
pub struct RuleMeta {
    /// Rule documentation URL.
    pub url: Option<String>,
    /// Whether the rule is deprecated.
    pub deprecated: Option<bool>,
    /// Whether the rule is fixable.
    pub fixable: Option<bool>,
}

/// The aggregate result of one lint run, mirroring Stylelint's `LinterResult`.
#[napi(object, object_from_js = false)]
pub struct LinterResult {
    /// Absolute working directory used for the run.
    pub cwd: String,
    /// Per-file lint results in input order.
    pub results: Vec<LintResult>,
    /// Whether any file result is errored.
    pub errored: bool,
    /// Rendered formatter output for the selected formatter.
    pub report: String,
    /// Fixed source code for in-memory `code` input, when fixing was requested.
    pub code: Option<String>,
    /// Summary of the `maxWarnings` check, when the limit was exceeded.
    pub max_warnings_exceeded: Option<MaxWarningsExceeded>,
    /// Reported needless/invalid disable comments.
    pub reported_disables: Vec<DisableReportEntry>,
    /// Effective color setting for the run.
    pub color: Option<bool>,
    /// Metadata for every active rule, keyed by rule name.
    pub rule_metadata: HashMap<String, RuleMeta>,
}

fn napi_error(error: ProjectError) -> Error {
    let status = match error.kind() {
        ErrorKind::Usage | ErrorKind::Config => Status::InvalidArg,
        ErrorKind::Io | ErrorKind::Lint => Status::GenericFailure,
    };
    Error::new(status, error.to_string())
}

fn usage_error(error: UsageError) -> Error {
    napi_error(ProjectError::Usage(error))
}

fn io_error(error: std::io::Error) -> Error {
    napi_error(ProjectError::Io(IoError::from_source(error)))
}

fn parse_custom_syntax(name: &str) -> Result<Syntax> {
    syntax_from_name(&name.trim().to_ascii_lowercase())
        .ok_or_else(|| usage_error(UsageError::UnsupportedCustomSyntax(name.to_owned())))
}

fn parse_fix_mode(mode: &str) -> Result<FixMode> {
    match mode {
        "strict" => Ok(FixMode::Strict),
        "lax" => Ok(FixMode::Lax),
        other => Err(usage_error(UsageError::InvalidFixMode(other.to_owned()))),
    }
}

fn fix_from_bool(on: bool) -> Option<FixMode> {
    on.then_some(FixMode::default())
}

// ------------------------------------------------------------------- linting

fn napi_result(result: ReportLintResult) -> LintResult {
    let warnings = result
        .warnings
        .into_iter()
        .map(|warning| Warning {
            line: u32::try_from(warning.line.unwrap_or(0)).unwrap_or(u32::MAX),
            column: u32::try_from(warning.column.unwrap_or(0)).unwrap_or(u32::MAX),
            end_line: warning
                .end_line
                .map(|value| u32::try_from(value).unwrap_or(u32::MAX)),
            end_column: warning
                .end_column
                .map(|value| u32::try_from(value).unwrap_or(u32::MAX)),
            fix: warning.fix.map(|fix| EditInfo {
                range: fix.range.to_vec(),
                text: fix.text,
            }),
            rule: warning.rule.unwrap_or_default(),
            severity: warning
                .severity
                .map_or_else(String::new, |severity| severity.as_str().to_owned()),
            text: warning.text,
            url: warning.url,
            stylelint_type: None,
        })
        .collect();
    let deprecations = result
        .deprecations
        .into_iter()
        .map(|deprecation| DeprecationWarning {
            text: deprecation.text,
            reference: deprecation.reference,
        })
        .collect();
    let invalid_option_warnings = result
        .invalid_option_warnings
        .into_iter()
        .map(|warning| InvalidOptionWarning { text: warning.text })
        .collect();
    LintResult {
        source: result.source,
        deprecations,
        invalid_option_warnings,
        // Parse errors are carried as warnings by the engine, as before; the
        // Stylelint-shaped parseErrors list stays empty.
        parse_errors: Vec::new(),
        errored: result.errored,
        warnings,
        ignored: result.ignored.then_some(true),
        autofixed: result.autofixed.then_some(true),
    }
}

fn napi_rule_metadata(metadata: HashMap<String, RuleMetadata>) -> HashMap<String, RuleMeta> {
    metadata
        .into_iter()
        .map(|(name, meta)| {
            (
                name,
                RuleMeta {
                    url: meta.url,
                    deprecated: meta.deprecated.then_some(true),
                    fixable: matches!(meta.fixable, Fixable::Yes).then_some(true),
                },
            )
        })
        .collect()
}

fn config_string(map: &Option<Map<String, Value>>, key: &str) -> Option<String> {
    map.as_ref()?.get(key)?.as_str().map(str::to_owned)
}

fn run_lint(options: LinterOptions) -> Result<LinterResult> {
    let process_cwd = std::env::current_dir().map_err(io_error)?;
    let cwd = match options.cwd.as_deref() {
        Some(dir) => absolute(&process_cwd, Path::new(dir)),
        None => process_cwd,
    };

    let config_map = match options.config {
        Some(Value::Object(map)) => Some(map),
        Some(_) => return Err(usage_error(UsageError::ConfigNotObject)),
        None => None,
    };

    if options.code.is_some() && options.files.is_some() {
        return Err(usage_error(UsageError::ConflictingInput));
    }
    if options.code.is_none() && options.files.is_none() {
        return Err(usage_error(UsageError::MissingInput));
    }

    let basedir_override = options
        .config_basedir
        .as_deref()
        .map(|dir| absolute(&cwd, Path::new(dir)));

    let ignore_paths: Vec<PathBuf> = match options.ignore_path {
        Some(Either::A(path)) => vec![PathBuf::from(path)],
        Some(Either::B(paths)) => paths.into_iter().map(PathBuf::from).collect(),
        None => Vec::new(),
    };
    let mut ignore_patterns: Vec<String> = match options.ignore_pattern {
        Some(Either::A(pattern)) => vec![pattern],
        Some(Either::B(patterns)) => patterns,
        None => Vec::new(),
    };
    if let Some(globby) = options.globby_options
        && let Some(ignore) = globby.ignore
    {
        match ignore {
            Either::A(pattern) => ignore_patterns.push(pattern),
            Either::B(patterns) => ignore_patterns.extend(patterns),
        }
    }
    let disable_default_ignores = options.disable_default_ignores.unwrap_or(false);

    let inline_custom_syntax = config_string(&config_map, "customSyntax");
    let patch = LintFlags {
        ignore_disables: options.ignore_disables,
        report_needless_disables: options.report_needless_disables,
        report_invalid_scope_disables: options.report_invalid_scope_disables,
        report_descriptionless_disables: options.report_descriptionless_disables,
        report_unscoped_disables: options.report_unscoped_disables,
        compute_edit_info: options.compute_edit_info,
    }
    .patch();
    let custom_syntax = match options.custom_syntax.or(inline_custom_syntax).as_deref() {
        Some(name) => Some(parse_custom_syntax(name)?),
        None => None,
    };
    let fix = match options.fix {
        Some(Either::A(flag)) => fix_from_bool(flag),
        Some(Either::B(ref mode)) => Some(parse_fix_mode(mode)?),
        None => None,
    };
    let settings = LintSettings {
        custom_syntax,
        quiet: options.quiet.unwrap_or(false),
        fix,
        compute_edit_info: options.compute_edit_info.unwrap_or(false),
    };

    let input = if let Some(source) = options.code {
        RunInput::Code {
            text: source,
            filename: options.code_filename.map(PathBuf::from),
        }
    } else {
        let paths: Vec<PathBuf> = match options.files {
            Some(Either::A(pattern)) if !pattern.is_empty() => vec![PathBuf::from(pattern)],
            Some(Either::A(_)) | None => Vec::new(),
            Some(Either::B(patterns)) => patterns
                .into_iter()
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .collect(),
        };
        RunInput::Files(paths)
    };
    let config = match config_map {
        Some(map) => RunConfig::Inline {
            value: Value::Object(map),
            basedir: basedir_override.clone(),
        },
        None => RunConfig::File {
            path: options.config_file.as_deref().map(PathBuf::from),
            basedir: basedir_override,
        },
    };
    let color = options.color;
    let output = run(RunRequest {
        cwd: cwd.clone(),
        input,
        config,
        patch,
        settings,
        overrides: RunOverrides {
            formatter: options.formatter,
            max_warnings: options.max_warnings.map(|max| max as usize),
            allow_empty_input: options.allow_empty_input,
            cache: options.cache,
            validate: options.validate,
        },
        default_formatter: Formatter::Json,
        ignores: RunIgnores {
            paths: ignore_paths,
            patterns: ignore_patterns,
            default_ignores: !disable_default_ignores,
        },
        cache: RunCache {
            location: options.cache_location,
            strategy: options.cache_strategy,
        },
        abort_on_config_error: false,
    })
    .map_err(napi_error)?;

    let RunOutput {
        formatter,
        files,
        fixed_code,
        max_warnings_exceeded,
        ..
    } = output;
    let report = Report::from_run_files(files);
    let max_warnings_exceeded = max_warnings_exceeded.map(|max| MaxWarningsExceeded {
        max_warnings: u32::try_from(max.max_warnings).unwrap_or(u32::MAX),
        found_warnings: u32::try_from(max.found_warnings).unwrap_or(u32::MAX),
    });
    // `errored` ignores `maxWarningsExceeded`.
    let errored = report.errored();
    let report_text = report.render(
        formatter,
        &cwd,
        Terminal::detect(),
        color.map_or(ColorChoice::Auto, ColorChoice::from),
    );
    let results = report.results.into_iter().map(napi_result).collect();
    let rule_metadata = napi_rule_metadata(report.rule_metadata);

    Ok(LinterResult {
        cwd: cwd.display().to_string(),
        results,
        errored,
        report: report_text,
        code: fixed_code,
        max_warnings_exceeded,
        reported_disables: Vec::new(),
        color,
        rule_metadata,
    })
}

pub struct LintTask {
    options: Option<LinterOptions>,
}

impl Task for LintTask {
    type Output = LinterResult;
    type JsValue = LinterResult;

    fn compute(&mut self) -> Result<Self::Output> {
        run_lint(self.options.take().unwrap_or_default())
    }

    fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(output)
    }
}

#[napi(js_name = "__runCli", skip_typescript, strict, catch_unwind)]
pub fn run_cli(args: Vec<String>) -> u32 {
    u32::from(oxstyle_cli::run(args.into_iter().map(OsString::from)))
}

/// Resolves the effective configuration for a file as JSON, backing `resolveConfig`
/// in the Node wrapper. `None` means no configuration applies.
#[napi(js_name = "__resolveConfigJson", skip_typescript, catch_unwind)]
pub fn resolve_config_json(
    file_path: Option<String>,
    options: Option<Value>,
) -> Result<Option<String>> {
    let Some(file_path) = file_path.filter(|path| !path.is_empty()) else {
        return Ok(None);
    };
    let options_map = options.as_ref().and_then(Value::as_object);
    let get_string = |key: &str| {
        options_map
            .and_then(|map| map.get(key))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let process_cwd = std::env::current_dir().map_err(io_error)?;
    let cwd = get_string("cwd").map_or_else(
        || process_cwd.clone(),
        |dir| absolute(&process_cwd, Path::new(&dir)),
    );
    let config_file = get_string("configFile");
    let config_basedir = get_string("configBasedir").map(|dir| absolute(&cwd, Path::new(&dir)));
    let inline = options_map
        .and_then(|map| map.get("config"))
        .filter(|value| !value.is_null())
        .cloned();
    let file = absolute(&cwd, Path::new(&file_path));
    let patch = oxstyle::LintPatch::default();
    let value = if let Some(config) = inline {
        let base = config_basedir.clone().unwrap_or_else(|| cwd.clone());
        let loaded = LoadedConfig::from_json_with_cwd(config, &base, &cwd, patch)
            .map_err(|error| napi_error(error.into()))?;
        loaded.config().print_value(&file)
    } else {
        let mut pool = ConfigPool::with_config_basedir(
            config_file.as_deref().map(Path::new),
            &cwd,
            patch,
            config_basedir.as_deref(),
        );
        let directory = file.parent().map_or_else(|| cwd.clone(), Path::to_path_buf);
        let Some(index) = pool
            .maybe_config_index(&directory, &file)
            .map_err(|error| napi_error(error.into()))?
        else {
            return Ok(None);
        };
        pool.configs()[index].config().print_value(&file)
    };
    serde_json::to_string(&value).map(Some).map_err(|error| {
        napi_error(ProjectError::Lint(LintError::Serialization(
            error.to_string(),
        )))
    })
}

fn json_number(value: &Value, key: &str) -> Option<usize> {
    value.get(key).and_then(Value::as_u64).map(|n| n as usize)
}

/// Formats the Stylelint-compatible result objects from JavaScript. The Node wrapper
/// exposes this through `formatters.<name>` promises.
#[napi(js_name = "format", skip_typescript, catch_unwind)]
pub fn format_lint_report(
    formatter: String,
    results: Value,
    return_value: Value,
) -> Result<String> {
    let formatter = Formatter::from_name(&formatter)
        .ok_or_else(|| napi_error(ProjectError::Lint(LintError::UnknownFormatter)))?;
    let results = results
        .as_array()
        .ok_or_else(|| usage_error(UsageError::InvalidResults))?;

    let mut parsed = Vec::with_capacity(results.len());
    for result in results {
        let warnings = result
            .get("warnings")
            .and_then(Value::as_array)
            .map(|warnings| {
                warnings
                    .iter()
                    .map(|warning| {
                        let fix = warning.get("fix").and_then(|fix| {
                            let range = fix.get("range")?.as_array()?;
                            Some(WarningFix {
                                range: [
                                    u32::try_from(range.first()?.as_u64()?).ok()?,
                                    u32::try_from(range.get(1)?.as_u64()?).ok()?,
                                ],
                                text: fix.get("text")?.as_str()?.to_owned(),
                            })
                        });
                        ReportWarning {
                            line: json_number(warning, "line"),
                            column: json_number(warning, "column"),
                            end_line: json_number(warning, "endLine"),
                            end_column: json_number(warning, "endColumn"),
                            fix,
                            rule: warning
                                .get("rule")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                            severity: warning
                                .get("severity")
                                .and_then(Value::as_str)
                                .map(Severity::from_name),
                            text: warning
                                .get("text")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_owned(),
                            url: warning
                                .get("url")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let deprecations = result
            .get("deprecations")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        Some(Deprecation {
                            text: item.get("text")?.as_str()?.to_owned(),
                            reference: item
                                .get("reference")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let invalid_option_warnings = result
            .get("invalidOptionWarnings")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        Some(ReportInvalidOption {
                            text: item.get("text")?.as_str()?.to_owned(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let parse_errors = result
            .get("parseErrors")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        Some(ReportParseError {
                            line: json_number(item, "line"),
                            column: json_number(item, "column"),
                            stylelint_type: item.get("stylelintType")?.as_str()?.to_owned(),
                            text: item.get("text")?.as_str()?.to_owned(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let fixed_rules = result
            .get("_postcssResult")
            .and_then(|postcss| postcss.get("stylelint"))
            .and_then(|stylelint| stylelint.get("fixersData"))
            .and_then(Value::as_object)
            .map(|data| {
                data.iter()
                    .filter_map(|(rule, count)| {
                        let count = usize::try_from(count.as_u64()?).ok()?;
                        (count != 0).then_some(FixedRule {
                            rule: rule.clone(),
                            count,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        parsed.push(ReportLintResult {
            source: result
                .get("source")
                .and_then(Value::as_str)
                .map(str::to_owned),
            deprecations,
            invalid_option_warnings,
            parse_errors,
            errored: result
                .get("errored")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            warnings,
            fixed_rules,
            ignored: result
                .get("ignored")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            autofixed: result
                .get("autofixed")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        });
    }

    let rule_metadata: HashMap<String, RuleMetadata> = return_value
        .get("ruleMetadata")
        .and_then(Value::as_object)
        .map(|metadata| {
            metadata
                .iter()
                .map(|(name, meta)| {
                    let fixable = match meta.get("fixable") {
                        Some(Value::Bool(true)) => Fixable::Yes,
                        Some(Value::Bool(false)) | Some(Value::Null) | None => Fixable::No,
                        Some(Value::Number(number)) => {
                            if number.as_f64().is_some_and(|number| number != 0.0) {
                                Fixable::TruthyOnly
                            } else {
                                Fixable::No
                            }
                        }
                        Some(Value::String(text)) => {
                            if text.is_empty() {
                                Fixable::No
                            } else {
                                Fixable::TruthyOnly
                            }
                        }
                        Some(Value::Array(_) | Value::Object(_)) => Fixable::TruthyOnly,
                    };
                    (
                        name.clone(),
                        RuleMetadata {
                            url: meta.get("url").and_then(Value::as_str).map(str::to_owned),
                            deprecated: meta
                                .get("deprecated")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            fixable,
                        },
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let cwd = return_value
        .get("cwd")
        .and_then(Value::as_str)
        .filter(|cwd| !cwd.is_empty())
        .map(PathBuf::from);
    let process_cwd = std::env::current_dir().map_err(io_error)?;
    let cwd_path = cwd.as_deref().unwrap_or(&process_cwd);
    let color = return_value
        .get("color")
        .and_then(Value::as_bool)
        .map_or(ColorChoice::Auto, ColorChoice::from);
    let report = Report {
        results: parsed,
        rule_metadata,
    };
    Ok(report.render(formatter, cwd_path, Terminal::detect(), color))
}

/// Lint CSS, SCSS, Sass or Less code or files.
///
/// The returned promise resolves to a Stylelint-compatible `LinterResult`.
/// Pass either `code` for in-memory source or `files` for files, directories and
/// globs; configuration can be supplied inline with `config` or through
/// `configFile` and config discovery.
///
/// Errors from invalid options, missing input or configuration failures reject
/// the promise with a Node-API error whose `code` is `InvalidArg` or
/// `GenericFailure`.
#[napi(catch_unwind, ts_return_type = "Promise<LinterResult>")]
pub fn lint(options: Option<LinterOptions>) -> AsyncTask<LintTask> {
    AsyncTask::new(LintTask { options })
}
