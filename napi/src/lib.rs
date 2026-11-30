use napi::{
    Env, Error, Result, Status, Task,
    bindgen_prelude::{AsyncTask, Either},
};
use napi_derive::napi;
use oslint::{
    Syntax,
    cli::{Gitignore, absolute, default_ignored, ignore_matcher, ignored_by, resolve_files},
    config::Config,
    edit_info, fix_from_pass, lint_once,
    rules::{build_rules, is_known_rule},
    syntax_for_path,
};
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, hash_map::Entry},
    ffi::OsString,
    fmt::{Display, Write as _},
    fs,
    path::{Path, PathBuf},
};

#[derive(Default)]
#[napi(object)]
pub struct GlobbyOptions {
    pub brace_expansion: Option<bool>,
    pub case_sensitive_match: Option<bool>,
    pub dot: Option<bool>,
    pub extglob: Option<bool>,
    pub follow_symbolic_links: Option<bool>,
    pub ignore: Option<Either<String, Vec<String>>>,
}

#[derive(Default)]
#[napi(object)]
pub struct LinterOptions {
    pub files: Option<Either<String, Vec<String>>>,
    pub globby_options: Option<GlobbyOptions>,
    pub cache: Option<bool>,
    pub cache_location: Option<String>,
    pub cache_strategy: Option<String>,
    pub code: Option<String>,
    pub code_filename: Option<String>,
    #[napi(ts_type = "Record<string, unknown>")]
    pub config: Option<Value>,
    pub config_file: Option<String>,
    pub config_basedir: Option<String>,
    pub cwd: Option<String>,
    pub ignore_disables: Option<bool>,
    pub ignore_path: Option<Either<String, Vec<String>>>,
    pub ignore_pattern: Option<Either<String, Vec<String>>>,
    pub report_descriptionless_disables: Option<bool>,
    pub report_needless_disables: Option<bool>,
    pub report_invalid_scope_disables: Option<bool>,
    pub report_unscoped_disables: Option<bool>,
    pub max_warnings: Option<u32>,
    pub custom_syntax: Option<String>,
    #[napi(ts_type = "'compact' | 'json' | 'string' | 'tap' | 'unix' | 'verbose'")]
    pub formatter: Option<String>,
    pub color: Option<bool>,
    pub disable_default_ignores: Option<bool>,
    #[napi(ts_type = "boolean | 'lax' | 'strict'")]
    pub fix: Option<Either<bool, String>>,
    pub compute_edit_info: Option<bool>,
    pub allow_empty_input: Option<bool>,
    pub quiet: Option<bool>,
    pub quiet_deprecation_warnings: Option<bool>,
    pub validate: Option<bool>,
    pub suppress_all: Option<bool>,
    pub suppress_location: Option<String>,
    pub suppress_rule: Option<Vec<String>>,
}

#[napi(object, object_from_js = false)]
pub struct EditInfo {
    #[napi(ts_type = "[number, number]")]
    pub range: Vec<u32>,
    pub text: String,
}

#[napi(object, object_from_js = false)]
pub struct Warning {
    pub line: u32,
    pub column: u32,
    pub end_line: Option<u32>,
    pub end_column: Option<u32>,
    pub fix: Option<EditInfo>,
    pub rule: String,
    #[napi(ts_type = "'warning' | 'error'")]
    pub severity: String,
    pub text: String,
    pub url: Option<String>,
    #[napi(ts_type = "'deprecation' | 'invalidOption' | 'parseError'")]
    pub stylelint_type: Option<String>,
}

#[derive(Clone)]
#[napi(object, object_from_js = false)]
pub struct DeprecationWarning {
    pub text: String,
    pub reference: Option<String>,
}

#[derive(Clone)]
#[napi(object, object_from_js = false)]
pub struct InvalidOptionWarning {
    pub text: String,
}

#[napi(object, object_from_js = false)]
pub struct CssSyntaxErrorInput {
    pub column: u32,
    pub file: Option<String>,
    pub line: u32,
    pub source: String,
}

