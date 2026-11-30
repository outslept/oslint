//! Requires or disallows quotes for attribute values (`selector-attribute-quotes`).
//!
//! # Checked Constructs
//!
//! 1. **Attribute selector values**: Inspects every attribute selector (`[...]`)
//!    with an operator and non-empty value inside standard CSS style rules
//!    (`isStandardSyntaxRule`).
//! 2. **`"always"` mode**: Requires attribute values to be enclosed in quotes,
//!    auto-fixing unquoted values by unescaping single quotes and wrapping in
//!    double quotes (`"..."`).
//! 3. **`"never"` mode**: Disallows quotes around attribute values whose raw
//!    inner slice is a valid CSS identifier (`isValidIdentifier`), preserving
//!    quotes when removing them would produce invalid CSS (issue `#4300`).
//! 4. **Non-standard syntax exclusions**: Skips selectors containing SCSS
//!    `#{...}` or Less `@{...}` interpolations, `%placeholder` selectors, and
//!    custom property sets (`--foo: {}`).

use std::borrow::Cow;

use crate::{
    context::LintContext,
    fix::Fix,
    rules::{Rule, function_url_quotes::UrlQuoteMode},
    utils::{
        SelectorItemKind, is_standard_syntax_selector, is_valid_identifier, scan_selector_items,
    },
};
use oxc_css_parser::{Span, ast::QualifiedRule};

/// Formats the diagnostic message when quotes are expected around an attribute value.
#[must_use]
pub fn expected_message(value: &str) -> String {
    format!("Expected quotes around \"{value}\"")
}

/// Formats the diagnostic message when quotes are disallowed around an attribute value.
#[must_use]
pub fn rejected_message(value: &str) -> String {
    format!("Expected no quotes around \"{value}\"")
}

/// Advances `idx` past a backslash escape sequence in `s`.
#[inline]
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

/// Advances `*pos` past ASCII whitespace and `/* ... */` comments.
fn skip_ws_and_comments(bytes: &[u8], pos: &mut usize) {
    while *pos < bytes.len() {
        if bytes[*pos].is_ascii_whitespace() {
            *pos += 1;
        } else if *pos + 1 < bytes.len() && bytes[*pos] == b'/' && bytes[*pos + 1] == b'*' {
            *pos += 2;
            while *pos + 1 < bytes.len() && !(bytes[*pos] == b'*' && bytes[*pos + 1] == b'/') {
                *pos += 1;
            }
            *pos = if *pos + 1 < bytes.len() {
                *pos + 2
            } else {
                bytes.len()
            };
        } else {
            break;
        }
    }
}

/// Extracts the byte range `(val_start, val_end)` and whether it is framed by quotes
/// inside the attribute inner content `raw_inner`.
fn parse_attribute_value(raw_inner: &str) -> Option<(usize, usize, bool)> {
    let bytes = raw_inner.as_bytes();
    let mut i = 0usize;

    // 1. Find the unescaped, uncommented `=` of the operator
    let mut eq_pos = None;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i = skip_escape(raw_inner, i);
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = if i + 1 < bytes.len() {
                    i + 2
                } else {
                    bytes.len()
                };
            }
            b'=' => {
                eq_pos = Some(i);
                break;
            }
            _ => {
                i += 1;
            }
        }
    }

    let mut pos = eq_pos? + 1;
    skip_ws_and_comments(bytes, &mut pos);
    if pos >= bytes.len() {
        return None;
    }

    let val_start = pos;
    let first = bytes[val_start];

    // 2. Quoted value (`"..."` or `'...'`)
    if first == b'"' || first == b'\'' {
        pos += 1;
        while pos < bytes.len() {
            if bytes[pos] == b'\\' {
                pos = skip_escape(raw_inner, pos);
            } else if bytes[pos] == first {
                pos += 1;
                return Some((val_start, pos, true));
            } else {
                pos += 1;
            }
        }
        return None;
    }

    // 3. Unquoted value token (stops at unescaped whitespace or `/*` comment)
    while pos < bytes.len() {
        if bytes[pos] == b'\\' {
            pos = skip_escape(raw_inner, pos);
        } else if bytes[pos].is_ascii_whitespace()
            || (pos + 1 < bytes.len() && bytes[pos] == b'/' && bytes[pos + 1] == b'*')
        {
            break;
        } else {
            pos += 1;
        }
    }

    if pos > val_start {
        Some((val_start, pos, false))
    } else {
        None
    }
}

