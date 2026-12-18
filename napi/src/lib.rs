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
    pub color: Option<bool>,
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
#[napi(js_name = "__resolveConfigJson", catch_unwind)]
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
#[napi(js_name = "format", catch_unwind)]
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

#[napi(catch_unwind, ts_return_type = "Promise<LinterResult>")]
pub fn lint(options: Option<LinterOptions>) -> AsyncTask<LintTask> {
    AsyncTask::new(LintTask { options })
}
