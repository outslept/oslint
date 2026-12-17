//! Command line interface: argument parsing, reporting and exit codes.
//!
//! The lint run itself (configs, ignores, linting, fixes) lives in `oslint::project`.

use std::{
    borrow::Cow,
    collections::HashMap,
    ffi::OsString,
    fmt::Display,
    fs,
    io::{self, IsTerminal, Read as _, Write as _},
    path::{Path, PathBuf},
};

use clap::{CommandFactory, Parser, ValueEnum};

use oslint::{
    LintPatch,
    diagnostic::{EditInfo, StylelintWarning},
    file_kind::syntax_from_name,
    format::{
        ColorChoice, Context, Entry, Fixable, FixedRule, Formatter, Item, ItemFix, RuleMetadata,
        Severity, Terminal, color_enabled, render,
    },
    project::{
        self, ConfigPool, Ignores, LintFlags, LintSettings, Linted, LoadedConfig, ProjectError,
        SourceText, absolute,
    },
    runner::FixMode,
    utils::text::strip_terminal_sequences,
};

/// Process exit codes.
const EXIT_OK: u8 = 0;
/// A runtime failure (I/O, nothing to lint, ...).
const EXIT_FAILURE: u8 = 1;
/// Lint errors were found, or `--max-warnings` was exceeded.
const EXIT_LINT: u8 = 2;
/// Bad command line.
const EXIT_USAGE: u8 = 64;
/// Configuration problems, including a missing config.
const EXIT_CONFIG: u8 = 78;

/// A failure that ends the run with `code` after printing `message` to stderr.
#[derive(Debug)]
struct CliError {
    code: u8,
    message: String,
}

impl CliError {
    fn new(code: u8, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn failure(error: impl Display) -> Self {
        Self::new(EXIT_FAILURE, error.to_string())
    }

    fn config(error: impl Display) -> Self {
        Self::new(EXIT_CONFIG, error.to_string())
    }

    fn io(path: &Path, error: io::Error) -> Self {
        Self::failure(format!("{}: {error}", path.display()))
    }
}

impl From<ProjectError> for CliError {
    fn from(error: ProjectError) -> Self {
        match error {
            ProjectError::Usage(message) => Self::new(EXIT_USAGE, message),
            ProjectError::Failure(message) => Self::new(EXIT_FAILURE, message),
            ProjectError::Config(message) => Self::new(EXIT_CONFIG, message),
        }
    }
}

type CliResult<T> = Result<T, CliError>;

/// Value of `--fix=<MODE>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum FixArg {
    /// Fix only files without syntax errors (the default).
    Strict,
    /// Fix as much as possible, even when the file has syntax errors.
    Lax,
}

impl From<FixArg> for FixMode {
    fn from(arg: FixArg) -> Self {
        match arg {
            FixArg::Strict => Self::Strict,
            FixArg::Lax => Self::Lax,
        }
    }
}

#[derive(Parser)]
#[command(
    name = "oslint",
    version,
    disable_version_flag = true,
    about = "CSS, SCSS, Sass, and Less linter"
)]
struct Cli {
    #[arg(
        value_name = "PATH_OR_GLOB",
        help = "Files, directories, or quoted globs (prefix a glob with ! to exclude)"
    )]
    paths: Vec<PathBuf>,

    #[arg(short, long, help = "Path to a JSON config file")]
    config: Option<PathBuf>,

    #[arg(
        long,
        value_name = "DIR",
        help = "Base directory recorded in the config (relative extends/overrides)"
    )]
    config_basedir: Option<PathBuf>,

    #[arg(
        long,
        value_name = "MODE",
        value_enum,
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "strict",
        help = "Fix problems in place, or write fixed stdin to stdout (--fix[=strict|lax])"
    )]
    fix: Option<FixArg>,

    #[arg(
        long,
        help = "Attach edit info to warnings in json output (ignored with --fix)"
    )]
    compute_edit_info: bool,

    #[arg(
        short,
        long,
        help = "Report format (written to stderr): compact, json, string, tap, unix or verbose"
    )]
    formatter: Option<String>,

    #[arg(long, conflicts_with = "no_color", help = "Force colored output")]
    color: bool,

    #[arg(long, help = "Disable colored output")]
    no_color: bool,

    #[arg(short, long, help = "Only report problems with error severity")]
    quiet: bool,

    #[arg(
        long = "quiet-deprecation-warnings",
        help = "Do not print deprecation warnings"
    )]
    _quiet_deprecation_warnings: bool,

    #[arg(
        long,
        overrides_with = "no_validate",
        help = "Fail on config validation errors (default)"
    )]
    validate: bool,

    #[arg(
        long,
        overrides_with = "validate",
        help = "Do not fail on config validation errors"
    )]
    no_validate: bool,

    #[arg(
        long,
        value_name = "NAME",
        help = "Parse every file with this syntax (css, scss, sass, less, postcss-scss, ΓÇª)"
    )]
    custom_syntax: Option<String>,

    #[arg(long, help = "Accept stdin, even if empty")]
    stdin: bool,

    #[arg(
        long,
        help = "Virtual filename for stdin (used for syntax and config lookup)"
    )]
    stdin_filename: Option<PathBuf>,

    #[arg(long, help = "Succeed when no files matched")]
    allow_empty_input: bool,

    #[arg(
        long,
        overrides_with = "no_cache",
        help = "Store lint results in a cache file"
    )]
    cache: bool,

    #[arg(
        long = "no-cache",
        overrides_with = "cache",
        help = "Disable the cache and remove the cache file"
    )]
    no_cache: bool,

    #[arg(
        long,
        value_name = "PATH",
        help = "Path to the cache file or directory"
    )]
    cache_location: Option<String>,

    #[arg(
        long,
        value_name = "STRATEGY",
        help = "Cache strategy: metadata or content"
    )]
    cache_strategy: Option<String>,

    #[arg(long, help = "Print the configuration for the given input path")]
    print_config: bool,

    #[arg(
        short = 'i',
        long,
        help = "Read ignore patterns from this file instead of .stylelintignore"
    )]
    ignore_path: Vec<PathBuf>,

    #[arg(long, help = "Additional Git-ignore pattern")]
    ignore_pattern: Vec<String>,

    #[arg(long, help = "Do not automatically ignore node_modules")]
    disable_default_ignores: bool,

    #[arg(long, help = "Fail when the number of warnings exceeds this limit")]
    max_warnings: Option<usize>,

    #[arg(long, help = "Ignore stylelint-disable comments")]
    ignore_disables: bool,

    #[arg(long, help = "Report disable comments that suppress nothing")]
    report_needless_disables: bool,

    #[arg(long, help = "Report disable comments for rules that are not enabled")]
    report_invalid_scope_disables: bool,

    #[arg(long, help = "Report disable comments without a `-- description`")]
    report_descriptionless_disables: bool,

    #[arg(long, help = "Report disable comments that are not scoped to a rule")]
    report_unscoped_disables: bool,

    #[arg(
        short = 'o',
        long,
        help = "Also write the (uncolored) report to this file"
    )]
    output_file: Option<PathBuf>,

    #[arg(
        long,
        conflicts_with = "paths",
        help = "Start the Stylelint-compatible language server over stdio"
    )]
    lsp: bool,

    #[arg(
        short = 'v',
        long = "version",
        action = clap::ArgAction::Version,
        help = "Print the version"
    )]
    version: (),
}

