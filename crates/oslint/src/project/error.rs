//! Typed domain errors shared by the CLI, Node API and LSP.
//!
//! Frontends switch on [`ErrorKind`] (or on the structured error variants) instead of
//! matching message text to choose an exit code, API status or diagnostic severity.

use std::{
    error::Error,
    fmt, io,
    path::{Path, PathBuf},
};

use super::run::Formatter;
use crate::config::{ConfigError, ResolveError};

/// The coarse domain of a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// Invalid invocation or option shape.
    Usage,
    /// Configuration discovery, loading or validation.
    Config,
    /// Filesystem or environment I/O.
    Io,
    /// A lint-run failure that is not usage, config or I/O.
    Lint,
}

impl ErrorKind {
    /// Stable lower-case name for tests and diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Usage => "usage",
            Self::Config => "config",
            Self::Io => "io",
            Self::Lint => "lint",
        }
    }
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Invalid arguments or option values supplied to a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsageError {
    ConfigNotObject,
    ConflictingInput,
    MissingInput,
    InvalidResults,
    UnsupportedCustomSyntax(String),
    InvalidFixMode(String),
    /// A malformed path or glob; the message comes from the walker/glob parser.
    InvalidGlob(String),
}

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ConfigNotObject => f.write_str("config must be an object"),
            Self::ConflictingInput => f.write_str("Cannot use both `code` and `files` options"),
            Self::MissingInput => {
                f.write_str("You must pass stylelint a `files` glob or a `code` string")
            }
            Self::InvalidResults => f.write_str("results must be an array"),
            Self::UnsupportedCustomSyntax(name) => {
                write!(f, "Unsupported customSyntax: {name}")
            }
            Self::InvalidFixMode(mode) => write!(f, "Invalid fix mode: {mode}"),
            Self::InvalidGlob(message) => f.write_str(message),
        }
    }
}

/// Failures while discovering or loading configuration.
#[derive(Debug)]
pub enum ConfigFailure {
    /// Loading a file failed; the outer path is kept separately to preserve the
    /// `path: <ConfigError>` wording.
    Load {
        path: PathBuf,
        error: ConfigError,
    },
    /// An inline configuration could not be parsed.
    Inline(ConfigError),
    /// Ignore patterns from a config's `ignoreFiles` could not be compiled.
    IgnoreFiles(String),
    NoConfig {
        subject: PathBuf,
    },
}

impl fmt::Display for ConfigFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load { path, error } => write!(f, "{}: {error}", path.display()),
            Self::Inline(error) => error.fmt(f),
            Self::IgnoreFiles(message) => f.write_str(message),
            Self::NoConfig { subject } => {
                write!(f, "No configuration provided for {}", subject.display())
            }
        }
    }
}

impl From<ResolveError> for ConfigFailure {
    fn from(error: ResolveError) -> Self {
        match error {
            ResolveError::Load { path, error } => Self::Load { path, error },
            ResolveError::Inline(error) => Self::Inline(error),
            ResolveError::IgnoreFiles(message) => Self::IgnoreFiles(message),
            ResolveError::NoConfig { subject } => Self::NoConfig { subject },
        }
    }
}

impl From<ResolveError> for ProjectError {
    fn from(error: ResolveError) -> Self {
        Self::Config(error.into())
    }
}

/// Filesystem or environment I/O failures.
#[derive(Debug)]
pub enum IoError {
    File {
        path: PathBuf,
        source: io::Error,
    },
    Source {
        source: io::Error,
    },
    Message {
        path: Option<PathBuf>,
        message: String,
    },
}

impl IoError {
    #[must_use]
    pub fn from_io(path: &Path, source: io::Error) -> Self {
        Self::File {
            path: path.to_path_buf(),
            source,
        }
    }

    #[must_use]
    pub fn from_source(source: io::Error) -> Self {
        Self::Source { source }
    }

    #[must_use]
    pub fn message(path: Option<PathBuf>, message: impl Into<String>) -> Self {
        Self::Message {
            path,
            message: message.into(),
        }
    }
}

impl fmt::Display for IoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Source { source } => source.fmt(f),
            Self::Message {
                path: Some(path),
                message,
            } => write!(f, "{}: {message}", path.display()),
            Self::Message {
                path: None,
                message,
            } => f.write_str(message),
        }
    }
}

impl Error for IoError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::File { source, .. } | Self::Source { source } => Some(source),
            Self::Message { .. } => None,
        }
    }
}

/// A bad `cacheStrategy` value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CacheError {
    UnsupportedStrategy(String),
}

