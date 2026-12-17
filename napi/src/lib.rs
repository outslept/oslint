use napi::{
    Env, Error, Result, Status, Task,
    bindgen_prelude::{AsyncTask, Either},
};
use napi_derive::napi;
use oslint::{
    ConfigPool, LintFlags, LintSettings, Linted, LoadedConfig, RunCache, RunConfig, RunIgnores,
    RunInput, RunOutput, RunOverrides, RunRequest, RunRule, Syntax, absolute, custom_url,
    diagnostic::StylelintWarning,
    file_kind::syntax_from_name,
    format::{
        ColorChoice, Context, Deprecation, Entry as ReportEntry, Fixable, FixedRule, Formatter,
        InvalidOptionWarning as ReportInvalidOption, Item, ItemFix, ParseError as ReportParseError,
        RuleMetadata, Severity, Terminal, render,
    },
    run,
    runner::FixMode,
};
use serde_json::{Map, Value};
use std::{
    collections::HashMap,
    ffi::OsString,
    fmt::Display,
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

/// The result for one file: the napi object plus the raw warnings for the formatters.
struct FileOutcome {
    result: LintResult,
    raw: Vec<StylelintWarning>,
    /// The rules that ran, for `ruleMetadata`.
    rules: Vec<RunRule>,
    fixed_rules: Vec<(String, usize)>,
}

fn invalid_arg(error: impl Display) -> Error {
    Error::new(Status::InvalidArg, error.to_string())
}

fn parse_custom_syntax(name: &str) -> Result<Syntax> {
    syntax_from_name(&name.trim().to_ascii_lowercase())
        .ok_or_else(|| invalid_arg(format!("Unsupported customSyntax: {name}")))
}

fn parse_fix_mode(mode: &str) -> Result<FixMode> {
    match mode {
        "strict" => Ok(FixMode::Strict),
        "lax" => Ok(FixMode::Lax),
        other => Err(invalid_arg(format!("Invalid fix mode: {other}"))),
    }
}

fn fix_from_bool(on: bool) -> Option<FixMode> {
    on.then_some(FixMode::default())
}

// ---------------------------------------------------------------- formatters

/// Every formatter lives in the shared `format` module. `json` also gets the invalid option
/// warnings of each result, which only the bindings know.
fn format_results(
    formatter: Formatter,
    cwd: &Path,
    outcomes: &[FileOutcome],
    color: Option<bool>,
) -> String {
    let entries: Vec<ReportEntry<'_>> = outcomes
        .iter()
        .map(|outcome| {
            let warnings = outcome
                .raw
                .iter()
                .zip(&outcome.result.warnings)
                .map(|(raw, warning)| Item {
                    line: Some(raw.line),
                    column: Some(raw.column),
                    end_line: Some(raw.end_line),
                    end_column: Some(raw.end_column),
                    fix: warning.fix.as_ref().map(|fix| ItemFix {
                        range: [fix.range[0], fix.range[1]],
                        text: &fix.text,
                    }),
                    rule: Some(raw.rule),
                    severity: Severity::from_name(raw.severity),
                    text: std::borrow::Cow::Borrowed(&raw.text),
                    url: warning.url.as_deref(),
                })
                .collect();
            let deprecations = outcome
                .result
                .deprecations
                .iter()
                .map(|deprecation| Deprecation {
                    text: deprecation.text.as_str(),
                    reference: deprecation.reference.as_deref(),
                })
                .collect();
            let invalid_option_warnings = outcome
                .result
                .invalid_option_warnings
                .iter()
                .map(|warning| ReportInvalidOption {
                    text: warning.text.as_str(),
                })
                .collect();
            let fixed_rules = outcome
                .fixed_rules
                .iter()
                .map(|(rule, count)| FixedRule {
                    rule: rule.as_str(),
                    count: *count,
                })
                .collect();
            ReportEntry {
                source: outcome.result.source.as_deref(),
                errored: outcome.result.errored,
                warnings,
                parse_errors: Vec::new(),
                deprecations,
                invalid_option_warnings,
                fixed_rules,
                ignored: outcome.result.ignored.unwrap_or(false),
                autofixed: outcome.result.autofixed.unwrap_or(false),
            }
        })
        .collect();
    let rule_metadata = rule_metadata_of(outcomes);
    let process_cwd = std::env::current_dir().unwrap_or_else(|_| cwd.to_path_buf());
    let mut ctx = Context::new(cwd, &process_cwd, Terminal::detect(), &rule_metadata);
    ctx.color = color.map_or(ColorChoice::Auto, ColorChoice::from);
    render(formatter, &entries, &ctx)
}

// ------------------------------------------------------------------- linting

fn ignored_outcome(label: String) -> FileOutcome {
    FileOutcome {
        result: LintResult {
            source: Some(label),
            deprecations: Vec::new(),
            invalid_option_warnings: Vec::new(),
            parse_errors: Vec::new(),
            errored: false,
            warnings: Vec::new(),
            ignored: Some(true),
            autofixed: None,
        },
        raw: Vec::new(),
        rules: Vec::new(),
        fixed_rules: Vec::new(),
    }
}

/// Converts a lint result into the API shape.
fn file_outcome(label: String, linted: Linted, config_warnings: Vec<String>) -> FileOutcome {
    let Linted {
        warnings: raw,
        edit_infos,
        fixed: _,
        autofixed,
        fixed_rules,
        rules,
        cached,
    } = linted;
    // When edit info is not computed the iterator is empty and every `next()` is `None`.
    let mut infos = edit_infos.into_iter();
    let warnings: Vec<Warning> = raw
        .iter()
        .map(|w| {
            let fix = infos.next().flatten().map(|info| EditInfo {
                range: info.range.to_vec(),
                text: info.text,
            });
            Warning {
                line: w.line as u32,
                column: w.column as u32,
                end_line: Some(w.end_line as u32),
                end_column: Some(w.end_column as u32),
                fix,
                rule: w.rule.to_owned(),
                severity: w.severity.to_owned(),
                text: w.text.clone(),
                url: custom_url(&rules, w.rule).map(str::to_owned),
                stylelint_type: None,
            }
        })
        .collect();
    let invalid_option_warnings: Vec<InvalidOptionWarning> = config_warnings
        .into_iter()
        .map(|text| InvalidOptionWarning { text })
        .collect();
    // An invalid option warning makes the result errored.
    let errored =
        !invalid_option_warnings.is_empty() || warnings.iter().any(|w| w.severity == "error");
    FileOutcome {
        result: LintResult {
            source: Some(label),
            deprecations: Vec::new(),
            invalid_option_warnings,
            parse_errors: Vec::new(),
            errored,
            warnings,
            // Stylelint's empty result for a cached file is marked `ignored: true`.
            ignored: cached.then_some(true),
            // Like Stylelint, report autofixed only when the code was rewritten.
            autofixed: autofixed.then_some(true),
        },
        raw,
        rules,
        fixed_rules,
    }
}

/// What Stylelint reports as `ruleMetadata`: the rules that ran.
fn rule_metadata_of(outcomes: &[FileOutcome]) -> HashMap<String, RuleMetadata> {
    outcomes
        .iter()
        .flat_map(|outcome| &outcome.rules)
        .map(|rule| {
            let fixable = if rule.fixable {
                Fixable::Yes
            } else {
                Fixable::No
            };
            (rule.name.clone(), RuleMetadata::new(&rule.name, fixable))
        })
        .collect()
}

/// `LinterResult.ruleMetadata`: `fixable` and `deprecated` are only present when true.
fn collect_rule_metadata(outcomes: &[FileOutcome]) -> HashMap<String, RuleMeta> {
    rule_metadata_of(outcomes)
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
    .map_err(invalid_arg)?;

    let RunOutput {
        formatter,
        files,
        fixed_code,
        max_warnings_exceeded,
        ..
    } = output;
    let outcomes: Vec<FileOutcome> = files
        .into_iter()
        .map(|file| match file.linted {
            Some(linted) => file_outcome(file.source, linted, file.invalid_option_warnings),
            None => ignored_outcome(file.source),
        })
        .collect();

    let rule_metadata = collect_rule_metadata(&outcomes);

    let max_warnings_exceeded = max_warnings_exceeded.map(|max| MaxWarningsExceeded {
        max_warnings: u32::try_from(max.max_warnings).unwrap_or(u32::MAX),
        found_warnings: u32::try_from(max.found_warnings).unwrap_or(u32::MAX),
    });
    // `errored` ignores `maxWarningsExceeded`.
    let errored = outcomes.iter().any(|o| o.result.errored);
    let report = format_results(formatter, &cwd, &outcomes, color);
    let results = outcomes.into_iter().map(|o| o.result).collect();

    Ok(LinterResult {
        cwd: cwd.display().to_string(),
        results,
        errored,
        report,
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
    u32::from(oslint_cli::run(args.into_iter().map(OsString::from)))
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
    let process_cwd = std::env::current_dir().map_err(invalid_arg)?;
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
    let patch = oslint::LintPatch::default();
    let value = if let Some(config) = inline {
        let base = config_basedir.clone().unwrap_or_else(|| cwd.clone());
        let loaded = LoadedConfig::from_json(config, &base, patch).map_err(invalid_arg)?;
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
            .map_err(invalid_arg)?
        else {
            return Ok(None);
        };
        pool.configs()[index].config().print_value(&file)
    };
    serde_json::to_string(&value).map(Some).map_err(invalid_arg)
}

fn json_number(value: &Value, key: &str) -> Option<usize> {
    value.get(key).and_then(Value::as_u64).map(|n| n as usize)
}

struct ParsedResult<'a> {
    source: Option<&'a str>,
    deprecations: Vec<Deprecation<'a>>,
    invalid_option_warnings: Vec<ReportInvalidOption<'a>>,
    parse_errors: Vec<ReportParseError<'a>>,
    errored: bool,
    warnings: Vec<Item<'a>>,
    fixed_rules: Vec<FixedRule<'a>>,
    ignored: bool,
    autofixed: bool,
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
        .ok_or_else(|| invalid_arg(Formatter::invalid_option_message()))?;
    let results = results
        .as_array()
        .ok_or_else(|| invalid_arg("results must be an array"))?;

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
                            Some(ItemFix {
                                range: [
                                    u32::try_from(range.first()?.as_u64()?).ok()?,
                                    u32::try_from(range.get(1)?.as_u64()?).ok()?,
                                ],
                                text: fix.get("text")?.as_str()?,
                            })
                        });
                        Item {
                            line: json_number(warning, "line"),
                            column: json_number(warning, "column"),
                            end_line: json_number(warning, "endLine"),
                            end_column: json_number(warning, "endColumn"),
                            fix,
                            rule: warning.get("rule").and_then(Value::as_str),
                            severity: warning
                                .get("severity")
                                .and_then(Value::as_str)
                                .and_then(Severity::from_name),
                            text: std::borrow::Cow::Borrowed(
                                warning
                                    .get("text")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default(),
                            ),
                            url: warning.get("url").and_then(Value::as_str),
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
                            text: item.get("text")?.as_str()?,
                            reference: item.get("reference").and_then(Value::as_str),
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
                            text: item.get("text")?.as_str()?,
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
                            stylelint_type: item.get("stylelintType")?.as_str()?,
                            text: item.get("text")?.as_str()?,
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
                        (count != 0).then_some(FixedRule { rule, count })
                    })
                    .collect()
            })
            .unwrap_or_default();
        parsed.push(ParsedResult {
            source: result.get("source").and_then(Value::as_str),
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
                    let fixable = if meta.get("fixable").and_then(Value::as_bool) == Some(true) {
                        Fixable::Yes
                    } else {
                        Fixable::No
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
    let entries: Vec<ReportEntry<'_>> = parsed
        .into_iter()
        .map(|result| ReportEntry {
            source: result.source,
            errored: result.errored,
            warnings: result.warnings,
            parse_errors: result.parse_errors,
            deprecations: result.deprecations,
            invalid_option_warnings: result.invalid_option_warnings,
            fixed_rules: result.fixed_rules,
            ignored: result.ignored,
            autofixed: result.autofixed,
        })
        .collect();
    let cwd = return_value
        .get("cwd")
        .and_then(Value::as_str)
        .filter(|cwd| !cwd.is_empty())
        .map(PathBuf::from);
    let process_cwd = std::env::current_dir().map_err(invalid_arg)?;
    let cwd_path = cwd.as_deref().unwrap_or(&process_cwd);
    let mut ctx = Context::new(cwd_path, &process_cwd, Terminal::detect(), &rule_metadata);
    ctx.color = return_value
        .get("color")
        .and_then(Value::as_bool)
        .map_or(ColorChoice::Auto, ColorChoice::from);
    Ok(render(formatter, &entries, &ctx))
}

#[napi(catch_unwind, ts_return_type = "Promise<LinterResult>")]
pub fn lint(options: Option<LinterOptions>) -> AsyncTask<LintTask> {
    AsyncTask::new(LintTask { options })
}
