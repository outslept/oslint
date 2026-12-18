//! Stylelint-compatible result model and report formatters.
//!
//! The frontends build [`Report`] from engine results (or from arbitrary JSON for
//! the Node formatter API) and call [`Report::render`] or [`render`].

pub mod format;
mod formatters;
mod presentation;
pub mod result;

pub use format::*;
pub use result::*;
