//! Specifies string or URL notation for `@import` rules (`import-notation`).
//!

//! # Checked Constructs
//!
//! 1. **`@import` at-rules**: Inspects the target specifier in the prelude of `@import` at-rules
//!    (case-insensitively), leaving trailing `layer(...)`, `supports(...)`, and media query
//!    conditions untouched.
//! 2. **`"url"` mode**: Reports string targets (such as `@import "foo.css";`) and wraps them in
//!    `url(...)` while preserving the original quote characters.
//! 3. **`"string"` mode**: Reports `url(...)` targets (such as `@import url("foo.css");` or
//!    `@import url(foo.css);`) and unwraps them to a string, adding double quotes when the first
//!    argument inside `url(...)` is an unquoted word and preserving inner comments.

use oxc_css_parser::{Span, ast::AtRule};

use crate::{
    context::LintContext,
    diagnostic::Fix,
    utils::{ValueTokenKind, at_rule_prelude_span, tokenize_value},
};

/// Primary option mode for [`ImportNotation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportNotationMode {
    /// Require `url(...)` notation (e.g., `@import url("foo.css");`).
    Url,
    /// Require string notation (e.g., `@import "foo.css";`).
    String,
}

crate::define_oslint_rule! {
    /// Enforces `url()` or quoted string notation for the target of `@import`.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/import-notation>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `"url"` to wrap strings in `url()`, or
    /// `"string"` to unwrap nonempty `url()` arguments. Auto-fix preserves
    /// existing quotes, adds double quotes when unwrapping an unquoted path,
    /// and leaves trailing import conditions in place.
    ///
    /// ```css
    /// @import url(foo.css) screen; /* fixes to @import "foo.css" screen; with "string" */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention.
    /// [`@import`](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/At-rules/@import)
    /// accepts a string or a `url()` function, and both load the same file.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @import url(foo.css);
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @import 'foo.css';
    /// ```
    "import-notation", style, fix = fix,
    short_description = "Specify string or URL notation for `@import` rules";

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct ImportNotation {
        /// Configured notation mode (`"url"` or `"string"`).
        pub mode: ImportNotationMode,
    }
}

impl Default for ImportNotation {
    fn default() -> Self {
        Self {
            mode: ImportNotationMode::Url,
        }
    }
}

impl ImportNotation {
    /// Constructs the rule from the primary configuration option (`"url"` | `"string"`).
    #[must_use]
    pub fn from_config(primary: Option<&serde_json::Value>) -> Self {
        let mode = match primary.and_then(serde_json::Value::as_str) {
            Some("string") => ImportNotationMode::String,
            _ => ImportNotationMode::Url,
        };
        Self { mode }
    }
}

/// Formats the diagnostic message when an `@import` target does not match the configured notation.
#[inline]
#[must_use]
pub fn expected_message(unfixed: &str, fixed: &str) -> String {
    format!("Expected \"{unfixed}\" to be \"{fixed}\"")
}

/// Finds the byte offset of the closing `)` for a `url(` call starting at byte `0` of `slice`,
/// skipping backslash escapes, quoted strings, and `/* ... */` comments.
#[must_use]
fn find_url_close_paren(slice: &str) -> Option<usize> {
    let bytes = slice.as_bytes();
    if bytes.len() < 4 {
        return None;
    }

    let mut depth = 1usize;
    let mut i = 4;

    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i = skip_escape(slice, i);
            }
            b'\'' | b'"' => {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i = skip_escape(slice, i);
                        continue;
                    }
                    if bytes[i] == quote {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i = slice[i + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |pos| i + 2 + pos + 2);
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }

    None
}

impl crate::rules::CssRule for ImportNotation {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let mode = if primary.as_str() == Some("string") {
            ImportNotationMode::String
        } else {
            ImportNotationMode::Url
        };
        Some(ImportNotation { mode })
    }

    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::AtRule(at_rule) = node.kind() else {
            return;
        };
        self.check_at_rule(at_rule, ctx);
    }
}

crate::impl_rule_runner!(ImportNotation, run = [AtRule]);

impl ImportNotation {
    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        let name: &str = at_rule.name.name;
        if !name.eq_ignore_ascii_case("import") {
            return;
        }

        let Some(p_span) = at_rule_prelude_span(ctx.source, at_rule) else {
            return;
        };

        let tokens = tokenize_value(ctx.source, p_span);
        let Some(first) = tokens.first() else {
            return;
        };