#[napi(object, object_from_js = false)]
pub struct CssSyntaxError {
    pub file: Option<String>,
    pub input: CssSyntaxErrorInput,
    pub line: u32,
    pub column: u32,
    pub end_line: Option<u32>,
    pub end_column: Option<u32>,
    pub message: String,
    pub name: String,
    pub reason: String,
    pub source: String,
}

#[napi(object, object_from_js = false)]
pub struct LintResult {
    pub source: Option<String>,
    pub deprecations: Vec<DeprecationWarning>,
    pub invalid_option_warnings: Vec<InvalidOptionWarning>,
    pub parse_errors: Vec<CssSyntaxError>,
    pub errored: bool,
    pub warnings: Vec<Warning>,
    pub ignored: Option<bool>,
    pub autofixed: Option<bool>,
}

#[napi(object, object_from_js = false)]
pub struct MaxWarningsExceeded {
    pub max_warnings: u32,
    pub found_warnings: u32,
}

#[napi(object, object_from_js = false)]
pub struct DisableReportRange {
    pub rule: String,
    pub start: u32,
    pub end: Option<u32>,
}

#[napi(object, object_from_js = false)]
pub struct DisableReportEntry {
    pub source: Option<String>,
    pub ranges: Vec<DisableReportRange>,
}

#[napi(object, object_from_js = false)]
pub struct RuleMeta {
    pub url: Option<String>,
    pub deprecated: Option<bool>,
    pub fixable: Option<bool>,
}

#[napi(object, object_from_js = false)]
pub struct LinterResult {
    pub cwd: String,
    pub results: Vec<LintResult>,
    pub errored: bool,
    pub report: String,
    pub code: Option<String>,
    pub max_warnings_exceeded: Option<MaxWarningsExceeded>,
    pub reported_disables: Vec<DisableReportEntry>,
    pub rule_metadata: HashMap<String, RuleMeta>,
}

enum ReportFormatter {
    String,
    Json,
    Verbose,
    Compact,
    Unix,
    Tap,
}

impl ReportFormatter {
    fn parse(name: &str) -> Result<Self> {
        match name {
            "string" => Ok(Self::String),
            "json" => Ok(Self::Json),
            "verbose" | "text" => Ok(Self::Verbose),
            "compact" => Ok(Self::Compact),
            "unix" => Ok(Self::Unix),
            "tap" => Ok(Self::Tap),
            other => Err(invalid_arg(format!("Unsupported formatter: {other}"))),
        }
    }

