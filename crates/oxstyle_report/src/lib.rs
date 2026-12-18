//! Stylelint-compatible result model and report formatters.
//!
//! The frontends build [`Report`] from engine results (or from arbitrary JSON for
//! the Node formatter API) and call [`Report::render`] or [`render`].

mod format;
mod formatters;
mod presentation;
mod result;

pub use format::{
    ASSUMED_COLUMNS, ColorChoice, Context, Terminal, color_enabled, json_report, render,
    string_report, verbose_report,
};
pub use oxstyle::{Formatter, UnknownFormatter};
pub use result::{
    Deprecation, Fixable, FixedRule, InvalidOptionWarning, LintResult, ParseError, Report,
    RuleMetadata, Severity, Warning, WarningFix, render_with_metadata,
};
