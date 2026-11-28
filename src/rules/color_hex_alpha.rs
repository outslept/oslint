//! Requires or disallows an alpha channel for hex colors (`color-hex-alpha`).
//!

//!
//! # Checked Constructs
//!
//! 1. **Hex color tokens in declaration values**: Inspects valid 3-, 4-, 6-, and
//!    8-digit hex color words (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, matched
//!    case-insensitively) inside CSS declarations and preprocessor variable
//!    declarations (such as SCSS `$var: #fff`).
//! 2. **Ignored constructs**:
//!    - `url(...)` function arguments (`isUrlFunction(node)`), such as
//!      `url(#fff)` or `url(icon.svg#fff)`.
//!    - Invalid hex lengths (`#12`, `#12345`, `#1234567`) and non-hex tokens.
//!    - SCSS interpolations such as `#{f}` or `#{$var}`.
//!    - Hex-like tokens inside comments or quoted strings.

use oxc_css_parser::{Span, ast::Stylesheet};
use serde_json::Value;

use crate::{context::LintContext, rules::Rule};

/// Primary option mode for [`ColorHexAlpha`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Require an alpha channel in all hex colors (`#rgba` or `#rrggbbaa`).
    Always,
    /// Disallow an alpha channel in all hex colors (`#rgb` or `#rrggbb`).
    #[default]
    Never,
}

crate::define_stx_lint! {
    /// Require or disallow alpha channel for hex colors.
    ///
    /// Enforces either `"always"` (4- or 8-digit hex colors with an explicit alpha channel) or
    /// `"never"` (3- or 6-digit hex colors without an alpha channel) across declaration values,
    /// ignoring `url(...)` functions and preprocessor interpolations.
    "color-hex-alpha", style,
    short_description = "Require or disallow alpha channel for hex colors.";

    #[derive(Debug, Default, Clone)]
    pub struct ColorHexAlpha {
        /// Configured hex alpha mode (`"always"` or `"never"`).
        mode: Mode,
    }
}

impl ColorHexAlpha {
    /// Constructs [`ColorHexAlpha`] from the rule's primary option.
    ///
    /// Returns `None` if the primary option is neither `"always"` nor `"never"`.
    #[must_use]
    pub fn from_primary(primary: &Value) -> Option<Self> {
        let mode = match primary.as_str()? {
            "always" => Mode::Always,
            "never" => Mode::Never,
            _ => return None,
        };
        Some(Self { mode })
    }

    /// Formats the diagnostic message when `"always"` is configured and a hex color lacks alpha.
    #[inline]
    #[must_use]
    fn expected_message(hex: &str) -> String {
        format!("Expected alpha channel in \"{hex}\"")
    }

    /// Formats the diagnostic message when `"never"` is configured and a hex color has alpha.
    #[inline]
    #[must_use]
    fn rejected_message(hex: &str) -> String {
        format!("Expected no alpha channel in \"{hex}\"")
    }
}

impl Rule for ColorHexAlpha {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        if !ctx.source.contains('#') {
            return;
        }

        let bytes = ctx.source.as_bytes();
        let len = bytes.len();
        let mut pos = 0usize;
        let mut paren_depth = 0usize;
        let mut colon_pos: Option<usize> = None;
        let mut at_stmt_start = true;
        let mut is_at_rule_stmt = false;