    fn format(&self, cwd: &Path, results: &[LintResult]) -> Result<String> {
        let total_warnings: usize = results.iter().map(|r| r.warnings.len()).sum();
        match self {
            Self::Json => {
                let items: Vec<Value> = results
                    .iter()
                    .map(|r| {
                        let mut obj = Map::new();
                        if let Some(ref source) = r.source {
                            obj.insert("source".into(), Value::String(source.clone()));
                        }
                        obj.insert(
                            "deprecations".into(),
                            Value::Array(
                                r.deprecations
                                    .iter()
                                    .map(|d| {
                                        let mut m = Map::new();
                                        m.insert("text".into(), Value::String(d.text.clone()));
                                        if let Some(ref reference) = d.reference {
                                            m.insert(
                                                "reference".into(),
                                                Value::String(reference.clone()),
                                            );
                                        }
                                        Value::Object(m)
                                    })
                                    .collect(),
                            ),
                        );
                        obj.insert(
                            "invalidOptionWarnings".into(),
                            Value::Array(
                                r.invalid_option_warnings
                                    .iter()
                                    .map(|w| json!({ "text": w.text }))
                                    .collect(),
                            ),
                        );
                        obj.insert("parseErrors".into(), Value::Array(Vec::new()));
                        obj.insert("errored".into(), Value::Bool(r.errored));
                        obj.insert(
                            "warnings".into(),
                            Value::Array(
                                r.warnings
                                    .iter()
                                    .map(|w| {
                                        let mut m = Map::new();
                                        m.insert("line".into(), Value::from(w.line));
                                        m.insert("column".into(), Value::from(w.column));
                                        if let Some(end_line) = w.end_line {
                                            m.insert("endLine".into(), Value::from(end_line));
                                        }
                                        if let Some(end_column) = w.end_column {
                                            m.insert("endColumn".into(), Value::from(end_column));
                                        }
                                        if let Some(ref fix) = w.fix {
                                            m.insert(
                                                "fix".into(),
                                                json!({
                                                    "range": fix.range,
                                                    "text": fix.text,
                                                }),
                                            );
                                        }
                                        m.insert("rule".into(), Value::String(w.rule.clone()));
                                        m.insert(
                                            "severity".into(),
                                            Value::String(w.severity.clone()),
                                        );
                                        m.insert("text".into(), Value::String(w.text.clone()));
                                        if let Some(ref url) = w.url {
                                            m.insert("url".into(), Value::String(url.clone()));
                                        }
                                        if let Some(ref stylelint_type) = w.stylelint_type {
                                            m.insert(
                                                "stylelintType".into(),
                                                Value::String(stylelint_type.clone()),
                                            );
                                        }
                                        Value::Object(m)
                                    })
                                    .collect(),
                            ),
                        );
                        if let Some(ignored) = r.ignored {
                            obj.insert("ignored".into(), Value::Bool(ignored));
                        }
                        if let Some(autofixed) = r.autofixed {
                            obj.insert("autofixed".into(), Value::Bool(autofixed));
                        }
                        Value::Object(obj)
                    })
                    .collect();
                serde_json::to_string(&items).map_err(invalid_arg)
            }
            Self::String | Self::Verbose => {
                let mut output = String::new();
                for result in results.iter().filter(|r| !r.warnings.is_empty()) {
                    let source = result.source.as_deref().unwrap_or("<input css 1>");
                    let path = Path::new(source);
                    let _ = writeln!(
                        output,
                        "\n{}",
                        path.strip_prefix(cwd).unwrap_or(path).display()
                    );
                    for warning in &result.warnings {
                        let _ = writeln!(
                            output,
                            "  {}:{}  {}  {}",
                            warning.line, warning.column, warning.severity, warning.text
                        );
                    }
                }
                if total_warnings > 0 || matches!(self, Self::Verbose) {
                    let problems = if total_warnings == 1 {
                        "problem"
                    } else {
                        "problems"
                    };
                    let files = if results.len() == 1 { "file" } else { "files" };
                    let _ = writeln!(
                        output,
                        "\n{total_warnings} {problems} in {} {files}",
                        results.len()
                    );
                }
                Ok(output)
            }
            Self::Compact => {
                let mut output = String::new();
                for result in results {
                    let source = result.source.as_deref().unwrap_or("<input css 1>");
                    for warning in &result.warnings {
                        let _ = writeln!(
                            output,
                            "{source}: line {}, col {}, {} - {}",
                            warning.line, warning.column, warning.severity, warning.text
                        );
                    }
                }
                Ok(output)
            }
            Self::Unix => {
                let mut output = String::new();
                for result in results {
                    let source = result.source.as_deref().unwrap_or("<input css 1>");
                    for warning in &result.warnings {
                        let _ = writeln!(
                            output,
                            "{source}:{}:{}: {} [{}]",
                            warning.line, warning.column, warning.text, warning.severity
                        );
                    }
                }
                if total_warnings > 0 {
                    let problems = if total_warnings == 1 {
                        "problem"
                    } else {
                        "problems"
                    };
                    let _ = writeln!(output, "\n{total_warnings} {problems}");
                }
                Ok(output)
            }
            Self::Tap => {
                let mut output = format!("TAP version 14\n1..{}\n", results.len());
                for (index, result) in results.iter().enumerate() {
                    let status = if result.errored { "not ok" } else { "ok" };
                    let source = result.source.as_deref().unwrap_or("<input css 1>");
                    let _ = writeln!(output, "{status} {} - {source}", index + 1);
                }
                Ok(output)
            }
        }
    }
}

