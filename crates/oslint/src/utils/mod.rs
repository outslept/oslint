//! Shared helpers for stylesheet lint rules.
//!
//! - [`ast`]: parsed nodes and the source text behind them.
//! - [`scan`]: raw source scanning.
//! - [`syntax`]: lexical checks.
//! - [`text`]: string manipulation.
//! - [`options`]: reading rule configuration from JSON.
//! - [`mod@reference`]: CSS names and lookup tables.
//! - [`mod@disables`]: `stylelint-disable` comments and the ranges they cover.
//! - [`mod@rule_options`]: validating and matching rule options.
//!
//! The public items of `ast`, `options`, `reference`, `scan`, `syntax` and `text`
//! are also re-exported here. The other modules are reached through their own paths.

#![allow(
    dead_code,
    unused_imports,
    reason = "helpers land before the rules that use them"
)]
#![deny(missing_docs)]

use std::ops::Deref;

use serde::{Deserialize, Deserializer};

pub mod ast;
pub mod disables;
pub mod options;
pub mod reference;
pub mod rule_options;
pub mod scan;
pub mod syntax;
pub mod text;

pub use ast::*;
pub use options::*;
pub use reference::*;
pub use scan::*;
pub use syntax::*;
pub use text::*;

/// Matches JavaScript's `\s` (not Rust's `char::is_whitespace`).
///
/// Differs from `char::is_whitespace` in two characters: U+FEFF is included,
/// U+0085 is not.
#[must_use]
pub fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\u{9}'..='\u{d}'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

/// Stylelint's `T | T[]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OneOrMany<T>(pub Vec<T>);

impl<T> Default for OneOrMany<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> OneOrMany<T> {
    /// Creates an empty list.
    #[must_use]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// Consumes the value and returns its items.
    #[must_use]
    pub fn into_vec(self) -> Vec<T> {
        self.0
    }

    /// Returns the items as a slice.
    #[must_use]
    pub fn as_slice(&self) -> &[T] {
        &self.0
    }
}

impl<T> Deref for OneOrMany<T> {
    type Target = [T];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T> From<T> for OneOrMany<T> {
    fn from(value: T) -> Self {
        Self(vec![value])
    }
}

impl<T> From<Vec<T>> for OneOrMany<T> {
    fn from(values: Vec<T>) -> Self {
        Self(values)
    }
}

impl<'de, T> Deserialize<'de> for OneOrMany<T>
where
    T: Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr<T> {
            One(T),
            Many(Vec<T>),
        }

        match Repr::<T>::deserialize(deserializer)? {
            Repr::One(item) => Ok(Self(vec![item])),
            Repr::Many(items) => Ok(Self(items)),
        }
    }
}

#[cfg(test)]
mod js_whitespace_tests {
    use super::is_js_whitespace;

    fn spec(c: char) -> bool {
        let space_separator = c.is_whitespace()
            && !matches!(
                c,
                '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}'
            );
        matches!(c, '\t' | '\u{b}' | '\u{c}' | '\u{feff}')
            || space_separator
            || matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
    }

    #[test]
    fn matches_the_ecmascript_definition_for_every_char() {
        for c in (0..=0x0010_FFFFu32).filter_map(char::from_u32) {
            assert_eq!(is_js_whitespace(c), spec(c), "U+{:04X}", c as u32);
        }
    }
}

#[cfg(test)]
mod one_or_many_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn one_or_many_deserializes_scalar_and_array() {
        let single: OneOrMany<String> = serde_json::from_value(json!("px")).unwrap();
        assert_eq!(single.as_slice(), &["px"]);

        let many: OneOrMany<String> = serde_json::from_value(json!(["px", "em", "rem"])).unwrap();
        assert_eq!(many.as_slice(), &["px", "em", "rem"]);
    }

    #[test]
    fn an_empty_array_gives_an_empty_list() {
        let none: OneOrMany<String> = serde_json::from_value(json!([])).unwrap();
        assert!(none.is_empty());
        assert_eq!(none, OneOrMany::new());
    }

    #[test]
    fn a_value_of_the_wrong_type_is_an_error() {
        assert!(serde_json::from_value::<OneOrMany<String>>(json!(1)).is_err());
        assert!(serde_json::from_value::<OneOrMany<String>>(json!([1])).is_err());
        assert!(serde_json::from_value::<OneOrMany<String>>(json!(null)).is_err());
    }

    #[test]
    fn conversions_wrap_an_item_or_keep_a_vec() {
        let one: OneOrMany<i32> = 1.into();
        assert_eq!(one.as_slice(), &[1]);

        let many: OneOrMany<i32> = vec![1, 2].into();
        assert_eq!(many.into_vec(), [1, 2]);
    }
}
