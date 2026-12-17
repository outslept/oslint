//! Command line application and library entry point for `oslint`.
//!
//! `main.rs` only delegates to [`run`]; argument parsing, exit codes and the
//! lint workflow live here, with reporting, output and LSP dispatch in flat
//! submodules. The lint run itself (configs, ignores, linting, fixes) lives in
//! `oslint::project`.

mod error;
mod lsp;
mod output;
mod report;

use std::{
    ffi::OsString,
    io::{self, IsTerminal, Read as _, Write as _},
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::{CommandFactory, Parser, ValueEnum};

use oslint::{
    LintPatch,
    diagnostic::{EditInfo, StylelintWarning},
    file_kind::syntax_from_name,
    format::{ColorChoice, Formatter, Terminal, color_enabled},
    project::{
        self, ConfigPool, Ignores, LintFlags, LintSettings, Linted, LoadedConfig, SourceText,
        absolute,
    },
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

const DEFAULT_FORMATTER: &str = "string";
const DEFAULT_CACHE_STRATEGY: &str = "metadata";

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
        .as_deref()
        .or(config_options.formatter.as_deref())
        .unwrap_or(DEFAULT_FORMATTER);
    let formatter = Formatter::from_name(formatter_name)
        .ok_or_else(|| CliError::failure(Formatter::invalid_option_message()))?;
    // Stylelint's CLI only prints the notice and exits 2 when `--max-warnings` was
    // passed; a `maxWarnings` in the config still fills `maxWarningsExceeded` in the
    // Node API result, but the CLI ignores it.
    let max_warnings = cli.max_warnings;
    let allow_empty_input =
        cli.allow_empty_input || config_options.allow_empty_input.unwrap_or(false);
    let use_cache = match cli.cache_choice() {
        CacheChoice::Enabled => true,
        CacheChoice::Disabled => false,
        CacheChoice::Auto => config_options.cache.unwrap_or(false),
    };
    let mut file_cache = project::FileCache::new(
        cli.cache_location.as_deref(),
        cli.cache_strategy
            .as_deref()
            .unwrap_or(DEFAULT_CACHE_STRATEGY),
        &cwd,
    )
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
pub fn run(args: impl IntoIterator<Item = OsString>) -> ExitCode {
    match Cli::try_parse_from(args) {
        Ok(cli) => match lint(cli) {
            Ok(exit) => ExitCode::from(exit.exit_code()),
            Err(failure) => {
                let _ = writeln!(io::stderr(), "{failure}");
                ExitCode::from(failure.exit_code())
            }
        },
        Err(error) => {
            let invalid = error.use_stderr();
            if error.print().is_err() {
                return ExitCode::from(EXIT_FAILURE);
            }
            ExitCode::from(if invalid { EXIT_USAGE } else { EXIT_OK })
        }
    }
}

#[cfg(test)]
mod tests;
