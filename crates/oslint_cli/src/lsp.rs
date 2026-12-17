//! Language server entry point for `--lsp`.

use std::path::Path;

use oslint::{file_kind::syntax_from_name, project::absolute};

use super::{
    Cli, Exit,
    error::{CliError, CliResult},
};

pub(super) fn run_lsp(cli: &Cli) -> CliResult<Exit> {
    let cwd = std::env::current_dir().map_err(CliError::failure)?;
    oslint_language_server::run_stdio(options(cli, &cwd)).map_err(CliError::failure)?;
    Ok(Exit::Ok)
}

fn options(cli: &Cli, cwd: &Path) -> oslint_language_server::Options {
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
        patch: super::cli_patch(cli),
        custom_syntax: cli.custom_syntax.as_deref().and_then(syntax_from_name),
        quiet: cli.quiet,
        validate: cli.validate(),
        ignore_path,
        ignore_pattern: cli.ignore_pattern.clone(),
        default_ignores: !cli.disable_default_ignores,
    }
}