/// Unescapes simple `\x` character escapes in `raw`, keeping hex escapes untouched.
fn unescape(raw: &str) -> Cow<'_, str> {
    if !raw.contains('\\') || has_hex_escape(raw) {
        return raw.into();
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        out.push(if c == '\\' {
            chars.next().unwrap_or(c)
        } else {
            c
        });
    }
    out.into()
}

/// Returns `true` if `raw` contains a backslash followed by an ASCII hex digit.
fn has_hex_escape(raw: &str) -> bool {
    raw.as_bytes()
        .windows(2)
        .any(|w| w[0] == b'\\' && w[1].is_ascii_hexdigit())
}

crate::define_stx_lint! {
    /// Enforces whether attribute selector values use quotes.
    ///
    /// Set to `"always"` to require single or double quotes, or `"never"` to unquote
    /// values that are valid CSS identifiers. Presence selectors are not checked.
    /// Auto-fix adds double quotes or removes existing quotes as appropriate.
    ///
    /// Example: `"always"` changes `[href=\'test\'] {}` to `[href="'test'"] {}`.
    "selector-attribute-quotes", style, fix = fix;

    #[derive(Debug, Clone, Copy)]
    pub struct SelectorAttributeQuotes {
        /// Whether quotes are required (`Always`) or disallowed (`Never`).
        pub mode: UrlQuoteMode,
    }
}

impl Default for SelectorAttributeQuotes {
    fn default() -> Self {
        Self {
            mode: UrlQuoteMode::Always,
        }
    }
}

impl SelectorAttributeQuotes {
    /// Checks all attribute selectors inside `selector_span`.
    fn check_selector_span(&self, selector_span: Span, ctx: &mut LintContext<'_>) {
        let selector = ctx.slice(selector_span);
        if selector.trim_end().ends_with(':') || !is_standard_syntax_selector(selector) {
            return;
        }

        let items = scan_selector_items(ctx.source, selector_span);
        for item in items {
            let SelectorItemKind::Attribute { inner_span } = item.kind else {
                continue;
            };
            let raw_inner = ctx.slice(inner_span);
            let Some((rel_start, rel_end, is_quoted)) = parse_attribute_value(raw_inner) else {
                continue;
            };

            let val_part = &raw_inner[rel_start..rel_end];
            let val_span = Span {
                start: inner_span.start + rel_start as u32,
                end: inner_span.start + rel_end as u32,
            };

            match self.mode {
                UrlQuoteMode::Always => {
                    if !is_quoted {
                        let value = unescape(val_part);
                        let quoted = match &value {
                            Cow::Owned(v) => v.replace('\\', "\\\\").replace('"', "\\\""),
                            Cow::Borrowed(v) => (*v).to_string(),
                        };
                        ctx.report_with_fix(
                            self.name(),
                            val_span,
                            expected_message(&value),
                            Some(Fix::single(val_span, format!("\"{quoted}\""))),
                        );
                    }
                }
                UrlQuoteMode::Never => {
                    if is_quoted && val_part.len() >= 2 {
                        let unquoted = &val_part[1..val_part.len() - 1];
                        if !unquoted.is_empty() && is_valid_identifier(unquoted) {
                            let unescaped = unescape(unquoted);
                            ctx.report_with_fix(
                                self.name(),
                                val_span,
                                rejected_message(&unescaped),
                                Some(Fix::single(val_span, unquoted.to_string())),
                            );
                        }
                    }
                }
            }
        }
    }
}

