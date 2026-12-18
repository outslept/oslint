//! Rule-facing lint API: the per-file context, options, diagnostics, disable
//! directives, standard-syntax queries and the flat semantic node list.
//!
//! Rule execution and fixing live in `project::pass` / `project::fix`; this module
//! contains the state and helpers that rules use while they run.

pub(crate) mod context;
pub mod diagnostic;
pub(crate) mod disable;
mod options;
pub(crate) mod semantic;
pub(crate) mod standard;

pub use options::{DisableReportSetting, DisableScope, LanguageOptions, LintOptions, LintPatch};
