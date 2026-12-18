//! CLI failures and their process exit codes.

use std::{fmt, io, path::Path};

use oxstyle::{ErrorKind, ProjectError, ResolveError};

use super::{EXIT_CONFIG, EXIT_FAILURE, EXIT_USAGE};

/// A failure that ends the run after printing its message to stderr.
#[derive(Debug)]
pub(super) struct CliError {
    kind: ErrorKind,
    message: String,
}

impl CliError {
    fn new(kind: ErrorKind, error: impl fmt::Display) -> Self {
        Self {
            kind,
            message: error.to_string(),
        }
    }

    /// Runtime failures that are not I/O (exit 1).
    pub(super) fn failure(error: impl fmt::Display) -> Self {
        Self::new(ErrorKind::Lint, error)
    }

    pub(super) fn config(error: impl fmt::Display) -> Self {
        Self::new(ErrorKind::Config, error)
    }

    pub(super) fn io(error: impl fmt::Display) -> Self {
        Self::new(ErrorKind::Io, error)
    }

    pub(super) fn io_path(path: &Path, error: io::Error) -> Self {
        Self::io(format!("{}: {error}", path.display()))
    }

    pub(super) fn exit_code(&self) -> u8 {
        match self.kind {
            ErrorKind::Usage => EXIT_USAGE,
            ErrorKind::Config => EXIT_CONFIG,
            ErrorKind::Io | ErrorKind::Lint => EXIT_FAILURE,
        }
    }
}

impl From<ProjectError> for CliError {
    fn from(error: ProjectError) -> Self {
        Self {
            kind: error.kind(),
            message: error.to_string(),
        }
    }
}

impl From<ResolveError> for CliError {
    fn from(error: ResolveError) -> Self {
        Self::config(error)
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CliError {}

pub(super) type CliResult<T> = Result<T, CliError>;