fn invalid_arg(error: impl Display) -> Error {
    Error::new(Status::InvalidArg, error.to_string())
}

fn parse_custom_syntax(syntax: &str) -> Result<Syntax> {
    let normalized = syntax.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "css" | "postcss-safe-parser" => Ok(Syntax::Css),
        "scss" | "postcss-scss" => Ok(Syntax::Scss),
        "sass" | "postcss-sass" => Ok(Syntax::Sass),
        "less" | "postcss-less" => Ok(Syntax::Less),
        _ => Err(invalid_arg(format!("Unsupported customSyntax: {syntax}"))),
    }
}

struct LoadedConfig {
    config: Config,
    ignores: Gitignore,
    invalid_option_warnings: Vec<InvalidOptionWarning>,
}

fn prepare_config(mut config: Config, base_dir: PathBuf, validate: bool) -> Result<LoadedConfig> {
    for message in &config.validation_errors {
        if message.starts_with("Invalid defaultSeverity")
            || message.starts_with("ignoreFiles must be")
        {
            return Err(invalid_arg(message));
        }
    }
    let invalid_option_warnings = if validate {
        config
            .validation_errors
            .iter()
            .map(|text| InvalidOptionWarning { text: text.clone() })
            .collect()
    } else {
        Vec::new()
    };
    let ignores = ignore_matcher(&base_dir, &[], &config.ignore_files).map_err(invalid_arg)?;
    config.base_dir = Some(base_dir);
    Ok(LoadedConfig {
        config,
        ignores,
        invalid_option_warnings,
    })
}

fn load_discovered_config(
    path: Option<&Path>,
    cwd: &Path,
    basedir_override: Option<&Path>,
    validate: bool,
) -> Result<LoadedConfig> {
    let Some(path) = path else {
        return Ok(LoadedConfig {
            config: Config {
                base_dir: Some(basedir_override.unwrap_or(cwd).to_path_buf()),
                ..Config::standard_preset()
            },
            ignores: Gitignore::empty(),
            invalid_option_warnings: Vec::new(),
        });
    };
    let config = Config::from_file(path).map_err(invalid_arg)?;
    let base_dir = basedir_override
        .map(Path::to_path_buf)
        .or_else(|| config.base_dir.clone())
        .or_else(|| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| cwd.to_path_buf());
    prepare_config(config, base_dir, validate)
}

#[allow(clippy::too_many_arguments)]
fn lint_source_code(
    source: &str,
    source_label: String,
    abs_path: Option<&Path>,
    loaded: &LoadedConfig,
    custom_syntax: Option<Syntax>,
    quiet: bool,
    fix: bool,
    compute_edit_info: bool,
) -> (LintResult, String, Config) {
    let syntax = custom_syntax
        .or_else(|| abs_path.and_then(syntax_for_path))
        .unwrap_or_default();
    let effective_config = if let Some(path) = abs_path
        && !loaded.config.overrides.is_empty()
    {
        loaded.config.for_file(path)
    } else {
        loaded.config.clone()
    };
    let rules = build_rules(&effective_config);
    let pass = lint_once(source, syntax, &rules, quiet);
    let had_parse_error = pass.parse_error.is_some();
    let (pass, fixed_code, autofixed) = if fix && !had_parse_error {
        let (fixed, pass) = fix_from_pass(source, syntax, &rules, quiet, pass);
        let changed = fixed != source;
        (pass, fixed, Some(changed))
    } else {
        (pass, source.to_owned(), fix.then_some(false))
    };
    let raw_warnings = pass.into_warnings();
    let mut edit_ranges: Vec<(u32, u32)> = Vec::new();
    let warnings: Vec<Warning> = raw_warnings
        .into_iter()
        .map(|w| {
            let edit = if compute_edit_info && !fix && !had_parse_error {
                w.fix.as_ref().and_then(|fix_data| {
                    let (start, end, text) = edit_info(source, fix_data);
                    if !edit_ranges.iter().any(|&(s, e)| start < e && s < end) {
                        edit_ranges.push((start, end));
                        Some(EditInfo {
                            range: vec![start, end],
                            text,
                        })
                    } else {
                        None
                    }
                })
            } else {
                None
            };
            let is_parse_error = w.rule == "CssSyntaxError";
            Warning {
                line: w.line as u32,
                column: w.column as u32,
                end_line: Some(w.end_line as u32),
                end_column: Some(w.end_column as u32),
                fix: edit,
                rule: w.rule.to_owned(),
                severity: w.severity.to_owned(),
                text: w.text,
                url: None,
                stylelint_type: is_parse_error.then(|| "parseError".to_owned()),
            }
        })
        .collect();
    let invalid_option_warnings = loaded.invalid_option_warnings.clone();
    let errored =
        warnings.iter().any(|w| w.severity == "error") || !invalid_option_warnings.is_empty();
    (
        LintResult {
            source: Some(source_label),
            deprecations: Vec::new(),
            invalid_option_warnings,
            parse_errors: Vec::new(),
            errored,
            warnings,
            ignored: None,
            autofixed,
        },
        fixed_code,
        effective_config,
    )
}

