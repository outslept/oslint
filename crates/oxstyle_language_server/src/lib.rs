//! Stylelint-compatible language server for `oxstyle`.
//!
//! The protocol surface follows `@stylelint/language-server`: settings under
//! `stylelint`, stylelint-prefixed commands and code-action kinds, diagnostics
//! with source `Stylelint`, disable-comment completions, code actions, document
//! formatting and workspace linting.

use std::path::PathBuf;

use oxstyle::{LintPatch, Syntax};

mod backend;
mod formatting;
mod lint;
mod position;
mod settings;

use backend::Backend;

/// Static configuration of the language server process.
#[derive(Debug)]
pub struct Options {
    pub cwd: PathBuf,
    pub config: Option<PathBuf>,
    pub config_basedir: Option<PathBuf>,
    pub patch: LintPatch,
    pub custom_syntax: Option<Syntax>,
    pub quiet: bool,
    pub validate: bool,
    pub ignore_path: Vec<PathBuf>,
    pub ignore_pattern: Vec<String>,
    pub default_ignores: bool,
}

/// Runs the language server over stdin/stdout on a fresh Tokio runtime.
///
/// # Errors
///
/// Returns an error when the Tokio runtime cannot be created.
pub fn run_stdio(options: Options) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    runtime.block_on(run_server(options))
}

/// Runs the language server over stdin/stdout.
///
/// Use this from an async entry point you already own; callers without a
/// runtime can use [`run_stdio`].
///
/// # Errors
///
/// Currently always returns `Ok(())`; the signature leaves room for startup
/// validation without breaking callers.
pub async fn run_server(options: Options) -> Result<(), String> {
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();
    let (service, socket) =
        tower_lsp_server::LspService::new(|client| Backend::new(client, options));
    tower_lsp_server::Server::new(stdin, stdout, socket)
        .serve(service)
        .await;
    Ok(())
}
