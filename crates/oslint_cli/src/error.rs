//! CLI failures and their process exit codes.

use std::{fmt, io, path::Path};

use oslint::project::ProjectError;

use super::{EXIT_CONFIG, EXIT_FAILURE, EXIT_USAGE};

/// A failure that ends the run after printing its message to stderr.
#[derive(Debug)]
pub(super) struct CliError {
    kind: CliErrorKind,
    message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CliErrorKind {
    Failure,
    Usage,
    Config,
}

impl CliErrorKind {
    const fn exit_code(self) -> u8 {
        match self {
            Self::Failure => EXIT_FAILURE,
            Self::Usage => EXIT_USAGE,
            Self::Config => EXIT_CONFIG,
        }
    }
}

impl CliError {
    pub(super) fn failure(error: impl fmt::Display) -> Self {
        Self {
            kind: CliErrorKind::Failure,
            message: error.to_string(),
        }
    }

    pub(super) fn usage(error: impl fmt::Display) -> Self {
        Self {
            kind: CliErrorKind::Usage,
            message: error.to_string(),
        }
    }

    pub(super) fn config(error: impl fmt::Display) -> Self {
        Self {
            kind: CliErrorKind::Config,
            message: error.to_string(),
        }
    }

    pub(super) fn io(path: &Path, error: io::Error) -> Self {
        Self::failure(format!("{}: {error}", path.display()))
    }

    pub(super) fn exit_code(&self) -> u8 {
        self.kind.exit_code()
    }
}

impl From<ProjectError> for CliError {
    fn from(error: ProjectError) -> Self {
        match error {
            ProjectError::Usage(message) => Self::usage(message),
            ProjectError::Failure(message) => Self::failure(message),
            ProjectError::Config(message) => Self::config(message),
        }
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CliError {}

pub(super) type CliResult<T> = Result<T, CliError>;