fn collect_rule_metadata(config: &Config, metadata: &mut HashMap<String, RuleMeta>) {
    for (name, setting) in &config.rules {
        if setting.is_some() && is_known_rule(name, setting.as_ref()) {
            metadata.entry(name.clone()).or_insert_with(|| RuleMeta {
                url: Some(format!("https://stylelint.io/user-guide/rules/{name}")),
                deprecated: None,
                fixable: None,
            });
        }
    }
}

fn run_lint(options: LinterOptions) -> Result<LinterResult> {
    let process_cwd = std::env::current_dir().map_err(invalid_arg)?;
    let cwd = match options.cwd.as_deref() {
        Some(dir) => absolute(&process_cwd, Path::new(dir)),
        None => process_cwd,
    };
    let config_map = match options.config {
        Some(Value::Object(map)) => Some(map),
        Some(_) => return Err(invalid_arg("config must be an object")),
        None => None,
    };
    let quiet = options
        .quiet
        .or_else(|| config_map.as_ref()?.get("quiet")?.as_bool())
        .unwrap_or(false);
    let compute_edit_info = options
        .compute_edit_info
        .or_else(|| config_map.as_ref()?.get("computeEditInfo")?.as_bool())
        .unwrap_or(false);
    let allow_empty_input = options
        .allow_empty_input
        .or_else(|| config_map.as_ref()?.get("allowEmptyInput")?.as_bool())
        .unwrap_or(false);
    let validate = options
        .validate
        .or_else(|| config_map.as_ref()?.get("validate")?.as_bool())
        .unwrap_or(true);
    let max_warnings = options.max_warnings.or_else(|| {
        config_map
            .as_ref()?
            .get("maxWarnings")?
            .as_u64()
            .map(|n| n as u32)
    });
    let custom_syntax_str = options.custom_syntax.or_else(|| {
        config_map
            .as_ref()?
            .get("customSyntax")?
            .as_str()
            .map(str::to_owned)
    });
    let custom_syntax = match custom_syntax_str.as_deref() {
        Some(s) => Some(parse_custom_syntax(s)?),
        None => None,
    };
    let formatter_str = options.formatter.or_else(|| {
        config_map
            .as_ref()?
            .get("formatter")?
            .as_str()
            .map(str::to_owned)
    });
    let formatter = ReportFormatter::parse(formatter_str.as_deref().unwrap_or("string"))?;
    let fix = match options.fix {
        Some(Either::A(flag)) => flag,
        Some(Either::B(ref mode)) if mode == "lax" || mode == "strict" => true,
        Some(Either::B(ref mode)) => return Err(invalid_arg(format!("Invalid fix mode: {mode}"))),
        None => config_map
            .as_ref()
            .and_then(|m| m.get("fix"))
            .and_then(|v| {
                v.as_bool().or_else(|| {
                    v.as_str()
                        .and_then(|s| matches!(s, "lax" | "strict").then_some(true))
                })
            })
            .unwrap_or(false),
    };
    if options.code.is_some() && options.files.is_some() {
        return Err(invalid_arg("Cannot use both `code` and `files` options"));
    }
    if options.code.is_none() && options.files.is_none() {
        return Err(invalid_arg(
            "You must pass stylelint a `files` glob or a `code` string",
        ));
    }
    let basedir_override = options
        .config_basedir
        .as_deref()
        .map(|dir| absolute(&cwd, Path::new(dir)));
    let ignore_paths: Vec<PathBuf> = match options.ignore_path {
        Some(Either::A(path)) => vec![PathBuf::from(path)],
        Some(Either::B(paths)) => paths.into_iter().map(PathBuf::from).collect(),
        None => vec![PathBuf::from(".stylelintignore")],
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
    let root_ignored =
        ignore_matcher(&cwd, &ignore_paths, &ignore_patterns).map_err(invalid_arg)?;
    let disable_default_ignores = options.disable_default_ignores.unwrap_or(false);
    let inline_config = match config_map {
        Some(map) => {
            let cfg = Config::from_json_object(map).map_err(invalid_arg)?;
            let base = basedir_override.clone().unwrap_or_else(|| cwd.clone());
            Some(prepare_config(cfg, base, validate)?)
        }
        None => None,
    };
    let explicit_config_path = options
        .config_file
        .as_deref()
        .map(|file| absolute(&cwd, Path::new(file)));
    let mut rule_metadata = HashMap::new();
    let mut output_code = None;

    let results = if let Some(source) = options.code {
        let abs_code_path = options
            .code_filename
            .as_deref()
            .map(|name| absolute(&cwd, Path::new(name)));
        let loaded = if let Some(loaded) = inline_config {
            loaded
        } else if let Some(ref config_path) = explicit_config_path {
            load_discovered_config(
                Some(config_path),
                &cwd,
                basedir_override.as_deref(),
                validate,
            )?
        } else {
            let search_dir = abs_code_path
                .as_deref()
                .and_then(Path::parent)
                .unwrap_or(&cwd);
            let discovered = Config::discover(search_dir).or_else(|| Config::discover(&cwd));
            load_discovered_config(
                discovered.as_deref(),
                &cwd,
                basedir_override.as_deref(),
                validate,
            )?
        };
        let source_label = options
            .code_filename
            .unwrap_or_else(|| "<input css 1>".to_owned());
        let is_ignored = abs_code_path.as_deref().is_some_and(|path| {
            (!disable_default_ignores && default_ignored(path))
                || ignored_by(&root_ignored, path)
                || ignored_by(&loaded.ignores, path)
        });
        if is_ignored {
            if fix {
                output_code = Some(source);
            }
            vec![LintResult {
                source: Some(source_label),
                deprecations: Vec::new(),
                invalid_option_warnings: Vec::new(),
                parse_errors: Vec::new(),
                errored: false,
                warnings: Vec::new(),
                ignored: Some(true),
                autofixed: None,
            }]
        } else {
            let (result, fixed, effective_config) = lint_source_code(
                &source,
                source_label,
                abs_code_path.as_deref(),
                &loaded,
                custom_syntax,
                quiet,
                fix,
                compute_edit_info,
            );
            collect_rule_metadata(&effective_config, &mut rule_metadata);
            if fix {
                output_code = Some(fixed);
            }
            vec![result]
        }
    } else {
        let raw_files: Vec<PathBuf> = match options.files {
            Some(Either::A(pattern)) => {
                if pattern.is_empty() {
                    Vec::new()
                } else {
                    vec![PathBuf::from(pattern)]
                }
            }
            Some(Either::B(patterns)) => patterns
                .into_iter()
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .collect(),
            None => Vec::new(),
        };
        if raw_files.is_empty() {
            if !allow_empty_input {
                return Err(invalid_arg(
                    "You must pass stylelint a `files` glob or a `code` string",
                ));
            }
            Vec::new()
        } else {
            let matched_files = resolve_files(
                &raw_files,
                &cwd,
                &root_ignored,
                disable_default_ignores,
                allow_empty_input,
            )
            .map_err(|(_, msg)| invalid_arg(msg))?;
            let fallback_config = Config::discover(&cwd);
            let mut config_cache: HashMap<Option<PathBuf>, LoadedConfig> = HashMap::new();
            let mut dir_cache: HashMap<PathBuf, Option<PathBuf>> = HashMap::new();
            if let Some(ref path) = explicit_config_path {
                config_cache.insert(
                    Some(path.clone()),
                    load_discovered_config(
                        Some(path),
                        &cwd,
                        basedir_override.as_deref(),
                        validate,
                    )?,
                );
            }
            let mut file_results = Vec::with_capacity(matched_files.len());
            for path in matched_files {
                let loaded = if let Some(ref inline) = inline_config {
                    inline
                } else {
                    let directory = path.parent().unwrap_or(&cwd);
                    let key = dir_cache
                        .entry(directory.to_path_buf())
                        .or_insert_with(|| {
                            explicit_config_path
                                .clone()
                                .or_else(|| Config::discover(directory))
                                .or_else(|| fallback_config.clone())
                        })
                        .clone();
                    if let Entry::Vacant(slot) = config_cache.entry(key.clone()) {
                        slot.insert(load_discovered_config(
                            key.as_deref(),
                            &cwd,
                            basedir_override.as_deref(),
                            validate,
                        )?);
                    }
                    &config_cache[&key]
                };
                let source_label = path.display().to_string();
                if ignored_by(&loaded.ignores, &path) {
                    file_results.push(LintResult {
                        source: Some(source_label),
                        deprecations: Vec::new(),
                        invalid_option_warnings: Vec::new(),
                        parse_errors: Vec::new(),
                        errored: false,
                        warnings: Vec::new(),
                        ignored: Some(true),
                        autofixed: None,
                    });
                    continue;
                }
                let content = fs::read_to_string(&path)
                    .map_err(|e| invalid_arg(format!("{}: {e}", path.display())))?;
                let (result, fixed, effective_config) = lint_source_code(
                    &content,
                    source_label,
                    Some(&path),
                    loaded,
                    custom_syntax,
                    quiet,
                    fix,
                    compute_edit_info,
                );
                if fix && result.autofixed == Some(true) {
                    fs::write(&path, fixed)
                        .map_err(|e| invalid_arg(format!("{}: {e}", path.display())))?;
                }
                collect_rule_metadata(&effective_config, &mut rule_metadata);
                file_results.push(result);
            }
            file_results
        }
    };

    let found_warnings: u32 = results.iter().map(|r| r.warnings.len() as u32).sum();
    let max_warnings_exceeded = max_warnings.and_then(|max| {
        (found_warnings > max).then_some(MaxWarningsExceeded {
            max_warnings: max,
            found_warnings,
        })
    });
    let errored = results.iter().any(|r| r.errored) || max_warnings_exceeded.is_some();
    let report = formatter.format(&cwd, &results)?;

    Ok(LinterResult {
        cwd: cwd.display().to_string(),
        results,
        errored,
        report,
        code: output_code,
        max_warnings_exceeded,
        reported_disables: Vec::new(),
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
    u32::from(oslint::cli::run(args.into_iter().map(OsString::from)))
}

#[napi(catch_unwind, ts_return_type = "Promise<LinterResult>")]
pub fn lint(options: Option<LinterOptions>) -> AsyncTask<LintTask> {
    AsyncTask::new(LintTask { options })
}