impl Cli {
    fn validate(&self) -> bool {
        self.validate || !self.no_validate
    }

    fn color_flag(&self) -> ColorChoice {
        if self.color {
            ColorChoice::Always
        } else if self.no_color {
            ColorChoice::Never
        } else {
            ColorChoice::Auto
        }
    }

    fn fix_mode(&self) -> Option<FixMode> {
        self.fix.map(FixMode::from)
    }

    #[cfg(test)]
    fn formatter_name(&self) -> &str {
        self.formatter.as_deref().unwrap_or("string")
    }

    fn cache_flag(&self) -> Option<bool> {
        if self.cache {
            Some(true)
        } else if self.no_cache {
            Some(false)
        } else {
            None
        }
    }
}

#[derive(Default)]
struct FileReport {
    source: String,
    errored: bool,
    warnings: Vec<StylelintWarning>,
    ignored: bool,
    autofixed: bool,
    /// Parallel to `warnings`; empty unless `--compute-edit-info` is active.
    edit_infos: Vec<Option<EditInfo>>,
    /// The rules that ran, for `ruleMetadata`.
    rules: Vec<project::RunRule>,
    /// Applied fixes per rule, for the verbose formatter.
    fixed_rules: Vec<(String, usize)>,
}

/// CLI flags that beat the config file (CLI > override > config > default).
/// A flag that is absent leaves the config's value alone.
fn cli_patch(cli: &Cli) -> LintPatch {
    LintFlags {
        ignore_disables: cli.ignore_disables.then_some(true),
        report_needless_disables: cli.report_needless_disables.then_some(true),
        report_invalid_scope_disables: cli.report_invalid_scope_disables.then_some(true),
        report_descriptionless_disables: cli.report_descriptionless_disables.then_some(true),
        report_unscoped_disables: cli.report_unscoped_disables.then_some(true),
        compute_edit_info: cli.compute_edit_info.then_some(true),
    }
    .patch()
}

fn lint_settings(cli: &Cli) -> LintSettings {
    LintSettings {
        custom_syntax: cli.custom_syntax.as_deref().and_then(syntax_from_name),
        quiet: cli.quiet,
        fix: cli.fix_mode(),
        compute_edit_info: cli.compute_edit_info,
    }
}

/// Prints config issues to stderr. Fails if any of them is an error and validation is on.
fn report_config_issues(configs: &[LoadedConfig], validate: bool) -> CliResult<()> {
    let mut stderr = io::stderr().lock();
    let mut failed: Option<&Path> = None;
    for config in configs {
        let Some(path) = config.path() else { continue };
        for issue in config.issues() {
            let label = if issue.is_error() {
                failed.get_or_insert(path);
                "error"
            } else {
                "warning"
            };
            let _ = writeln!(
                stderr,
                "oslint: {}: config {label}: {issue}",
                path.display()
            );
        }
    }
    match failed {
        Some(path) if validate => Err(CliError::config(format!(
            "{}: invalid configuration",
            path.display()
        ))),
        _ => Ok(()),
    }
}

fn report_from(source: String, linted: Linted) -> (FileReport, Option<String>) {
    let Linted {
        warnings,
        edit_infos,
        fixed,
        autofixed,
        fixed_rules,
        rules,
        cached,
    } = linted;
    (
        FileReport {
            source,
            errored: warnings.iter().any(|warning| warning.severity == "error"),
            warnings,
            ignored: cached,
            autofixed,
            edit_infos,
            rules,
            fixed_rules,
        },
        fixed,
    )
}

fn lint_source(
    source: &str,
    path: Option<&Path>,
    config: &LoadedConfig,
    cli: &Cli,
) -> (FileReport, Option<String>) {
    let label = path.map_or_else(|| "<input css 1>".into(), |path| path.display().to_string());
    report_from(
        label,
        project::lint_source(source, path, config, lint_settings(cli)),
    )
}

