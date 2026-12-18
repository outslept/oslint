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
#[derive(Clone, Debug)]
pub struct Options {
    /// Initial workspace root; replaced by client workspace folders when provided.
    pub cwd: PathBuf,
    /// Explicit configuration file path from the command line.
    pub config: Option<PathBuf>,
    /// Base directory for relative paths in the configuration.
    pub config_basedir: Option<PathBuf>,
    /// Command-line patches applied to resolved lint options.
    pub patch: LintPatch,
    /// Command-line custom syntax override.
    pub custom_syntax: Option<Syntax>,
    /// Run the rules with warning-severity reports suppressed.
    pub quiet: bool,
    /// Validate rule options while linting.
    pub validate: bool,
    /// Extra ignore files from the command line.
    pub ignore_path: Vec<PathBuf>,
    /// Extra ignore patterns from the command line.
    pub ignore_pattern: Vec<String>,
    /// Whether `node_modules` is ignored by default.
    pub default_ignores: bool,
}

/// Runs the language server over stdin/stdout on a fresh Tokio runtime.
///
/// # Errors
///
/// Returns an error when the Tokio runtime cannot be created or the server
/// fails to run.
pub fn run_stdio(options: Options) -> std::io::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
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
pub async fn run_server(options: Options) -> std::io::Result<()> {
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();
    let (service, socket) =
        tower_lsp_server::LspService::new(|client| Backend::new(client, options));
    tower_lsp_server::Server::new(stdin, stdout, socket)
        .serve(service)
        .await;
    Ok(())
}
