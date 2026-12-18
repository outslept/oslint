//! Rule option plumbing shared by the configuration loader and the rule engine.
//!
//! * [`normalize`] splits a raw rule setting into its primary and secondary options;
//!   [`PrimaryKind`] says whether the primary option may be an array.
//! * [`Matcher`] matches strings and slash-delimited regular expressions, and
//!   [`Matchers`] is its single-or-array configuration form.

mod matching;
mod validate;

pub(crate) use matching::{Matcher, Matchers};
pub(crate) use validate::{Normalized, PrimaryKind, normalize};
