//! Lexical scanners over raw stylesheet text.
//!
//! These scans work without a valid AST: they locate at-rule preludes, value
//! tokens, whitespace gaps, declarations, selector items, and media features
//! directly in the source. Spans and offsets are zero-based UTF-8 byte
//! positions in the original source; span ends are exclusive. They are lexical
//! scans, not CSS grammar validators.
//!
//! Layout:
//! - `skip`: byte-level skipping primitives shared by every scanner.
//! - `gap`: whitespace and context before a node.
//! - `at_rule`: at-rule preludes, standard at-rules, descriptor blocks.
//! - `declaration`: declarations, custom properties, hex colors.
//! - `value`: value tokens, value trees, `url()` and function scans.
//! - `selector`: selector slicing, splitting, and pseudo-class scans.
//! - `media`: media feature scans.
//! - `nesting`: CSS Nesting selector resolution.

mod at_rule;
mod declaration;
mod gap;
mod media;
mod nesting;
mod selector;
mod skip;
mod unsorted;
mod value;

pub use at_rule::*;
pub use declaration::*;
pub use gap::*;
pub use media::*;
pub use nesting::*;
pub use selector::*;
pub use skip::*;
pub use unsorted::*;
pub use value::*;