/// What Stylelint reports as `ruleMetadata`: the rules that ran.
fn rule_metadata_of(reports: &[FileReport]) -> HashMap<String, RuleMetadata> {
    reports
        .iter()
        .flat_map(|report| &report.rules)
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

fn warning_item<'a>(report: &'a FileReport, index: usize) -> Item<'a> {
    let warning = &report.warnings[index];
    let info = report.edit_infos.get(index).and_then(Option::as_ref);
    Item {
        line: Some(warning.line),
        column: Some(warning.column),
        end_line: Some(warning.end_line),
        end_column: Some(warning.end_column),
        fix: info.map(|info| ItemFix {
            range: info.range,
            text: &info.text,
        }),
        rule: Some(warning.rule),
        severity: Severity::from_name(warning.severity),
        text: Cow::Borrowed(&warning.text),
        url: project::custom_url(&report.rules, warning.rule),
    }
}

fn format_report(
    cwd: &Path,
    reports: &[FileReport],
    formatter: Formatter,
    color: ColorChoice,
    terminal: &Terminal,
) -> String {
    let entries: Vec<Entry<'_>> = reports
        .iter()
        .map(|report| Entry {
            source: Some(&report.source),
            errored: report.errored,
            warnings: (0..report.warnings.len())
                .map(|index| warning_item(report, index))
                .collect(),
            fixed_rules: report
                .fixed_rules
                .iter()
                .map(|(rule, count)| FixedRule {
                    rule,
                    count: *count,
                })
                .collect(),
            ignored: report.ignored,
            autofixed: report.autofixed,
            ..Entry::default()
        })
        .collect();
    let rule_metadata = rule_metadata_of(reports);
    let process_cwd = std::env::current_dir().unwrap_or_else(|_| cwd.to_path_buf());
    let mut ctx = Context::new(cwd, &process_cwd, *terminal, &rule_metadata);
    ctx.color = color;
    render(formatter, &entries, &ctx)
}

fn write_stdout(text: &str) -> CliResult<()> {
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(text.as_bytes())
        .map_err(CliError::failure)?;
    stdout.flush().map_err(CliError::failure)
}

#[derive(Default)]
struct ConfigGlobalOptions {
    formatter: Option<String>,
    allow_empty_input: Option<bool>,
    cache: Option<bool>,
}

fn config_global_options(config: &oslint::config::Config) -> ConfigGlobalOptions {
    ConfigGlobalOptions {
        formatter: config.formatter().map(str::to_owned),
        allow_empty_input: config.allow_empty_input(),
        cache: config.cache(),
    }
}

fn lint_stdin(
    code_printed: &mut bool,
    cli: &Cli,
    cwd: &Path,
    ignores: &Ignores,
    pool: &mut ConfigPool,
) -> CliResult<Vec<FileReport>> {
    let path = cli.stdin_filename.as_ref().map(|path| absolute(cwd, path));
    let path = path.as_deref();
    if path.is_some_and(|path| ignores.ignores_path_only(path)) {
        // Stylelint ignores the input before loading a config or reading the code.
        return Ok(Vec::new());
    }
    // Without `--stdin-filename` the search starts at the working directory.
    let index = pool.config_index(
        path.and_then(Path::parent).unwrap_or(cwd),
        path.unwrap_or(cwd),
    )?;
    report_config_issues(pool.configs(), cli.validate())?;
    let config = &pool.configs()[index];

    // Decode like a file: invalid UTF-8 is replaced and a BOM is stripped, so a stray
    // byte on stdin does not abort the run and positions match the file case.
    let mut bytes = Vec::new();
    io::stdin()
        .read_to_end(&mut bytes)
        .map_err(CliError::failure)?;
    let source = SourceText::from_bytes(bytes);

    if path.is_some_and(|path| ignores.ignores_input(path, config)) {
        // Stylelint returns no results and no fixed code for ignored input.
        return Ok(Vec::new());
    }
    let (report, fixed) = lint_source(source.text(), path, config, cli);
    if let Some(fixed) = fixed {
        write_stdout(&source.restore_bom(&fixed))?;
        // The `code` of Stylelint counts only when it is not empty.
        *code_printed = !fixed.is_empty();
    }
    Ok(vec![report])
}

fn lint_paths(
    cli: &Cli,
    cwd: &Path,
    ignores: &Ignores,
    pool: &mut ConfigPool,
    allow_empty_input: bool,
    use_cache: bool,
    file_cache: &mut project::FileCache,
) -> CliResult<Vec<FileReport>> {
    let files = ignores.list_files(&cli.paths, cwd, allow_empty_input)?;

    // Each distinct config is loaded once; files refer to it by index. Run-wide ignores
    // were applied by `list_files`, so a file that is ignored never needs a config.
    let mut inputs = Vec::with_capacity(files.len());
    for path in files {
        let index = pool.config_index(path.parent().unwrap_or(cwd), &path)?;
        inputs.push((path, index));
    }
    report_config_issues(pool.configs(), cli.validate())?;

    let linted = project::lint_files_cached(
        &inputs,
        pool.configs(),
        lint_settings(cli),
        file_cache,
        use_cache,
    )?;
    Ok(inputs
        .into_iter()
        .zip(linted)
        .map(|((path, _), linted)| {
            let source = path.display().to_string();
            match linted {
                Some(linted) => report_from(source, linted).0,
                None => FileReport {
                    source,
                    ignored: true,
                    ..FileReport::default()
                },
            }
        })
        .collect())
}