        match self.mode {
            ImportNotationMode::Url => {
                if first.kind == ValueTokenKind::String {
                    let expected = format!("url({})", first.raw);
                    ctx.report_with_fix(
                        Self::NAME,
                        first.span,
                        expected_message(first.raw, &expected),
                        Fix::single(first.span, expected),
                    );
                }
            }
            ImportNotationMode::String => {
                if first.kind == ValueTokenKind::Function && first.raw.eq_ignore_ascii_case("url(")
                {
                    let start = first.span.start as usize;
                    let end = (p_span.end as usize).min(ctx.source.len());
                    let slice = &ctx.source[start..end];

                    if let Some(close_rel) = find_url_close_paren(slice) {
                        let url_span = Span {
                            start: first.span.start,
                            end: (start + close_rel + 1) as u32,
                        };
                        let raw_url = &slice[..=close_rel];
                        let inner = slice[4..close_rel].trim();

                        if !inner.is_empty() {
                            let expected = if inner.starts_with(['"', '\'']) {
                                inner.to_string()
                            } else {
                                format!("\"{inner}\"")
                            };
                            ctx.report_with_fix(
                                Self::NAME,
                                url_span,
                                expected_message(raw_url, &expected),
                                Fix::single(url_span, expected),
                            );
                        }
                    }
                }
            }
        }
    }
}