impl fmt::Display for CacheError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedStrategy(other) => write!(
                f,
                "\"{other}\" cache strategy is unsupported. Specify either \"metadata\" or \"content\""
            ),
        }
    }
}

impl Error for CacheError {}

/// Failures of the lint run that are not usage, config or I/O failures.
#[derive(Debug)]
pub enum LintError {
    NoFilesMatched,
    InvalidCacheStrategy(CacheError),
    IgnoreMatcher(String),
    UnknownFormatter,
    Serialization(String),
}

impl fmt::Display for LintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFilesMatched => {
                f.write_str("No files matching the given paths or globs were found")
            }
            Self::InvalidCacheStrategy(error) => error.fmt(f),
            Self::IgnoreMatcher(message) | Self::Serialization(message) => f.write_str(message),
            Self::UnknownFormatter => f.write_str(Formatter::invalid_option_message()),
        }
    }
}

/// A failure that ends a run; frontends choose their presentation from [`Self::kind`].
#[derive(Debug)]
pub enum ProjectError {
    Usage(UsageError),
    Config(ConfigFailure),
    Io(IoError),
    Lint(LintError),
}

impl ProjectError {
    /// The domain family of this error.
    #[must_use]
    pub const fn kind(&self) -> ErrorKind {
        match self {
            Self::Usage(_) => ErrorKind::Usage,
            Self::Config(_) => ErrorKind::Config,
            Self::Io(_) => ErrorKind::Io,
            Self::Lint(_) => ErrorKind::Lint,
        }
    }

    #[must_use]
    pub fn io(path: &Path, error: io::Error) -> Self {
        Self::Io(IoError::from_io(path, error))
    }

    #[must_use]
    pub fn io_source(error: io::Error) -> Self {
        Self::Io(IoError::from_source(error))
    }

    #[must_use]
    pub fn no_config(subject: &Path) -> Self {
        Self::Config(ConfigFailure::NoConfig {
            subject: subject.to_path_buf(),
        })
    }
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(error) => error.fmt(f),
            Self::Config(error) => error.fmt(f),
            Self::Io(error) => error.fmt(f),
            Self::Lint(error) => error.fmt(f),
        }
    }
}

impl Error for ProjectError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Config(ConfigFailure::Load { error, .. }) => Some(error),
            Self::Config(ConfigFailure::Inline(error)) => Some(error),
            Self::Io(error) => Some(error),
            Self::Config(ConfigFailure::IgnoreFiles(_) | ConfigFailure::NoConfig { .. })
            | Self::Usage(_)
            | Self::Lint(_) => None,
        }
    }
}

impl From<CacheError> for ProjectError {
    fn from(error: CacheError) -> Self {
        Self::Lint(LintError::InvalidCacheStrategy(error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigError;

    #[test]
    fn kinds_cover_the_domain_taxonomy() {
        assert_eq!(
            ProjectError::Usage(UsageError::ConfigNotObject).kind(),
            ErrorKind::Usage
        );
        assert_eq!(
            ProjectError::Config(ConfigFailure::NoConfig {
                subject: PathBuf::from("a.css"),
            })
            .kind(),
            ErrorKind::Config
        );
        assert_eq!(
            ProjectError::io(Path::new("a.css"), io::Error::other("boom")).kind(),
            ErrorKind::Io
        );
        assert_eq!(
            ProjectError::Lint(LintError::NoFilesMatched).kind(),
            ErrorKind::Lint
        );
    }

    #[test]
    fn messages_and_sources_survive_the_typed_variants() {
        let config = ProjectError::Config(ConfigFailure::Load {
            path: PathBuf::from("a.json"),
            error: ConfigError::InlineNotAnObject,
        });
        assert_eq!(
            config.to_string(),
            "a.json: The inline configuration must be a JSON object"
        );
        assert!(config.source().is_some());

        let io_error = ProjectError::io(Path::new("a.css"), io::Error::other("boom"));
        assert_eq!(io_error.to_string(), "a.css: boom");
        assert!(io_error.source().is_some());

        let usage = ProjectError::Usage(UsageError::UnsupportedCustomSyntax("postcss-scss".into()));
        assert_eq!(usage.to_string(), "Unsupported customSyntax: postcss-scss");
        assert!(usage.source().is_none());

        let lint = ProjectError::Lint(LintError::InvalidCacheStrategy(
            CacheError::UnsupportedStrategy("foo".into()),
        ));
        assert_eq!(
            lint.to_string(),
            "\"foo\" cache strategy is unsupported. Specify either \"metadata\" or \"content\""
        );
        assert!(lint.source().is_none());
    }
}