/// Prints the report and picks the exit code.
fn finish(
    cli: &Cli,
    cwd: &Path,
    reports: &[FileReport],
    code_printed: bool,
    formatter: Formatter,
    max_warnings: Option<usize>,
) -> CliResult<u8> {
    let warnings: usize = reports.iter().map(|report| report.warnings.len()).sum();

    // Stylelint decides on colour, links and wrapping from `process.stdout`, although the
    // report itself goes to stderr.
    let terminal = Terminal::detect();
    let text = format_report(cwd, reports, formatter, cli.color_flag(), &terminal);

    io::stderr()
        .lock()
        .write_all(text.as_bytes())
        .map_err(CliError::failure)?;
    // The output file is written once there is a report or printed code.
    if let Some(path) = &cli.output_file
        && has_output(&text, code_printed)
    {
        write_output_file(path, &text)?;
    }

    if reports.iter().any(|report| report.errored) {
        Ok(EXIT_LINT)
    } else if let Some(max) = max_warnings
        && warnings > max
    {
        let colored = color_enabled(cli.color_flag(), &terminal);
        let notice = max_warnings_exceeded_text(warnings, max, colored, EOL);
        let _ = io::stderr().write_all(notice.as_bytes());
        Ok(EXIT_LINT)
    } else {
        Ok(EXIT_OK)
    }
}

/// The formatter that `--formatter` names. Stylelint accepts any string and reports an
/// error when it is none of its built-in formatters, so clap does not check the name.
#[cfg(test)]
fn checked_formatter(cli: &Cli) -> Result<Formatter, &'static str> {
    Formatter::from_name(cli.formatter_name()).ok_or(Formatter::invalid_option_message())
}

fn print_config(cli: &Cli) -> CliResult<u8> {
    if cli.paths.len() != 1 {
        return Err(CliError::failure(
            "The --print-config option must be used with exactly one file path.",
        ));
    }
    let raw = cli.paths[0].to_string_lossy();
    if raw.contains(['*', '?', '[', ']', '{', '}', '(', ')']) {
        return Err(CliError::failure(
            "The --print-config option does not support globs.",
        ));
    }
    let cwd = std::env::current_dir().map_err(CliError::failure)?;
    let file = absolute(&cwd, &cli.paths[0]);
    let config_basedir = cli.config_basedir.as_deref().map(|dir| absolute(&cwd, dir));
    let mut pool = ConfigPool::with_config_basedir(
        cli.config.as_deref(),
        &cwd,
        LintPatch::default(),
        config_basedir.as_deref(),
    );
    let directory = file.parent().map_or_else(|| cwd.clone(), Path::to_path_buf);
    let value = match pool.maybe_config_index(&directory, &file)? {
        Some(index) => pool.configs()[index].config().print_value(&file),
        None => serde_json::Value::Null,
    };
    let text = serde_json::to_string_pretty(&value).map_err(CliError::failure)?;
    write_stdout(&text)?;
    Ok(EXIT_OK)
}

/// Whether the output file should be written. It returns early when there is neither a
/// report nor printed code, and otherwise writes the report, even an empty one.
fn has_output(report: &str, code_printed: bool) -> bool {
    !report.is_empty() || code_printed
}

/// `EOL` of `node:os`.
const EOL: &str = if cfg!(windows) { "\r\n" } else { "\n" };

/// Wraps `text` in an SGR sequence with the open code `open` and reset code `close`.
fn style_sgr(colored: bool, open: &str, close: &str, text: &str) -> String {
    if colored {
        format!("\u{1b}[{open}m{text}\u{1b}[{close}m")
    } else {
        text.to_owned()
    }
}

/// Text printed after the report when `--max-warnings` is exceeded.
fn max_warnings_exceeded_text(found: usize, max: usize, colored: bool, eol: &str) -> String {
    let label = style_sgr(colored, "31", "39", "Max warnings exceeded: ");
    let allowed = style_sgr(colored, "2", "22", &format!("{max} allowed{eol}{eol}"));
    format!("{eol}{label}{found} found. {allowed}")
}

/// Creates the output file's directory and writes the report without terminal control
/// sequences.
fn write_output_file(path: &Path, report: &str) -> CliResult<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| CliError::io(parent, error))?;
    }
    fs::write(path, strip_terminal_sequences(report).as_bytes())
        .map_err(|error| CliError::io(path, error))
}

fn lsp_options(cli: &Cli, cwd: &Path) -> oslint_language_server::Options {
    let config = cli.config.as_deref().map(|path| absolute(cwd, path));
    let config_basedir = cli
        .config_basedir
        .as_deref()
        .map(|path| absolute(cwd, path));
    let ignore_path = cli
        .ignore_path
        .iter()
        .map(|path| absolute(cwd, path))
        .collect();
    oslint_language_server::Options {
        cwd: cwd.to_path_buf(),
        config,
        config_basedir,
        patch: cli_patch(cli),
        custom_syntax: cli.custom_syntax.as_deref().and_then(syntax_from_name),
        quiet: cli.quiet,
        validate: cli.validate(),
        ignore_path,
        ignore_pattern: cli.ignore_pattern.clone(),
        default_ignores: !cli.disable_default_ignores,
    }
}

fn run_lsp(cli: &Cli) -> CliResult<u8> {
    let cwd = std::env::current_dir().map_err(CliError::failure)?;
    oslint_language_server::run_stdio(lsp_options(cli, &cwd)).map_err(CliError::failure)?;
    Ok(EXIT_OK)
}