/// Advances past a backslash escape sequence in a UTF-8 string.
#[inline]
#[must_use]
fn skip_escape(s: &str, backslash_idx: usize) -> usize {
    if backslash_idx + 1 >= s.len() {
        return s.len();
    }
    backslash_idx
        + 1
        + s[backslash_idx + 1..]
            .chars()
            .next()
            .map_or(1, char::len_utf8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject};
    use serde_json::json;

    const RULE_NAME: &str = "import-notation";

    #[test]
    fn url_config() {
        let pass = [
            "@import url(\"foo.css\");",
            "@import uRl(\"foo.css\");",
            "@import URL(\"foo.css\");",
            "@import url( \"foo.css\" );",
            "@import url('foo.css');",
            "@import uRl('foo.css');",
            "@import URL('foo.css');",
            "@import url( 'foo.css' );",
            "@import url('foo.css') print;",
            "@import url('foo.css') print, screen;",
            "@import url(\"foo.css\") supports(display: flex) screen and (max-width: 400px);",
        ];

        let fail = [
            reject(
                "@import \"foo.css\";",
                "@import url(\"foo.css\");",
                expected_message("\"foo.css\"", "url(\"foo.css\")"),
                (1, 9, 1, 18),
            )
            .with_edit_info(0, (8, 17, "url(\"foo.css\")")),
            reject(
                "@import 'foo.css';",
                "@import url('foo.css');",
                expected_message("'foo.css'", "url('foo.css')"),
                (1, 9, 1, 18),
            )
            .with_edit_info(0, (8, 17, "url('foo.css')")),
            reject(
                "@import 'foo.css' print;",
                "@import url('foo.css') print;",
                expected_message("'foo.css'", "url('foo.css')"),
                (1, 9, 1, 18),
            )
            .with_edit_info(0, (8, 17, "url('foo.css')")),
            reject(
                "@import 'foo.css' supports(display: flex) screen and (max-width: 400px);",
                "@import url('foo.css') supports(display: flex) screen and (max-width: 400px);",
                expected_message("'foo.css'", "url('foo.css')"),
                (1, 9, 1, 18),
            )
            .with_edit_info(0, (8, 17, "url('foo.css')")),
            reject(
                "@import 'foo.css' /* comment */ print;",
                "@import url('foo.css') /* comment */ print;",
                expected_message("'foo.css'", "url('foo.css')"),
                (1, 9, 1, 18),
            )
            .with_edit_info(0, (8, 17, "url('foo.css')")),
        ];

        Tester::new(RULE_NAME, json!(["url"]), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn string_config() {
        let pass = [
            "@import \"foo.css\";",
            "@import 'foo.css';",
            "@import 'foo.css' screen;",
            "@import 'foo.css' supports(display: flex) screen and (max-width: 400px);",
        ];

        let fail = [
            reject(
                "@import url(\"foo.css\");",
                "@import \"foo.css\";",
                expected_message("url(\"foo.css\")", "\"foo.css\""),
                (1, 9, 1, 23),
            )
            .with_edit_info(0, (8, 22, "\"foo.css\"")),
            reject(
                "@import uRl(\"foo.css\");",
                "@import \"foo.css\";",
                expected_message("uRl(\"foo.css\")", "\"foo.css\""),
                (1, 9, 1, 23),
            )
            .with_edit_info(0, (8, 22, "\"foo.css\"")),
            reject(
                "@import URL(\"foo.css\");",
                "@import \"foo.css\";",
                expected_message("URL(\"foo.css\")", "\"foo.css\""),
                (1, 9, 1, 23),
            )
            .with_edit_info(0, (8, 22, "\"foo.css\"")),
            reject(
                "@import url( \"foo.css\" );",
                "@import \"foo.css\";",
                expected_message("url( \"foo.css\" )", "\"foo.css\""),
                (1, 9, 1, 25),
            )
            .with_edit_info(0, (8, 24, "\"foo.css\"")),
            reject(
                "@import url('foo.css');",
                "@import 'foo.css';",
                expected_message("url('foo.css')", "'foo.css'"),
                (1, 9, 1, 23),
            )
            .with_edit_info(0, (8, 22, "'foo.css'")),
            reject(
                "@import url( 'foo.css' );",
                "@import 'foo.css';",
                expected_message("url( 'foo.css' )", "'foo.css'"),
                (1, 9, 1, 25),
            )
            .with_edit_info(0, (8, 24, "'foo.css'")),
            reject(
                "@import url(foo.css);",
                "@import \"foo.css\";",
                expected_message("url(foo.css)", "\"foo.css\""),
                (1, 9, 1, 21),
            )
            .with_edit_info(0, (8, 20, "\"foo.css\"")),
            reject(
                "@import url(foo.css) print;",
                "@import \"foo.css\" print;",
                expected_message("url(foo.css)", "\"foo.css\""),
                (1, 9, 1, 21),
            )
            .with_edit_info(0, (8, 20, "\"foo.css\"")),
            reject(
                "@import url('foo.css') supports(display: flex) screen and (max-width: 400px);",
                "@import 'foo.css' supports(display: flex) screen and (max-width: 400px);",
                expected_message("url('foo.css')", "'foo.css'"),
                (1, 9, 1, 23),
            )
            .with_edit_info(0, (8, 22, "'foo.css'")),
            reject(
                "@import url('foo.css' /* comment */) print;",
                "@import 'foo.css' /* comment */ print;",
                expected_message("url('foo.css' /* comment */)", "'foo.css' /* comment */"),
                (1, 9, 1, 37),
            )
            .with_edit_info(0, (8, 36, "'foo.css' /* comment */")),
        ];

        Tester::new(RULE_NAME, json!(["string"]), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn edge_cases() {
        let pass_string = [
            // Non-`@import` at-rules are ignored
            "@namespace url(http://www.w3.org/1999/xhtml);",
            "@media screen { a { color: red; } }",
            // Empty `url()` is ignored
            "@import url();",
        ];

        let fail_string = [
            // Case-insensitive `@IMPORT`
            reject(
                "@IMPORT url(\"foo.css\");",
                "@IMPORT \"foo.css\";",
                expected_message("url(\"foo.css\")", "\"foo.css\""),
                (1, 9, 1, 23),
            ),
            // Quoted URL containing parentheses inside `url(...)`
            reject(
                "@import url(\"foo(1).css\");",
                "@import \"foo(1).css\";",
                expected_message("url(\"foo(1).css\")", "\"foo(1).css\""),
                (1, 9, 1, 26),
            ),
            // Comment containing `)` inside `url(...)`
            reject(
                "@import url('foo.css' /* ) */) print;",
                "@import 'foo.css' /* ) */ print;",
                expected_message("url('foo.css' /* ) */)", "'foo.css' /* ) */"),
                (1, 9, 1, 31),
            ),
            // `@import` with `layer(...)` condition
            reject(
                "@import url(\"foo.css\") layer(utilities);",
                "@import \"foo.css\" layer(utilities);",
                expected_message("url(\"foo.css\")", "\"foo.css\""),
                (1, 9, 1, 23),
            ),
            // Multi-byte UTF-8 comment before `@import`
            reject(
                "/* привет */ @import url(\"foo.css\");",
                "/* привет */ @import \"foo.css\";",
                expected_message("url(\"foo.css\")", "\"foo.css\""),
                (1, 22, 1, 36),
            ),
        ];

        Tester::new(RULE_NAME, json!("string"), pass_string, fail_string)
            .with_fix(true)
            .test();

        let fail_url = [
            // Case-insensitive `@IMPORT` in `"url"` mode
            reject(
                "@IMPORT 'foo.css' layer(base);",
                "@IMPORT url('foo.css') layer(base);",
                expected_message("'foo.css'", "url('foo.css')"),
                (1, 9, 1, 18),
            ),
            // Multi-byte UTF-8 path in `"url"` mode
            reject(
                "@import \"привет.css\";",
                "@import url(\"привет.css\");",
                expected_message("\"привет.css\"", "url(\"привет.css\")"),
                (1, 9, 1, 21),
            ),
        ];

        Tester::new(RULE_NAME, json!("url"), [], fail_url)
            .with_fix(true)
            .test();
    }
}
