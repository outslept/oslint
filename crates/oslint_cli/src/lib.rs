//! Command line application and library entry point for `oslint`.
//!
//! `main.rs` only delegates to [`run`]; argument parsing, exit codes and the
//! lint workflow live here, with reporting, output and LSP dispatch in flat
//! submodules. The lint run itself (configs, ignores, linting, fixes) lives in
//! the `oslint` library.

mod error;
mod lsp;
mod output;
mod report;

use std::{
    ffi::OsString,
    io::{self, IsTerminal, Read as _, Write as _},
    path::{Path, PathBuf},
};

use clap::{CommandFactory, Parser, ValueEnum};

use oslint::{
    ConfigPool, LintFlags, LintPatch, LintSettings, Linted, RunCache, RunConfig, RunConfigIssue,
    RunIgnores, RunInput, RunOutput, RunOverrides, RunRequest, RunRule, SourceText, absolute,
    diagnostic::{EditInfo, StylelintWarning},
    file_kind::syntax_from_name,
    format::{ColorChoice, Formatter, Terminal, color_enabled},
    runner::FixMode,
};

use self::{
    error::{CliError, CliResult},
    lsp::run_lsp,
    output::{
        LINE_ENDING, has_output, max_warnings_exceeded_text, write_output_file, write_stdout,
    },
    report::format_report,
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

/// Successful run outcome: clean or lint problems found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Exit {
    Ok,
    Lint,
}