        while pos < len {
            let b = bytes[pos];

            // Whitespace preserves `at_stmt_start`.
            if b.is_ascii_whitespace() {
                pos += 1;
                continue;
            }

            // Skip escape sequences.
            if b == b'\\' {
                at_stmt_start = false;
                pos = (pos + 2).min(len);
                continue;
            }

            // Skip block comments `/* ... */`.
            if b == b'/' && pos + 1 < len && bytes[pos + 1] == b'*' {
                pos = skip_block_comment(bytes, pos, len);
                continue;
            }

            // Skip single-line comments `// ...` when not part of a URL scheme (`://`).
            if b == b'/'
                && pos + 1 < len
                && bytes[pos + 1] == b'/'
                && (pos == 0 || bytes[pos - 1] != b':')
            {
                pos = skip_line_comment(bytes, pos, len);
                continue;
            }

            // Skip quoted string literals.
            if b == b'"' || b == b'\'' {
                at_stmt_start = false;
                pos = skip_string(bytes, pos, len);
                continue;
            }

            if at_stmt_start && paren_depth == 0 {
                is_at_rule_stmt = b == b'@';
                at_stmt_start = false;
            }

            if b == b'(' {
                paren_depth += 1;
                pos += 1;
                continue;
            }

            if b == b')' {
                paren_depth = paren_depth.saturating_sub(1);
                pos += 1;
                continue;
            }

            if paren_depth == 0 {
                if b == b':' && colon_pos.is_none() && !is_at_rule_stmt {
                    colon_pos = Some(pos);
                    pos += 1;
                    continue;
                }

                // Opening brace `{` means any preceding `:` was a pseudo-class in a selector,
                // unless it is a `#{...}` SCSS interpolation.
                if b == b'{' {
                    if pos > 0
                        && bytes[pos - 1] == b'#'
                        && let Some(close_brace) = find_matching_brace(bytes, pos, len)
                    {
                        pos = close_brace + 1;
                        continue;
                    }
                    colon_pos = None;
                    at_stmt_start = true;
                    is_at_rule_stmt = false;
                    pos += 1;
                    continue;
                }

                // End of declaration (`;` or `}`).
                if b == b';' || b == b'}' {
                    if let Some(colon) = colon_pos {
                        self.check_value_range(ctx, colon + 1, pos);
                    }
                    colon_pos = None;
                    at_stmt_start = true;
                    is_at_rule_stmt = false;
                    pos += 1;
                    continue;
                }
            }

            pos += 1;
        }

        // Check trailing declaration without a semicolon at EOF (e.g. `$var: #fff`).
        if let Some(colon) = colon_pos {
            self.check_value_range(ctx, colon + 1, len);
        }
    }
}