impl Rule for SelectorAttributeQuotes {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        self.check_selector_span(rule.selector.span, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_always() {
        let pass = [
            "[title] { }",
            "a[target=\"_blank\"] { }",
            "a[ target=\"_blank\" ] { }",
            "[class|=\"top\"] { }",
            "[class |= \"top\"] { }",
            "[title~='text'] { }",
            "[data-attribute='component'] { }",
            "[frame=\"hsides\" i] { }",
            "[frame='hsides' i] { }",
            "[data-style='value'][data-loading] { }",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "a[href=\"te's't\"] { }",
            "a[href='te\"s\"t'] { }",
            "/* stylelint-disable-next-line selector-attribute-quotes */\na[title=flower], /* stylelint-disable-next-line selector-attribute-quotes */\na[class^=top],\n/* stylelint-disable-next-line selector-attribute-quotes */\na[title~=text]\n{ }",
        ];

        let fail = [
            reject(
                "a[title=flower] { }",
                "a[title=\"flower\"] { }",
                expected_message("flower"),
                (1, 9, 1, 15),
            )
            .with_edit_info(0, (8, 14, "\"flower\"")),
            reject(
                "a[ title=flower ] { }",
                "a[ title=\"flower\" ] { }",
                expected_message("flower"),
                (1, 10, 1, 16),
            )
            .with_edit_info(0, (9, 15, "\"flower\"")),
            reject(
                "[class^=top] { }",
                "[class^=\"top\"] { }",
                expected_message("top"),
                (1, 9, 1, 12),
            )
            .with_edit_info(0, (8, 11, "\"top\"")),
            reject(
                "[class ^= top] { }",
                "[class ^= \"top\"] { }",
                expected_message("top"),
                (1, 11, 1, 14),
            )
            .with_edit_info(0, (10, 13, "\"top\"")),
            reject(
                "[frame=hsides i] { }",
                "[frame=\"hsides\" i] { }",
                expected_message("hsides"),
                (1, 8, 1, 14),
            )
            .with_edit_info(0, (7, 13, "\"hsides\"")),
            reject(
                "[data-style=value][data-loading] { }",
                "[data-style=\"value\"][data-loading] { }",
                expected_message("value"),
                (1, 13, 1, 18),
            )
            .with_edit_info(0, (12, 17, "\"value\"")),
            reject(
                r#"[href=te\'s\"t] { }"#,
                r#"[href="te's\"t"] { }"#,
                expected_message("te's\"t"),
                (1, 7, 1, 15),
            )
            .with_edit_info(0, (6, 14, r#""te's\"t""#)),
            reject(
                r#"[href=\"test\"] { }"#,
                r#"[href="\"test\""] { }"#,
                expected_message("\"test\""),
                (1, 7, 1, 15),
            )
            .with_edit_info(0, (6, 13, r#""\"test\""#)),
            reject(
                r"[href=\'test\'] { }",
                r#"[href="'test'"] { }"#,
                expected_message("'test'"),
                (1, 7, 1, 15),
            )
            .with_edit_info(0, (6, 14, r#""'test'""#)),
            reject_warnings(
                "/* a comment */\na[title=flower], /* a comment */\na[class^=top],\n/* a comment */\na[title~=text]\n{ }",
                "/* a comment */\na[title=\"flower\"], /* a comment */\na[class^=\"top\"],\n/* a comment */\na[title~=\"text\"]\n{ }",
                vec![
                    (expected_message("flower"), (2, 9, 2, 15)),
                    (expected_message("top"), (3, 10, 3, 13)),
                    (expected_message("text"), (5, 10, 5, 14)),
                ],
            )
            .with_edit_info(0, (24, 30, "\"flower\"")),
        ];

        Tester::new("selector-attribute-quotes", json!("always"), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass = [
            "[title] { }",
            "[title=flower] { }",
            "[class^=top] { }",
            "[frame=hsides i] { }",
            "[data-style=value][data-loading] { }",
            r#"a[href=te\'s\"t] { }"#,
            r#"[href=\"test\"] { }"#,
            r"[href=\'test\'] { }",
            r#"[href="te'st"] { }"#,
            r#"[href='te"st'] { }"#,
        ];

        let fail = [
            reject(
                "a[target=\"_blank\"] { }",
                "a[target=_blank] { }",
                rejected_message("_blank"),
                (1, 10, 1, 18),
            )
            .with_edit_info(0, (9, 17, "_blank")),
            reject(
                "a[ target=\"_blank\" ] { }",
                "a[ target=_blank ] { }",
                rejected_message("_blank"),
                (1, 11, 1, 19),
            )
            .with_edit_info(0, (10, 18, "_blank")),
            reject(
                "[class|=\"top\"] { }",
                "[class|=top] { }",
                rejected_message("top"),
                (1, 9, 1, 14),
            )
            .with_edit_info(0, (8, 13, "top")),
            reject(
                "[class |= \"top\"] { }",
                "[class |= top] { }",
                rejected_message("top"),
                (1, 11, 1, 16),
            )
            .with_edit_info(0, (10, 15, "top")),
            reject(
                "[title~='text'] { }",
                "[title~=text] { }",
                rejected_message("text"),
                (1, 9, 1, 15),
            )
            .with_edit_info(0, (8, 14, "text")),
            reject(
                "[data-attribute='component'] { }",
                "[data-attribute=component] { }",
                rejected_message("component"),
                (1, 17, 1, 28),
            )
            .with_edit_info(0, (16, 27, "component")),
            reject(
                "[frame=\"hsides\" i] { }",
                "[frame=hsides i] { }",
                rejected_message("hsides"),
                (1, 8, 1, 16),
            )
            .with_edit_info(0, (7, 15, "hsides")),
            reject(
                "[frame='hsides' i] { }",
                "[frame=hsides i] { }",
                rejected_message("hsides"),
                (1, 8, 1, 16),
            )
            .with_edit_info(0, (7, 15, "hsides")),
            reject(
                "[data-style='value'][data-loading] { }",
                "[data-style=value][data-loading] { }",
                rejected_message("value"),
                (1, 13, 1, 20),
            )
            .with_edit_info(0, (12, 19, "value")),
            reject(
                r"[href='te\'s\'t'] { }",
                r"[href=te\'s\'t] { }",
                rejected_message("te's't"),
                (1, 7, 1, 17),
            )
            .with_edit_info(0, (6, 16, r"te\'s\'t")),
            reject(
                r#"[href="te\"s\"t"] { }"#,
                r#"[href=te\"s\"t] { }"#,
                rejected_message("te\"s\"t"),
                (1, 7, 1, 17),
            )
            .with_edit_info(0, (6, 16, r#"te\"s\"t"#)),
            reject(
                "a[target=\"_blank\"], /* comment */ a { }",
                "a[target=_blank], /* comment */ a { }",
                rejected_message("_blank"),
                (1, 10, 1, 18),
            )
            .with_edit_info(0, (9, 17, "_blank")),
        ];

        Tester::new("selector-attribute-quotes", json!("never"), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_scss_and_less() {
        Tester::new(
            "selector-attribute-quotes",
            json!("always"),
            [
                "[class=\"#{$variable}\"] { }",
                "[data-attribute^='#{$variable}'] { }",
                "[class=#{$variable}] { } { }",
            ],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            "selector-attribute-quotes",
            json!("never"),
            [
                "[class=#{$variable}] { }",
                "[data-attribute^=#{$variable}] { }",
                "[class=\"#{$variable}\"] { }",
            ],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            "selector-attribute-quotes",
            json!("always"),
            [
                "[class=\"@{variable}\"] { }",
                "[data-attribute^='@{variable}'] { }",
                "[class=@{variable}] { }",
            ],
            [],
        )
        .with_custom_syntax("postcss-less")
        .test();

        Tester::new(
            "selector-attribute-quotes",
            json!("never"),
            [
                "[class=@{variable}] { }",
                "[data-attribute^=@{variable}] { }",
                "[class=\"@{variable}\"] { }",
            ],
            [],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn adjacent_flags_comments_and_escaped_equals() {
        let pass = [
            "a[data\\=foo] { }",
            "a[/* = */title] { }",
            "[frame=\"hsides\"s] { }",
        ];
        let fail = [
            reject(
                "a[data\\=foo=bar] { }",
                "a[data\\=foo=\"bar\"] { }",
                expected_message("bar"),
                (1, 13, 1, 16),
            )
            .with_edit_info(0, (12, 15, "\"bar\"")),
            reject(
                "a[title=/* comment */flower/* comment */] { }",
                "a[title=/* comment */\"flower\"/* comment */] { }",
                expected_message("flower"),
                (1, 22, 1, 28),
            )
            .with_edit_info(0, (21, 27, "\"flower\"")),
        ];
        Tester::new("selector-attribute-quotes", json!("always"), pass, fail)
            .with_fix(true)
            .test();
    }
}