impl Exit {
    const fn exit_code(self) -> u8 {
        match self {
            Self::Ok => EXIT_OK,
            Self::Lint => EXIT_LINT,
        }
    }
}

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

    fn cache_choice(&self) -> CacheChoice {
        if self.cache {
            CacheChoice::Enabled
        } else if self.no_cache {
            CacheChoice::Disabled
        } else {
            CacheChoice::Auto
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CacheChoice {
    #[default]
    Auto,
    Enabled,
    Disabled,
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
    rules: Vec<RunRule>,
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
fn report_config_issues(
    issues: &[RunConfigIssue],
    config_error_path: Option<&Path>,
) -> CliResult<()> {
    let mut stderr = io::stderr().lock();
    for entry in issues {
        let Some(path) = &entry.config_path else {
            continue;
        };
        let label = if entry.issue.is_error() {
            "error"
        } else {
            "warning"
        };
        let _ = writeln!(
            stderr,
            "oslint: {}: config {label}: {}",
            path.display(),
            entry.issue
        );
    }
    match config_error_path {
        Some(path) => Err(CliError::config(format!(
            "{}: invalid configuration",
            path.display()
        ))),
        None => Ok(()),
    }
}

fn report_from(source: String, linted: Linted) -> FileReport {
    let Linted {
        warnings,
        edit_infos,
        fixed: _,
        autofixed,
        fixed_rules,
        rules,
        cached,
    } = linted;
    FileReport {
        source,
        errored: warnings.iter().any(|warning| warning.severity == "error"),
        warnings,
        ignored: cached,
        autofixed,
        edit_infos,
        rules,
        fixed_rules,
    }
}

#[cfg(test)]
fn lint_source(
    source: &str,
    path: Option<&Path>,
    config: &oslint::LoadedConfig,
    cli: &Cli,
) -> (FileReport, Option<String>) {
    let label = path.map_or_else(|| "<input css 1>".into(), |path| path.display().to_string());
    let linted = oslint::lint_source(source, path, config, lint_settings(cli));
    let fixed = linted.fixed.clone();
    (report_from(label, linted), fixed)
}

/// Prints the report and picks the exit code.
fn finish(
    cli: &Cli,
    cwd: &Path,
    reports: &[FileReport],
    code_printed: bool,
    formatter: Formatter,
    max_warnings: Option<usize>,
) -> CliResult<Exit> {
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
        Ok(Exit::Lint)
    } else if let Some(max) = max_warnings
        && warnings > max
    {
        let colored = color_enabled(cli.color_flag(), &terminal);
        let notice = max_warnings_exceeded_text(warnings, max, colored, LINE_ENDING);
        let _ = io::stderr().write_all(notice.as_bytes());
        Ok(Exit::Lint)
    } else {
        Ok(Exit::Ok)
    }
}

/// The formatter that `--formatter` names. Stylelint accepts any string and reports an
/// error when it is none of its built-in formatters, so clap does not check the name.
#[cfg(test)]
fn checked_formatter(cli: &Cli) -> Result<Formatter, &'static str> {
    Formatter::from_name(cli.formatter_name()).ok_or(Formatter::invalid_option_message())
}

fn print_config(cli: &Cli) -> CliResult<Exit> {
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
    Ok(Exit::Ok)
}

fn lint(cli: Cli) -> CliResult<Exit> {
    if cli.print_config {
        return print_config(&cli);
    }
    if let Some(name) = cli.custom_syntax.as_deref()
        && syntax_from_name(name).is_none()
    {
        return Err(CliError::usage(format!("Unsupported customSyntax: {name}")));
    }
    if cli.lsp {
        return run_lsp(&cli);
    }
    if cli.paths.is_empty() && io::stdin().is_terminal() {
        if cli.stdin {
            return Err(CliError::failure("No piped input for --stdin"));
        }
        Cli::command().print_help().map_err(CliError::failure)?;
        return Ok(Exit::Ok);
    }
    let cwd = std::env::current_dir().map_err(CliError::failure)?;
    let config_basedir = cli.config_basedir.as_deref().map(|dir| absolute(&cwd, dir));
    let (input, stdin_source) = if cli.paths.is_empty() {
        // Decode like a file: invalid UTF-8 is replaced and a BOM is stripped, so a stray
        // byte on stdin does not abort the run and positions match the file case.
        let mut bytes = Vec::new();
        io::stdin()
            .read_to_end(&mut bytes)
            .map_err(CliError::failure)?;
        let source = SourceText::from_bytes(bytes);
        let text = source.text().to_owned();
        (
            RunInput::Code {
                text,
                filename: cli.stdin_filename.clone(),
            },
            Some(source),
        )
    } else {
        (RunInput::Files(cli.paths.clone()), None)
    };
    let overrides = RunOverrides {
        formatter: cli.formatter.clone(),
        max_warnings: cli.max_warnings,
        allow_empty_input: cli.allow_empty_input.then_some(true),
        cache: match cli.cache_choice() {
            CacheChoice::Enabled => Some(true),
            CacheChoice::Disabled => Some(false),
            CacheChoice::Auto => None,
        },
        validate: Some(cli.validate()),
    };
    let RunOutput {
        cwd,
        formatter,
        files,
        fixed_code,
        config_issues,
        config_error_path,
        ..
    } = oslint::run(RunRequest {
        cwd,
        input,
        config: RunConfig::File {
            path: cli.config.clone(),
            basedir: config_basedir,
        },
        patch: cli_patch(&cli),
        settings: lint_settings(&cli),
        overrides,
        default_formatter: Formatter::String,
        ignores: RunIgnores {
            paths: cli.ignore_path.clone(),
            patterns: cli.ignore_pattern.clone(),
            default_ignores: !cli.disable_default_ignores,
        },
        cache: RunCache {
            location: cli.cache_location.clone(),
            strategy: cli.cache_strategy.clone(),
        },
        abort_on_config_error: true,
    })?;
    report_config_issues(&config_issues, config_error_path.as_deref())?;
    let mut code_printed = false;
    if let Some(fixed) = fixed_code {
        let fixed = match stdin_source {
            Some(source) => source.restore_bom(&fixed),
            None => fixed,
        };
        write_stdout(&fixed)?;
        // The `code` of Stylelint counts only when it is not empty.
        code_printed = !fixed.is_empty();
    }
    let mut reports = Vec::with_capacity(files.len());
    for file in files {
        match file.linted {
            Some(linted) => reports.push(report_from(file.source, linted)),
            None => reports.push(FileReport {
                source: file.source,
                ignored: true,
                ..FileReport::default()
            }),
        }
    }
    // Stylelint's CLI only prints the notice and exits 2 when `--max-warnings` was
    // passed; a `maxWarnings` in the config still fills `maxWarningsExceeded` in the
    // Node API result, but the CLI ignores it.
    finish(
        &cli,
        &cwd,
        &reports,
        code_printed,
        formatter,
        cli.max_warnings,
    )
}

/// Runs the CLI and returns the process exit code.
pub fn run(args: impl IntoIterator<Item = OsString>) -> u8 {
    match Cli::try_parse_from(args) {
        Ok(cli) => match lint(cli) {
            Ok(exit) => exit.exit_code(),
            Err(failure) => {
                let _ = writeln!(io::stderr(), "{failure}");
                failure.exit_code()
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
mod tests;
