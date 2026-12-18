//! Disallows irregular whitespace (`no-irregular-whitespace`).
//!
//! # Checked Constructs
//!
//! 1. **At-rules, style rules, and declarations**: Checks all 24 irregular
//!    Unicode whitespace characters (`U+000B`, `U+000C`, `U+0085`, `U+00A0`,
//!    `U+1680`, `U+180E`, `U+2000`–`U+200B`, `U+2028`, `U+2029`, `U+202F`,
//!    `U+205F`, `U+3000`, `U+FEFF`). Contiguous runs of irregular whitespace
//!    are reported as a single span.
//! 2. **Comments and quoted strings**: Irregular whitespace inside block
//!    comments (`/* ... */`), single-line comments (`// ...`), attribute
//!    selectors, and quoted strings (`"..."`, `'...'`) is ignored.
//! 3. **Grid template strings (`IGNORED_STRING_PROPS`)**: Quoted strings in
//!    `grid`, `grid-template`, and `grid-template-areas` declaration values
//!    are checked for irregular whitespace.

use crate::context::LintContext;
use oxc_css_parser::{Span, ast::Stylesheet};

/// Diagnostic message emitted when irregular whitespace is found.
pub const REJECTED_MESSAGE: &str = "Irregular whitespace";

crate::define_oxstyle_rule! {
    /// Report irregular whitespace such as non-breaking and zero-width spaces.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/no-irregular-whitespace>
    ///
    /// ### What it does
    ///
    /// Enable with `true`; there are no rule-specific options. Block comments
    /// and quoted strings are skipped, except that strings in `grid`,
    /// `grid-template`, and `grid-template-areas` values are checked.
    ///
    /// The space between `main` and `sidebar` below is a non-breaking space (U+00A0):
    ///
    /// ```css
    /// .layout { grid-template-areas: "main sidebar"; }
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid names that browsers misread. A space-like character, e.g. a
    /// no-break space, [isn't whitespace](https://drafts.csswg.org/css-syntax/#whitespace) and
    /// joins the name beside it.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// .firstClass .secondClass {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// .firstClass .secondClass { /* Writing comments with irregular whitespaces */ }
    /// ```
    "no-irregular-whitespace", correctness, recommended = true;
        #[derive(Debug, Clone)]
    pub struct NoIrregularWhitespace;
}

/// Returns `true` if `ch` is one of the 24 irregular whitespace characters
/// checked by Stylelint's `IRREGULAR_WHITESPACES`.
#[inline]
#[must_use]
fn is_irregular_whitespace(ch: char) -> bool {
    matches!(
        ch,
        '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{00A0}' | '\u{1680}' | '\u{180E}' | '\u{2000}'
            ..='\u{200B}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// Returns `true` if `prop` is a CSS Grid property whose string values must be
/// checked for irregular whitespace (`grid`, `grid-template`, `grid-template-areas`).
#[inline]
#[must_use]
fn is_grid_string_checked_prop(prop: &str) -> bool {
    prop.eq_ignore_ascii_case("grid")
        || prop.eq_ignore_ascii_case("grid-template")
        || prop.eq_ignore_ascii_case("grid-template-areas")
}

/// Advances past a backslash escape sequence in a UTF-8 safe manner.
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

/// Checks whether a `:` at `after_colon_idx` belongs to a CSS declaration
/// (terminated by `;`, `}`, or EOF at the top level) rather than a selector
/// pseudo-class (followed by `{`).
#[must_use]
fn is_followed_by_decl_end(src: &str, after_colon_idx: usize) -> bool {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = after_colon_idx;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;

    while i < len {
        match bytes[i] {
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' {
                        i = skip_escape(src, i);
                        continue;
                    }
                    if bytes[i] == quote {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
            }
            b'(' => {
                paren_depth += 1;
                i += 1;
            }
            b')' => {
                paren_depth = paren_depth.saturating_sub(1);
                i += 1;
            }
            b'[' => {
                bracket_depth += 1;
                i += 1;
            }
            b']' => {
                bracket_depth = bracket_depth.saturating_sub(1);
                i += 1;
            }
            b';' | b'}' if paren_depth == 0 && bracket_depth == 0 => return true,
            b'{' if paren_depth == 0 && bracket_depth == 0 => return false,
            _ => i += 1,
        }
    }

    paren_depth == 0 && bracket_depth == 0
}

impl crate::rules::CssRule for NoIrregularWhitespace {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        Some(NoIrregularWhitespace)
    }
    fn run_once<'a>(&self, ctx: &mut crate::lint::context::LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
    }
}