impl ColorHexAlpha {
    /// Scans a declaration value range `val_start..val_end` for hex color word tokens.
    fn check_value_range<'a>(&self, ctx: &mut LintContext<'a>, val_start: usize, val_end: usize) {
        let bytes = ctx.source.as_bytes();
        let mut i = val_start;

        while i < val_end {
            let b = bytes[i];

            // Skip whitespace and single-character `postcss-value-parser` delimiters.
            if b.is_ascii_whitespace() || matches!(b, b',' | b':' | b'(' | b')' | b';') {
                i += 1;
                continue;
            }

            // Skip block comments `/* ... */`.
            if b == b'/' && i + 1 < val_end && bytes[i + 1] == b'*' {
                i = skip_block_comment(bytes, i, val_end);
                continue;
            }

            // Skip single-line comments `// ...` when not part of a URL scheme (`://`).
            if b == b'/'
                && i + 1 < val_end
                && bytes[i + 1] == b'/'
                && (i == val_start || bytes[i - 1] != b':')
            {
                i = skip_line_comment(bytes, i, val_end);
                continue;
            }

            // Standalone slash divider `/`.
            if b == b'/' {
                i += 1;
                continue;
            }

            // Skip quoted string literals.
            if b == b'"' || b == b'\'' {
                i = skip_string(bytes, i, val_end);
                continue;
            }

            // Scan a `postcss-value-parser` word token (keeping `#{...}` interpolations intact).
            let word_start = i;
            while i < val_end {
                let cur = bytes[i];
                if cur == b'\\' {
                    i = (i + 2).min(val_end);
                    continue;
                }
                if cur == b'#'
                    && i + 1 < val_end
                    && bytes[i + 1] == b'{'
                    && let Some(close_brace) = find_matching_brace(bytes, i + 1, val_end)
                {
                    i = close_brace + 1;
                    continue;
                }
                if !is_word_char(cur) {
                    break;
                }
                i += 1;
            }
            let word_end = i;

            if word_start == word_end {
                i += 1;
                continue;
            }

            let word = &ctx.source[word_start..word_end];

            // If followed by `(`, this word is a function name.
            if word_end < val_end && bytes[word_end] == b'(' {
                // Skip `url(...)` functions (`isUrlFunction(node)`).
                if word.eq_ignore_ascii_case("url") {
                    if let Some(close_paren) = find_matching_paren(bytes, word_end, val_end) {
                        i = close_paren + 1;
                    } else {
                        i = val_end;
                    }
                } else {
                    i = word_end + 1;
                }
                continue;
            }

            if is_hex_color(word) {
                let has_alpha = has_alpha_channel(word);
                match self.mode {
                    Mode::Always if !has_alpha => {
                        ctx.report(
                            self.name(),
                            Span {
                                start: word_start as u32,
                                end: word_end as u32,
                            },
                            Self::expected_message(word),
                        );
                    }
                    Mode::Never if has_alpha => {
                        ctx.report(
                            self.name(),
                            Span {
                                start: word_start as u32,
                                end: word_end as u32,
                            },
                            Self::rejected_message(word),
                        );
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Returns `true` if `word` is a valid CSS hex color (`#` followed by 3, 4, 6, or 8 hex digits).
#[inline]
#[must_use]
fn is_hex_color(word: &str) -> bool {
    let bytes = word.as_bytes();
    matches!(bytes.len(), 4 | 5 | 7 | 9)
        && bytes[0] == b'#'
        && bytes[1..].iter().copied().all(|b| b.is_ascii_hexdigit())
}

/// Returns `true` if `hex` has an alpha channel (4-digit `#rgba` or 8-digit `#rrggbbaa`).
#[inline]
#[must_use]
fn has_alpha_channel(hex: &str) -> bool {
    hex.len() == 5 || hex.len() == 9
}

/// Finds the matching `)` for an opening `(` at `open_paren_pos`.
#[must_use]
fn find_matching_paren(bytes: &[u8], open_paren_pos: usize, len: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut pos = open_paren_pos;
    while pos < len {
        let b = bytes[pos];
        if b == b'\\' {
            pos = (pos + 2).min(len);
            continue;
        }
        if b == b'/' && pos + 1 < len && bytes[pos + 1] == b'*' {
            pos = skip_block_comment(bytes, pos, len);
            continue;
        }
        if b == b'/'
            && pos + 1 < len
            && bytes[pos + 1] == b'/'
            && (pos == open_paren_pos || bytes[pos - 1] != b':')
        {
            pos = skip_line_comment(bytes, pos, len);
            continue;
        }
        if b == b'"' || b == b'\'' {
            pos = skip_string(bytes, pos, len);
            continue;
        }
        if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(pos);
            }
        }
        pos += 1;
    }
    None
}

/// Finds the matching `}` for an opening `{` at `open_brace_pos`.
#[must_use]
fn find_matching_brace(bytes: &[u8], open_brace_pos: usize, len: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut pos = open_brace_pos;
    while pos < len {
        let b = bytes[pos];
        if b == b'\\' {
            pos = (pos + 2).min(len);
            continue;
        }
        if b == b'/' && pos + 1 < len && bytes[pos + 1] == b'*' {
            pos = skip_block_comment(bytes, pos, len);
            continue;
        }
        if b == b'"' || b == b'\'' {
            pos = skip_string(bytes, pos, len);
            continue;
        }
        if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(pos);
            }
        }
        pos += 1;
    }
    None
}

/// Skips a `/* ... */` block comment starting at `pos`.
#[inline]
#[must_use]
fn skip_block_comment(bytes: &[u8], mut pos: usize, len: usize) -> usize {
    pos += 2;
    while pos + 1 < len && !(bytes[pos] == b'*' && bytes[pos + 1] == b'/') {
        pos += 1;
    }
    (pos + 2).min(len)
}

/// Skips a `// ...` line comment starting at `pos`.
#[inline]
#[must_use]
fn skip_line_comment(bytes: &[u8], mut pos: usize, len: usize) -> usize {
    pos += 2;
    while pos < len && bytes[pos] != b'\n' {
        pos += 1;
    }
    pos
}

/// Skips a quoted string literal starting at `pos`.
#[inline]
#[must_use]
fn skip_string(bytes: &[u8], mut pos: usize, len: usize) -> usize {
    let quote = bytes[pos];
    pos += 1;
    while pos < len {
        let cur = bytes[pos];
        if cur == b'\\' {
            pos = (pos + 2).min(len);
            continue;
        }
        if cur == quote {
            return pos + 1;
        }
        pos += 1;
    }
    len
}

/// Returns `true` if `b` can be part of a `postcss-value-parser` word token.
#[inline]
#[must_use]
fn is_word_char(b: u8) -> bool {
    !b.is_ascii_whitespace()
        && !matches!(
            b,
            b',' | b'/' | b'(' | b')' | b'{' | b'}' | b';' | b':' | b'"' | b'\''
        )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::ColorHexAlpha;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = ColorHexAlpha::NAME;

    fn expected(hex: &str) -> String {
        ColorHexAlpha::expected_message(hex)
    }

    fn rejected(hex: &str) -> String {
        ColorHexAlpha::rejected_message(hex)
    }

    #[test]
    fn always() {
        let pass = &[
            "a { color: #ffff; }",
            "a { color: #ffffffff; }",
            "a { background: linear-gradient(to left, #fffa, #000000aa 100%); }",
            "a { background: url(#fff); }",
        ];

        let fail = &[
            reject("a { color: #fff; }", None, expected("#fff"), (1, 12, 1, 16)),
            reject(
                "a { color: #ffffff; }",
                None,
                expected("#ffffff"),
                (1, 12, 1, 19),
            ),
            reject_warnings(
                "a { background: linear-gradient(to left, #fff, #000000 100%); }",
                None,
                vec![
                    (expected("#fff"), (1, 42, 1, 46)),
                    (expected("#000000"), (1, 48, 1, 55)),
                ],
            ),
        ];

        Tester::new(NAME, json!(["always"]), pass, fail).test();
    }

    #[test]
    fn never() {
        let pass = &["a { color: #fff; }", "a { color: #ffffff; }"];

        let fail = &[reject(
            "a { color: #ffff; }",
            None,
            rejected("#ffff"),
            (1, 12, 1, 17),
        )];

        Tester::new(NAME, json!(["never"]), pass, fail).test();
    }

    #[test]
    fn always_scss() {
        let pass = &["a { color: #{f}; }", "$var: #ffff;"];
        let fail = &[reject("$var: #fff", None, expected("#fff"), (1, 7, 1, 11))];

        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn edge_cases_utf8_and_word_boundaries() {
        let pass = &[
            "/* 日本語 #fff */ a { color: #ffff; }",
            "a { content: \"#fff\"; }",
            "a { background: URL(#fff); }",
            "a { color: #12; }",
            "a { color: #12345; }",
            "a { color: #1234567; }",
            "a { color: #ggg; }",
            "a#fff { color: #ffff; }",
            "a:hover, b#fff { color: #ffff; }",
            "a { mask: icon#fff; }",
        ];

        let fail = &[
            reject(
                "/* Кириллица */ a { color: #FFF; }",
                None,
                expected("#FFF"),
                (1, 28, 1, 32),
            ),
            reject(
                "a { color: var(--цвет, #abcdef); }",
                None,
                expected("#abcdef"),
                (1, 24, 1, 31),
            ),
        ];

        Tester::new(NAME, json!(["always"]), pass, fail).test();

        let never_pass = &[
            "a { background: url(#ffff); }",
            "a { content: \"#ffffffff\"; }",
        ];
        let never_fail = &[
            reject(
                "a { color: #FFFFFFFF; }",
                None,
                rejected("#FFFFFFFF"),
                (1, 12, 1, 21),
            ),
            reject_warnings(
                "a { background: linear-gradient(#fffa, #000000aa); }",
                None,
                vec![
                    (rejected("#fffa"), (1, 33, 1, 38)),
                    (rejected("#000000aa"), (1, 40, 1, 49)),
                ],
            ),
        ];

        Tester::new(NAME, json!(["never"]), never_pass, never_fail).test();
    }
}