fn lint(cli: Cli) -> CliResult<u8> {
    if cli.print_config {
        return print_config(&cli);
    }
    if let Some(name) = cli.custom_syntax.as_deref()
        && syntax_from_name(name).is_none()
    {
        return Err(CliError::new(
            EXIT_USAGE,
            format!("Unsupported customSyntax: {name}"),
        ));
    }
    if cli.lsp {
        return run_lsp(&cli);
    }
    if cli.paths.is_empty() && io::stdin().is_terminal() {
        if cli.stdin {
            return Err(CliError::failure("No piped input for --stdin"));
        }
        Cli::command().print_help().map_err(CliError::failure)?;
        return Ok(EXIT_OK);
    }
    let cwd = std::env::current_dir().map_err(CliError::failure)?;
    let config_basedir = cli.config_basedir.as_deref().map(|dir| absolute(&cwd, dir));
    let mut pool = ConfigPool::with_config_basedir(
        cli.config.as_deref(),
        &cwd,
        cli_patch(&cli),
        config_basedir.as_deref(),
    );
    let root_index = pool.maybe_config_index(&cwd, &cwd)?;
    let config_options = root_index
        .map(|index| config_global_options(pool.configs()[index].config()))
        .unwrap_or_default();
    let formatter_name = cli
        .formatter
        .clone()
        .or(config_options.formatter)
        .unwrap_or_else(|| "string".to_owned());
    let formatter = Formatter::from_name(&formatter_name)
        .ok_or_else(|| CliError::failure(Formatter::invalid_option_message()))?;
    // Stylelint's CLI only prints the notice and exits 2 when `--max-warnings` was
    // passed; a `maxWarnings` in the config still fills `maxWarningsExceeded` in the
    // Node API result, but the CLI ignores it.
    let max_warnings = cli.max_warnings;
    let allow_empty_input =
        cli.allow_empty_input || config_options.allow_empty_input.unwrap_or(false);
    let use_cache = cli.cache_flag().or(config_options.cache).unwrap_or(false);
    let cache_strategy = cli
        .cache_strategy
        .clone()
        .unwrap_or_else(|| "metadata".to_owned());
    let mut file_cache =
        project::FileCache::new(cli.cache_location.as_deref(), &cache_strategy, &cwd)
            .map_err(CliError::failure)?;
    if !use_cache {
        file_cache.destroy();
    }
    let ignores = Ignores::new(
        &cwd,
        &cli.ignore_path,
        &cli.ignore_pattern,
        !cli.disable_default_ignores,
    )?;
    let mut code_printed = false;
    let reports = if cli.paths.is_empty() {
        lint_stdin(&mut code_printed, &cli, &cwd, &ignores, &mut pool)?
    } else {
        lint_paths(
            &cli,
            &cwd,
            &ignores,
            &mut pool,
            allow_empty_input,
            use_cache,
            &mut file_cache,
        )?
    };
    finish(&cli, &cwd, &reports, code_printed, formatter, max_warnings)
}

