//! Limits the number of values for a list of properties within declarations
//! (`declaration-property-max-values`).
//!
//! This rule is a 1:1 behavioral port of Stylelint's official
//! [`declaration-property-max-values`](https://stylelint.io/user-guide/rules/declaration-property-max-values/)
//! rule.
//!
//! # Checked Constructs
//!
//! 1. **Standard declaration values**: Inspects each declaration whose property
//!    matches a configured string or `/regex/` key (using first-match precedence)
//!    and whose value passes [`is_standard_syntax_value`].
//! 2. **Top-level value node counting**: Counts top-level `word`, `function`,
//!    and `string` nodes in the declaration value (matching `postcss-value-parser`).
//!    Whitespace, comments (`/* ... */`), and dividers (`,`, `:`, `/`) are not
//!    counted.
//!
//! # Configuration
//!
//! - **Primary option**: An object mapping property names or `/regex/` strings to
//!   non-negative integer maximums (e.g., `{"border": 2, "/^margin/": 1}`).

use oxc_css_parser::{Span, ast::Declaration};

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{OptionMatcher, decl_value_span, ident_name, is_standard_syntax_value},
};

crate::define_stx_lint! {
    /// Limits how many top-level values a declaration can contain for each configured property.
    ///
    /// The primary option maps property names or `/regex/` patterns to
    /// non-negative integers. The first matching entry applies. A function
    /// counts as one value; commas and slashes do not count.
    ///
    /// With `{"margin": 1}`:
    ///
    /// ```css
    /// a { margin: var(--space); } /* passes */
    /// a { margin: 0 1px; } /* reported */
    /// ```
    "declaration-property-max-values", restriction,
    short_description = "Limit the number of values for a list of properties within declarations";
    #[derive(Debug, Default, Clone)]
    pub struct DeclarationPropertyMaxValues {
        /// Ordered list of property matchers and their maximum allowed value counts.
        entries: Vec<(OptionMatcher, u64)>,
    }
}

impl DeclarationPropertyMaxValues {
    /// Creates a rule instance from the primary configuration option.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Option<Self> {
        let object = primary.as_object()?;
        let mut entries = Vec::with_capacity(object.len());
        for (key, value) in object {
            let max = value.as_u64()?;
            entries.push((OptionMatcher::parse(key), max));
        }
        Some(Self { entries })
    }
}

/// Formats the diagnostic message when a declaration exceeds the maximum number of values.
#[must_use]
pub fn expected_message(property: &str, max: u64) -> String {
    format!("Too many values for property \"{property}\", maximum {max}")
}

impl Rule for DeclarationPropertyMaxValues {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        let Some(max) = self
            .entries
            .iter()
            .find_map(|(matcher, max)| matcher.is_match(prop).then_some(*max))
        else {
            return;
        };
        let Some(value_span) = decl_value_span(ctx.source, decl) else {
            return;
        };
        let value = ctx.slice(value_span);
        if !is_standard_syntax_value(value) {
            return;
        }
        if (count_value_nodes(value) as u64) <= max {
            return;
        }

        let end = if ctx.source.as_bytes().get(decl.span.end as usize) == Some(&b';') {
            decl.span.end + 1
        } else {
            decl.span.end
        };
        ctx.report(
            self.name(),
            Span {
                start: decl.span.start,
                end,
            },
            expected_message(prop, max),
        );
    }
}

/// Advances past a backslash escape sequence starting at `backslash_idx`,
/// respecting UTF-8 character boundaries.
#[inline]
fn skip_escape(s: &str, backslash_idx: usize) -> usize {
    let next = backslash_idx + 1;
    if next >= s.len() {
        return s.len();
    }
    match s[next..].chars().next() {
        Some(ch) => next + ch.len_utf8(),
        None => s.len(),
    }
}