crate::impl_rule_runner!(NoIrregularWhitespace, run_once);

impl NoIrregularWhitespace {
    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        let src = ctx.source;
        if !src.chars().any(is_irregular_whitespace) {
            return;
        }

        let bytes = src.as_bytes();
        let len = bytes.len();
        let mut i = 0usize;
        let mut last_ident = String::new();
        let mut can_start_prop = true;
        let mut in_decl_value = false;
        let mut check_strings_in_value = false;

        while i < len {
            // Skip block comments `/* ... */`
            if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
                continue;
            }

            // Handle quoted strings `'...'` and `"..."`
            if bytes[i] == b'"' || bytes[i] == b'\'' {
                let quote = bytes[i];
                i += 1;
                if check_strings_in_value {
                    while i < len {
                        if bytes[i] == b'\\'
                            && i + 1 < len
                            && (bytes[i + 1] == quote || bytes[i + 1] == b'\\')
                        {
                            i += 2;
                            continue;
                        }
                        if bytes[i] == quote {
                            i += 1;
                            break;
                        }
                        let Some(ch) = src[i..].chars().next() else {
                            break;
                        };
                        if is_irregular_whitespace(ch) {
                            let start = u32::try_from(i).unwrap_or(0);
                            i += ch.len_utf8();
                            while i < len && bytes[i] != quote {
                                let Some(next_ch) = src[i..].chars().next() else {
                                    break;
                                };
                                if is_irregular_whitespace(next_ch) {
                                    i += next_ch.len_utf8();
                                } else {
                                    break;
                                }
                            }
                            let end = u32::try_from(i).unwrap_or(start);
                            ctx.report(Self::NAME, Span { start, end }, REJECTED_MESSAGE);
                            continue;
                        }
                        i += ch.len_utf8();
                    }
                } else {
                    while i < len {
                        if bytes[i] == b'\\' {
                            i = skip_escape(src, i);
                            continue;
                        }
                        if bytes[i] == quote {
                            i += 1;
                            break;
                        }
                        i += 1;
                    }
                }
                continue;
            }

            let Some(ch) = src[i..].chars().next() else {
                break;
            };
            if is_irregular_whitespace(ch) {
                let start = u32::try_from(i).unwrap_or(0);
                i += ch.len_utf8();
                while i < len {
                    let Some(next_ch) = src[i..].chars().next() else {
                        break;
                    };
                    if is_irregular_whitespace(next_ch) {
                        i += next_ch.len_utf8();
                    } else {
                        break;
                    }
                }
                let end = u32::try_from(i).unwrap_or(start);
                ctx.report(Self::NAME, Span { start, end }, REJECTED_MESSAGE);
                continue;
            }