/// Runs the CLI and returns the process exit code.
pub fn run(args: impl IntoIterator<Item = OsString>) -> u8 {
    match Cli::try_parse_from(args) {
        Ok(cli) => match lint(cli) {
            Ok(code) => code,
            Err(failure) => {
                let _ = writeln!(io::stderr(), "{}", failure.message);
                failure.code
            }
        },
        Err(error) => {
            let invalid = error.use_stderr();
            if error.print().is_err() {
                return EXIT_FAILURE;
            }
            if invalid { EXIT_USAGE } else { EXIT_OK }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Cli, ColorChoice, FileReport, FixMode, Fixable, Formatter, LoadedConfig, Path,
        StylelintWarning, checked_formatter, format_report, fs, lint_source,
        max_warnings_exceeded_text, write_output_file,
    };
    use clap::Parser;
    use oslint::{LintPatch, format::Terminal};
    use serde_json::{Value, json};

    fn loaded(config: Value) -> LoadedConfig {
        loaded_with(config, LintPatch::default())
    }

    fn loaded_with(config: Value, patch: LintPatch) -> LoadedConfig {
        LoadedConfig::from_json(config, &std::env::temp_dir(), patch).unwrap()
    }

    /// A terminal that is no tty, with Unicode symbols enabled.
    fn terminal() -> Terminal {
        Terminal {
            stdout_is_tty: false,
            columns: 80,
            hyperlinks: false,
            unicode: true,
        }
    }

    #[test]
    fn short_version_and_output_flags_match_stylelint() {
        let error = Cli::try_parse_from(["oslint", "-v"])
            .err()
            .expect("-v stops parsing");
        assert_eq!(error.kind(), clap::error::ErrorKind::DisplayVersion);
        let cli = Cli::try_parse_from(["oslint", "-o", "report.txt"]).unwrap();
        assert_eq!(
            cli.output_file,
            Some(std::path::PathBuf::from("report.txt"))
        );
    }

    #[test]
    fn cache_flags_parse_and_print_config_errors_match_stylelint() {
        let cli = Cli::try_parse_from(["oslint", "--cache"]).unwrap();
        assert_eq!(cli.cache_flag(), Some(true));
        let cli = Cli::try_parse_from(["oslint", "--no-cache"]).unwrap();
        assert_eq!(cli.cache_flag(), Some(false));
        let cli = Cli::try_parse_from([
            "oslint",
            "--cache",
            "--cache-location",
            ".cache",
            "--cache-strategy",
            "content",
        ])
        .unwrap();
        assert_eq!(cli.cache_location.as_deref(), Some(".cache"));
        assert_eq!(cli.cache_strategy.as_deref(), Some("content"));

        let cli = Cli::try_parse_from(["oslint", "--print-config"]).unwrap();
        let error = super::print_config(&cli).unwrap_err();
        assert_eq!(
            error.message,
            "The --print-config option must be used with exactly one file path."
        );
        let cli = Cli::try_parse_from(["oslint", "--print-config", "*.css"]).unwrap();
        let error = super::print_config(&cli).unwrap_err();
        assert_eq!(
            error.message,
            "The --print-config option does not support globs."
        );
    }

    #[test]
    fn only_the_formatters_of_stylelint_are_accepted() {
        for name in ["compact", "json", "string", "tap", "unix", "verbose"] {
            let cli = Cli::try_parse_from(["oslint", "--formatter", name]).unwrap();
            assert_eq!(
                format!("{:?}", checked_formatter(&cli).unwrap()).to_lowercase(),
                name
            );
        }
        for name in ["github", "text", "JSON", "nope"] {
            assert!(
                checked_formatter(&Cli::try_parse_from(["oslint", "--formatter", name]).unwrap())
                    .is_err(),
                "Expected formatter {name:?} to be rejected"
            );
        }
    }

    #[test]
    fn the_stdin_label_matches_stylelint_input_id() {
        // Stylelint labels input that has no file name with the id PostCSS gives it.
        let config = loaded(json!({ "rules": { "color-no-hex": true } }));
        let cli = Cli::try_parse_from(["oslint"]).unwrap();
        let (report, _) = lint_source("a { color: #fff; }", None, &config, &cli);
        assert_eq!(report.source, "<input css 1>");
    }

    #[test]
    fn rule_metadata_comes_from_the_rules_that_ran() {
        let config = loaded(json!({
            "rules": { "color-hex-length": "short", "color-no-hex": true }
        }));
        let cli = Cli::try_parse_from(["oslint"]).unwrap();
        let (report, _) = lint_source("a { color: #ffffff; }", None, &config, &cli);
        let metadata = super::rule_metadata_of(&[report]);
        let mut names: Vec<&str> = metadata.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["color-hex-length", "color-no-hex"]);
        let short = &metadata["color-hex-length"];
        assert_eq!(
            short.url.as_deref(),
            Some("https://stylelint.io/user-guide/rules/color-hex-length/")
        );
        assert_eq!(short.fixable, Fixable::Yes);
        assert!(!short.deprecated);
        assert_eq!(metadata["color-no-hex"].fixable, Fixable::No);
    }

    #[test]
    fn a_custom_url_is_put_on_the_warnings_of_its_rule_only() {
        // Stylelint copies the `url` secondary option of a rule to the warnings of that rule;
        // the warnings of other rules get none.
        let config = loaded(json!({
            "rules": {
                "color-hex-length": "short",
                "color-no-hex": [true, { "url": "https://example.com/hex" }]
            }
        }));
        let cli = Cli::try_parse_from(["oslint"]).unwrap();
        let (report, _) = lint_source("a { color: #ffffff; }", None, &config, &cli);
        let cwd = std::env::current_dir().unwrap();
        let text = format_report(
            &cwd,
            &[report],
            Formatter::Json,
            ColorChoice::Never,
            &terminal(),
        );
        let parsed: Value = serde_json::from_str(&text).unwrap();
        let warnings = parsed[0]["warnings"].as_array().unwrap();
        let url_of = |rule: &str| {
            warnings
                .iter()
                .find(|warning| warning["rule"] == rule)
                .map(|warning| warning["url"].clone())
        };
        assert_eq!(
            url_of("color-no-hex"),
            Some(json!("https://example.com/hex"))
        );
        assert_eq!(url_of("color-hex-length"), Some(Value::Null));
        // `url` is the last key of a warning, after `text`.
        assert!(
            text.contains(r#"(color-no-hex)","url":"https://example.com/hex"}"#),
            "{text}"
        );
    }

    #[test]
    fn an_unknown_formatter_is_reported_without_a_stack_differs_from_stylelint() {
        let cli = Cli::try_parse_from(["oslint", "--formatter", "github"]).unwrap();
        let message = checked_formatter(&cli).unwrap_err();
        assert_eq!(message, Formatter::invalid_option_message());
        assert!(!message.contains("\n    at "));
    }

    #[test]
    fn the_verbose_formatter_reports_problems_fixed_like_stylelint() {
        let config = loaded(json!({ "rules": { "color-hex-length": "short" } }));
        let cli = Cli::try_parse_from(["oslint", "--fix"]).unwrap();
        let (report, fixed) = lint_source("a { color: #ffffff; }", None, &config, &cli);
        assert!(report.autofixed);
        assert!(fixed.is_some());
        let cwd = std::env::current_dir().unwrap();
        let text = format_report(
            &cwd,
            &[report],
            Formatter::Verbose,
            ColorChoice::Never,
            &terminal(),
        );
        assert!(
            text.contains("1 problem fixed\n  color-hex-length: 1\n"),
            "{text}"
        );
    }

    fn warning_report(cwd: &Path, file: &str, severity: &'static str, text: &str) -> FileReport {
        FileReport {
            source: cwd.join(file).display().to_string(),
            warnings: vec![StylelintWarning {
                line: 1,
                column: 2,
                end_line: 1,
                end_column: 5,
                rule: "example-rule",
                severity,
                text: text.into(),
                fix: None,
            }],
            ..FileReport::default()
        }
    }

    #[test]
    fn verbose_formatter_lists_sources_and_warning_severities() {
        let cwd = std::env::current_dir().unwrap();
        let cli = Cli::try_parse_from(["oslint", "--formatter", "verbose"]).unwrap();
        assert_eq!(checked_formatter(&cli), Ok(Formatter::Verbose));
        let reports = [
            warning_report(&cwd, "a.css", "error", "Unexpected foo"),
            warning_report(&cwd, "b.css", "warning", "Unexpected Φë▓a"),
        ];
        let report_of = |reports: &[FileReport]| {
            format_report(
                &cwd,
                reports,
                checked_formatter(&cli).unwrap(),
                ColorChoice::Never,
                &terminal(),
            )
        };
        assert_eq!(
            report_of(&reports[..1]),
            format!(
                "\na.css\n  1:2  \u{2716}  Unexpected foo  example-rule\n\n\u{2716} 1 problem (1 error, 0 warnings)\n\n1 source checked\n  {}\n\n1 error found\n  example-rule: 1\n\n",
                cwd.join("a.css").display()
            )
        );
        let both = report_of(&reports);
        assert!(
            both.contains("a.css\n  1:2  \u{2716}  Unexpected foo  example-rule\n"),
            "{both}"
        );
        assert!(
            both.contains("b.css\n  1:2  \u{26a0}  Unexpected Φë▓a  example-rule\n"),
            "{both}"
        );
        assert!(
            both.contains("\n\u{2716} 2 problems (1 error, 1 warning)\n"),
            "{both}"
        );
        assert!(
            both.contains(&format!(
                "2 sources checked\n  {}\n  {}\n",
                cwd.join("a.css").display(),
                cwd.join("b.css").display()
            )),
            "{both}"
        );
    }

    #[test]
    fn only_verbose_text_reports_a_summary_without_warnings() {
        let cwd = std::env::current_dir().unwrap();
        let reports = [FileReport {
            source: cwd.join("clean.css").display().to_string(),
            ..FileReport::default()
        }];
        let report_as =
            |formatter| format_report(&cwd, &reports, formatter, ColorChoice::Never, &terminal());
        assert_eq!(report_as(Formatter::String), "");
        assert_eq!(
            report_as(Formatter::Verbose),
            format!(
                "\n1 source checked\n  {}\n\n0 problems found\n\n",
                cwd.join("clean.css").display()
            )
        );
    }

    #[test]
    fn the_max_warnings_notice_is_plain_without_colour() {
        assert_eq!(
            max_warnings_exceeded_text(5, 3, false, "\n"),
            "\nMax warnings exceeded: 5 found. 3 allowed\n\n"
        );
        assert_eq!(
            max_warnings_exceeded_text(1, 0, false, "\r\n"),
            "\r\nMax warnings exceeded: 1 found. 0 allowed\r\n\r\n"
        );
    }

    #[test]
    fn the_max_warnings_notice_is_red_then_dim_with_colour() {
        let text = max_warnings_exceeded_text(5, 3, true, "\n");
        assert!(
            text.starts_with("\n\u{1b}[31mMax warnings exceeded: "),
            "{text:?}"
        );
        assert!(text.contains("5 found. \u{1b}[2m3 allowed"), "{text:?}");
    }

    #[test]
    fn the_output_file_is_written_for_an_empty_report_when_fixed_code_is_printed() {
        assert!(super::has_output("", true));
        assert!(super::has_output("report", false));
        assert!(super::has_output("report", true));
        assert!(!super::has_output("", false));
    }

    #[test]
    fn the_output_file_gets_the_report_without_control_sequences_in_new_directories() {
        let dir = std::env::temp_dir().join(format!("oslint-output-file-{}", std::process::id()));
        let path = dir.join("nested").join("report.txt");
        write_output_file(&path, "\u{1b}[31mred\u{1b}[39m text\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "red text\n");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn json_formatter_serializes_public_warning_fields_without_edit_data() {
        let cwd = Path::new("project");
        let cli = Cli::try_parse_from(["oslint", "--formatter", "json"]).unwrap();
        let config = loaded(json!({"rules": {"color-hex-length": "short"}}));
        let (report, _) = lint_source("a { color: #ffffff; }", None, &config, &cli);
        assert!(report.warnings[0].fix.is_some());
        let output = format_report(
            cwd,
            &[report],
            checked_formatter(&cli).unwrap(),
            ColorChoice::Never,
            &terminal(),
        );
        // `JSON.stringify` output: no trailing newline, no `ignored`/`autofixed` unless true.
        assert!(!output.ends_with('\n'));
        assert_eq!(
            output,
            r##"[{"source":"<input css 1>","deprecations":[],"invalidOptionWarnings":[],"parseErrors":[],"errored":true,"warnings":[{"line":1,"column":12,"endLine":1,"endColumn":19,"rule":"color-hex-length","severity":"error","text":"Expected \"#ffffff\" to be \"#fff\" (color-hex-length)"}]}]"##
        );
    }

    #[test]
    fn compute_edit_info_adds_fix_to_json_output() {
        let cwd = Path::new("project");
        let cli =
            Cli::try_parse_from(["oslint", "--formatter", "json", "--compute-edit-info"]).unwrap();
        let config = loaded_with(
            json!({"rules": {"color-hex-length": "short"}}),
            super::cli_patch(&cli),
        );
        let source = "a { color: #ffffff; }";
        let (report, _) = lint_source(source, None, &config, &cli);
        let output = format_report(
            cwd,
            &[report],
            checked_formatter(&cli).unwrap(),
            ColorChoice::Never,
            &terminal(),
        );
        let value: Value = serde_json::from_str(&output).unwrap();
        let fix = &value[0]["warnings"][0]["fix"];
        let start = fix["range"][0].as_u64().unwrap() as usize;
        let end = fix["range"][1].as_u64().unwrap() as usize;
        let mut fixed = source.to_owned();
        fixed.replace_range(start..end, fix["text"].as_str().unwrap());
        assert_eq!(fixed, "a { color: #fff; }");
    }

    #[test]
    fn fix_flag_parses_modes() {
        let mode = |args: &[&str]| Cli::try_parse_from(args).unwrap().fix_mode();
        assert_eq!(mode(&["oslint"]), None);
        assert_eq!(mode(&["oslint", "--fix"]), Some(FixMode::Strict));
        assert_eq!(mode(&["oslint", "--fix=strict"]), Some(FixMode::Strict));
        assert_eq!(mode(&["oslint", "--fix=lax"]), Some(FixMode::Lax));
        assert!(Cli::try_parse_from(["oslint", "--fix=bogus"]).is_err());
        // A bare `--fix` does not swallow the following path.
        let cli = Cli::try_parse_from(["oslint", "--fix", "a.css"]).unwrap();
        assert_eq!(cli.fix_mode(), Some(FixMode::Strict));
        assert_eq!(cli.paths, [std::path::PathBuf::from("a.css")]);
    }

    #[test]
    fn fix_applies_safe_fixes_to_the_text() {
        let cli = Cli::try_parse_from(["oslint", "--fix=lax"]).unwrap();
        let config = loaded(json!({"rules": {"color-hex-length": "short"}}));
        let (report, fixed) = lint_source("a { color: #ffffff; }", None, &config, &cli);
        assert_eq!(fixed.as_deref(), Some("a { color: #fff; }"));
        assert!(report.autofixed);
        assert!(report.edit_infos.is_empty());
    }

    #[test]
    fn configured_ignore_files_match_paths_under_the_config_directory() {
        let cwd = std::env::current_dir().unwrap();
        let root = cwd.join("project");
        let config = LoadedConfig::from_json(
            json!({"ignoreFiles": ["vendor/**"]}),
            &root,
            LintPatch::default(),
        )
        .unwrap();
        assert!(config.is_ignored(&root.join("vendor/reset.css")));
        assert!(!config.is_ignored(&root.join("src/reset.css")));
        assert!(!config.is_ignored(&cwd.join("vendor/reset.css")));
    }

    #[test]
    fn disable_flags_reach_the_lint_run() {
        let cli = Cli::try_parse_from([
            "oslint",
            "--report-needless-disables",
            "--report-unscoped-disables",
        ])
        .unwrap();
        let config = loaded_with(
            json!({"rules": {"block-no-empty": true}}),
            super::cli_patch(&cli),
        );
        let source = "/* stylelint-disable */\na { color: red; }\n";
        let (report, _) = lint_source(source, None, &config, &cli);
        let rules: Vec<_> = report.warnings.iter().map(|w| w.rule).collect();
        assert!(rules.contains(&"--report-needless-disables"));
        assert!(rules.contains(&"--report-unscoped-disables"));
    }

    #[test]
    fn a_false_flag_leaves_the_configured_report_alone() {
        let cli = Cli::try_parse_from(["oslint"]).unwrap();
        let patch = oslint::project::LintFlags {
            report_needless_disables: Some(false),
            ..oslint::project::LintFlags::default()
        }
        .patch();
        let config = loaded_with(
            json!({"rules": {"block-no-empty": true}, "reportNeedlessDisables": true}),
            patch,
        );
        let source = "/* stylelint-disable */\na { color: red; }\n";
        let (report, _) = lint_source(source, None, &config, &cli);
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.rule == "--report-needless-disables")
        );
    }

    #[test]
    fn a_true_flag_replaces_the_configured_report_as_a_whole() {
        let cli = Cli::try_parse_from(["oslint"]).unwrap();
        let config_json = json!({
            "rules": {"block-no-empty": true},
            "reportNeedlessDisables": [true, {"except": ["block-no-empty"]}],
        });
        let source = "/* stylelint-disable block-no-empty */\na { color: red; }\n";
        let reports_needless = |patch: LintPatch| {
            let config = loaded_with(config_json.clone(), patch);
            let (report, _) = lint_source(source, None, &config, &cli);
            report
                .warnings
                .iter()
                .any(|w| w.rule == "--report-needless-disables")
        };
        assert!(!reports_needless(LintPatch::default()));
        let flag = oslint::project::LintFlags {
            report_needless_disables: Some(true),
            ..oslint::project::LintFlags::default()
        }
        .patch();
        assert!(reports_needless(flag));
    }

    #[test]
    fn a_rule_set_to_null_is_in_scope_for_invalid_scope_disables() {
        let cli = Cli::try_parse_from(["oslint"]).unwrap();
        let config = loaded_with(
            json!({
                "rules": {"block-no-empty": null},
                "reportInvalidScopeDisables": true,
            }),
            LintPatch::default(),
        );
        let source = "/* stylelint-disable block-no-empty, color-no-hex */\na { color: red; }\n";
        let (report, _) = lint_source(source, None, &config, &cli);
        let invalid: Vec<_> = report
            .warnings
            .iter()
            .filter(|w| w.rule == "--report-invalid-scope-disables")
            .collect();
        assert_eq!(invalid.len(), 1);
        assert!(
            invalid[0].text.contains("color-no-hex"),
            "{}",
            invalid[0].text
        );
    }

    #[test]
    fn colour_and_validate_flags_parse() {
        assert!(Cli::try_parse_from(["oslint", "--color", "--no-color"]).is_err());
        let cli = Cli::try_parse_from(["oslint", "--no-color"]).unwrap();
        assert_eq!(cli.color_flag(), ColorChoice::Never);

        let cli = Cli::try_parse_from(["oslint", "--no-validate", "--validate"]).unwrap();
        assert!(cli.validate());
        let cli = Cli::try_parse_from(["oslint", "--no-validate"]).unwrap();
        assert!(!cli.validate());
    }

    #[test]
    fn custom_syntax_overrides_the_extension() {
        let cli = Cli::try_parse_from(["oslint", "--custom-syntax", "postcss-scss"]).unwrap();
        let config = loaded(json!({"rules": {"block-no-empty": true}}));
        let (report, _) = lint_source("a { b { } }", None, &config, &cli);
        assert!(report.warnings.iter().all(|w| w.rule != "CssSyntaxError"));
    }
}