/// Advances past a quoted string starting at `quote_idx`.
#[inline]
fn skip_quoted(s: &str, quote_idx: usize) -> usize {
    let bytes = s.as_bytes();
    let quote = bytes[quote_idx];
    let mut i = quote_idx + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = skip_escape(s, i),
            b if b == quote => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

/// Advances past a `/* ... */` block comment starting at `start_idx`.
#[inline]
fn skip_block_comment(bytes: &[u8], start_idx: usize) -> usize {
    let mut i = start_idx + 2;
    while i + 1 < bytes.len() {
        if bytes[i] == b'*' && bytes[i + 1] == b'/' {
            return i + 2;
        }
        i += 1;
    }
    bytes.len()
}

/// Advances past a parenthesized group `(...)` starting at `open_paren_idx`.
#[inline]
fn skip_parenthesized(s: &str, open_paren_idx: usize, is_url: bool) -> usize {
    let bytes = s.as_bytes();
    let mut i = open_paren_idx + 1;

    if is_url {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && !matches!(bytes[i], b'"' | b'\'') {
            while i < bytes.len() {
                match bytes[i] {
                    b'\\' => i = skip_escape(s, i),
                    b')' => return i + 1,
                    _ => i += 1,
                }
            }
            return bytes.len();
        }
    }

    let mut depth = 1usize;
    while i < bytes.len() && depth > 0 {
        match bytes[i] {
            b'\\' => i = skip_escape(s, i),
            b'"' | b'\'' => i = skip_quoted(s, i),
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i = skip_block_comment(bytes, i);
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    i
}

/// Counts top-level value nodes (`word`, `function`, and `string`) in a CSS
/// declaration value, matching `postcss-value-parser`.
#[must_use]
fn count_value_nodes(value: &str) -> usize {
    let bytes = value.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut count = 0;

    while i < len {
        match bytes[i] {
            b' ' | b'\t' | b'\n' | b'\r' | 0x0c => {
                i += 1;
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i = skip_block_comment(bytes, i);
            }
            b',' | b':' | b'/' => {
                i += 1;
            }
            b'"' | b'\'' => {
                count += 1;
                i = skip_quoted(value, i);
            }
            b'(' => {
                count += 1;
                i = skip_parenthesized(value, i, false);
            }
            b')' => {
                count += 1;
                i += 1;
            }
            _ => {
                let word_start = i;
                count += 1;
                while i < len {
                    match bytes[i] {
                        b'\\' => i = skip_escape(value, i),
                        b' ' | b'\t' | b'\n' | b'\r' | 0x0c | b'"' | b'\'' | b',' | b':' | b'/'
                        | b'(' | b')' => break,
                        _ => i += 1,
                    }
                }
                let word = &value[word_start..i];
                if i < len && bytes[i] == b'(' {
                    let is_url = word.eq_ignore_ascii_case("url");
                    i = skip_parenthesized(value, i, is_url);
                }
            }
        }
    }

    count
}

#[cfg(test)]
mod tests {
    use super::expected_message as expected;
    use crate::tester::{Tester, reject};
    use serde_json::json;

    #[test]
    fn default_config() {
        let pass = [
            "a { margin: 0; }",
            "a { margin: 1px; }",
            "a { margin: var(--foo); }",
            "a { margin: 1px /* 3px */; }",
            "a { margin-inline: 1px; }",
            "a { margin: ; }",
            "a { border: 1px; }",
            "a { border: 1px solid; }",
            "a { -webkit-transform: scale(1); }",
            "a { transition: margin-right 2s ease-in-out; }",
            "a { margin: $variable 1em; }",
        ];
        let fail = [
            reject(
                "a { margin: 1px 2px; }",
                None,
                expected("margin", 1),
                (1, 5, 1, 21),
            ),
            reject(
                "a { margin-inline: 1px 2px; }",
                None,
                expected("margin-inline", 1),
                (1, 5, 1, 28),
            ),
            reject(
                "a { margin: var(--foo) var(--bar); }",
                None,
                expected("margin", 1),
                (1, 5, 1, 35),
            ),
            reject(
                "a { margin: 1px 2px 3px 4px; }",
                None,
                expected("margin", 1),
                (1, 5, 1, 29),
            ),
            reject(
                "a { margin: 0 0 0 0; }",
                None,
                expected("margin", 1),
                (1, 5, 1, 21),
            ),
            reject(
                "a { border: 1px solid blue; }",
                None,
                expected("border", 2),
                (1, 5, 1, 28),
            ),
            reject(
                "a { -webkit-transform: scale(1) rotate(30deg); }",
                None,
                expected("-webkit-transform", 1),
                (1, 5, 1, 47),
            ),
        ];

        Tester::new(
            "declaration-property-max-values",
            json!([{
                "border": 2,
                "/^margin/": 1,
                "/(-webkit-)?transform$/": 1,
            }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn nested_parentheses_strings_dividers_and_edge_cases() {
        let pass = [
            "a { margin: calc((1px + 2px) + 3px); }",
            "a { margin: calc((1px + (2px * 3)) / 2); }",
            "a { margin: 1px !important; }",
            "a { border: 1px solid #ff00aa; }",
            "a { font-family: \"Open Sans\", sans-serif; }",
            "a { grid-row: 1 / 2; }",
            "a { background: url(http://example.com/a/b.png); }",
            "a { content: attr(data-label \") extra\"); }",
            "a { content: \"hello\\ world\"; }",
        ];
        let fail = [
            reject(
                "a { margin: calc((1px + 2px) + 3px) 4px; }",
                None,
                expected("margin", 1),
                (1, 5, 1, 41),
            ),
            reject(
                "a { margin: 1px 2px !important; }",
                None,
                expected("margin", 1),
                (1, 5, 1, 32),
            ),
            reject(
                "a { margin: 1px 2px }",
                None,
                expected("margin", 1),
                (1, 5, 1, 20),
            ),
            reject(
                "a { font-family: \"Open Sans\", Arial, sans-serif; }",
                None,
                expected("font-family", 2),
                (1, 5, 1, 49),
            ),
            reject(
                "a { grid-row: 1 / 2 / 3; }",
                None,
                expected("grid-row", 2),
                (1, 5, 1, 25),
            ),
        ];

        Tester::new(
            "declaration-property-max-values",
            json!([{
                "margin": 1,
                "border": 3,
                "font-family": 2,
                "grid-row": 2,
                "background": 1,
                "content": 1,
            }]),
            pass,
            fail,
        )
        .test();
    }
}