            match ch {
                '{' | '}' | ';' => {
                    last_ident.clear();
                    can_start_prop = true;
                    in_decl_value = false;
                    check_strings_in_value = false;
                }
                ':' if !in_decl_value => {
                    if can_start_prop
                        && is_grid_string_checked_prop(last_ident.trim())
                        && is_followed_by_decl_end(src, i + 1)
                    {
                        in_decl_value = true;
                        check_strings_in_value = true;
                    } else {
                        can_start_prop = false;
                        last_ident.clear();
                    }
                }
                _ if !in_decl_value => {
                    if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                        if can_start_prop {
                            last_ident.push(ch);
                        }
                    } else if ch.is_ascii_whitespace() {
                        // Whitespace after the property identifier is allowed before `:`,
                        // and leading whitespace is allowed before the property identifier.
                    } else {
                        can_start_prop = false;
                        last_ident.clear();
                    }
                }
                _ => {}
            }

            i += ch.len_utf8();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::REJECTED_MESSAGE;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn default_config() {
        let pass = [
            " ",
            "\n",
            "/* Irregular\u{00A0}whitespace\nin\u{00A0}multi line comments\nare\u{00A0}allowed */",
            "/* stylelint-disable-next-line no-irregular-whitespace */\n\u{00A0}b, /* stylelint-disable-next-line no-irregular-whitespace */\na\u{00A0}b\n/* stylelint-disable-next-line no-irregular-whitespace */\n\u{00A0}\n{}",
            "/* stylelint-disable-next-line no-irregular-whitespace */\n\u{00A0}@media\n/* stylelint-disable-next-line no-irregular-whitespace */\n\u{00A0} /* stylelint-disable-next-line no-irregular-whitespace */\nonly\u{00A0}screen\n{}",
            ".foo {\n\t/* stylelint-disable-next-line no-irregular-whitespace */\n\tpadding\u{00A0}: /* stylelint-disable-next-line no-irregular-whitespace */\n\t\u{00A0} /* stylelint-disable-next-line no-irregular-whitespace */\n\t1px\u{00A0}2px\n\t/* stylelint-disable-next-line no-irregular-whitespace */\n\tcalc(5px\u{00A0}+ 6px);\n}",
            "a { content: '\u{00A0}'; }",
            "a { content: \"foo \t \n  bar\"; }",
            "@charset \"\u{00A0}\"",
            "a[id=\"\u{00A0}\"] {}",
            "a { animation-name: \"foo\u{00A0}\" }",
            "a { animation-name: 'ba\u{00A0}r' }",
            "a { font-family: 'Times\u{0085}New\u{00A0}\u{00A0}Roman', serif; }",
            "@font-feature-values \"foo\u{00A0}bar\"",
            "a[title=\"irregular\u{000B}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{000C}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{00A0}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{0085}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{1680}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{180E}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{FEFF}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{2000}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{2001}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{2002}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{2003}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{2004}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{2005}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{2006}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{2007}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{2008}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{2009}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{200A}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{200B}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{2028}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{2029}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{202F}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{205F}whitespace\"] { color: pink; }",
            "a[title=\"irregular\u{3000}whitespace\"] { color: pink; }",
            ":lang(\"en\u{00A0}us \")",
            ":not([data-id=\"a\u{00A0}b\"])",
            "a[data-x='foo \u{00A0}  bar'] {}",
            ":is(.class[attr=\"\u{00A0}a\"])",
            ":is(input[type=\"checkbox\u{00A0}\"])",
            "a[class='\u{00A0}foo'] {}",
            "a[id='f\u{00A0}oo'] {}",
            "[data-y=\"foo\tbar\"] {}",
            "input[placeholder=\"foo\u{2009}bar\"] {}",
            ":nth-child(\" 2n+ 1\u{00A0}\")",
            "a/*foo\u{00A0}bar*/[attr=\"test\"] {}",
            "a { /* comment\u{00A0}*/ color: red; }",
            "a { grid-template-areas: /* \"comment\u{00A0}\" */ none /* \"\u{00A0}comment \" */; }",
            "a { grid-template-areas: /* comment\u{00A0} */ none /* \u{00A0}comment */; }",
            "a { cursor: url(\"pointer.cur\u{00A0}\"), pointer; }",
            "@counter-style custom-list { symbols: \"-\u{00A0}\" \"◦\" \"‣\"; }",
        ];
        let fail = [
            reject(
                "@\u{00A0}charset \"utf-8\"",
                None,
                REJECTED_MESSAGE,
                (1, 2, 1, 3),
            ),
            reject(
                "@charset\u{00A0} \"utf-8\"",
                None,
                REJECTED_MESSAGE,
                (1, 9, 1, 10),
            ),
            reject(
                ".firstClass\u{00A0}.secondClass { color: pink; }",
                None,
                REJECTED_MESSAGE,
                (1, 12, 1, 13),
            ),
            reject(
                ".firstClass .secondClass \u{00A0}{ color: pink; }",
                None,
                REJECTED_MESSAGE,
                (1, 26, 1, 27),
            ),
            reject(
                "margin: 1rem\u{00A0}2rem;",
                None,
                REJECTED_MESSAGE,
                (1, 13, 1, 14),
            ),
            reject(
                "margin: 1rem 2rem\u{00A0};",
                None,
                REJECTED_MESSAGE,
                (1, 18, 1, 19),
            ),
            reject(
                "$variable\u{00A0}: 5rem;",
                None,
                REJECTED_MESSAGE,
                (1, 10, 1, 11),
            ),
            reject(
                "@media screen {\u{000C}}",
                None,
                REJECTED_MESSAGE,
                (1, 16, 1, 17),
            ),
            reject(".a {\u{000C}}", None, REJECTED_MESSAGE, (1, 5, 1, 6)),
            reject(
                ".a {\u{000C}\u{000C}}",
                None,
                REJECTED_MESSAGE,
                (1, 5, 1, 7),
            ),
            reject_warnings(
                "/* a comment */\n\u{00A0}b, /* a comment */\na\u{00A0}b\n/* a comment */\n\u{00A0}\n{}",
                None,
                vec![
                    (REJECTED_MESSAGE.to_string(), (2, 1, 2, 2)),
                    (REJECTED_MESSAGE.to_string(), (3, 2, 3, 3)),
                    (REJECTED_MESSAGE.to_string(), (5, 1, 5, 2)),
                ],
            ),
            reject_warnings(
                "/* a comment */\n\u{00A0}@media\n/* a comment */\n\u{00A0} /* a comment */\nonly\u{00A0}screen\n{}",
                None,
                vec![
                    (REJECTED_MESSAGE.to_string(), (2, 1, 2, 2)),
                    (REJECTED_MESSAGE.to_string(), (4, 1, 4, 2)),
                    (REJECTED_MESSAGE.to_string(), (5, 5, 5, 6)),
                ],
            ),
            reject_warnings(
                ".foo {\n\t/* a comment */\n\tpadding\u{00A0}: /* a comment */\n\t\u{00A0} /* a comment */\n\t1px\u{00A0}2px\n\t/* a comment */\n\tcalc(5px\u{00A0}+ 6px);\n}",
                None,
                vec![
                    (REJECTED_MESSAGE.to_string(), (3, 9, 3, 10)),
                    (REJECTED_MESSAGE.to_string(), (4, 2, 4, 3)),
                    (REJECTED_MESSAGE.to_string(), (5, 5, 5, 6)),
                    (REJECTED_MESSAGE.to_string(), (7, 10, 7, 11)),
                ],
            ),
            reject_warnings(
                "a {\n\tgrid-template:\n\t\t\"a a\u{00A0}a\" 40px\n\t\t\"b c c\" 40px\n\t\t\"b\u{00A0}c c\" 40px / 1fr 1fr 1fr;\n}",
                None,
                vec![
                    (REJECTED_MESSAGE.to_string(), (3, 7, 3, 8)),
                    (REJECTED_MESSAGE.to_string(), (5, 5, 5, 6)),
                ],
            ),
            reject(
                "a { grid-template-areas: \"a\u{00A0}a\" \"b b\"; }",
                None,
                REJECTED_MESSAGE,
                (1, 28, 1, 29),
            ),
            reject(
                "a { grid: \"foo\u{00A0}\" 1fr /* \u{00A0}comment */ \"bar\" 1fr; }",
                None,
                REJECTED_MESSAGE,
                (1, 15, 1, 16),
            ),
        ];
        Tester::new("no-irregular-whitespace", json!([true]), pass, fail).test();
    }

    #[test]
    fn selectors_and_escaped_unicode_strings_edge_cases() {
        Tester::new(
            "no-irregular-whitespace",
            json!(true),
            [
                ".grid:not([title=\"a\u{00A0}b\"]) { color: red; }",
                "grid:not([title=\"a\u{00A0}b\"]) { color: red; }",
                "a { content: \"\\Ї\u{00A0}bar\"; }",
            ],
            [reject(
                "a:hover { grid-template-areas: \"a\u{00A0}b\"; }",
                None,
                REJECTED_MESSAGE,
                (1, 34, 1, 35),
            )],
        )
        .test();
    }
}
