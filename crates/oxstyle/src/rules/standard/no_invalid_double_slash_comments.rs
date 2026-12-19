//! Disallows invalid double-slash comments (`no-invalid-double-slash-comments`).
//!
//! # Checked Constructs
//!
//! 1. **Double-Slash Declarations and Selectors**: Reports `//...` comments in
//!    standard CSS where `//` is interpreted by CSS parsers as part of a
//!    selector or property name rather than a comment.
//! 2. **Ignored Constructs**: Skips strings, `/* ... */` block comments,
//!    `url(...)` functions, and valid single-line `//` comments in preprocessor
//!    syntaxes such as SCSS and Less.

use crate::context::LintContext;
use oxc_css_parser::{Span, ast::Stylesheet, token::CommentKind};

crate::define_oxstyle_rule! {
    /// Report double-slash comments where CSS does not support them.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/no-invalid-double-slash-comments>
    ///
    /// ### What it does
    ///
    /// Enable with `true`; there are no rule-specific options. The source scan
    /// looks for `//` at the start of input or after whitespace, `{`, `}`, `;`,
    /// `,`, or `*/`. It skips strings, `url(...)` functions, block comments,
    /// and parser-recognized line comments such as those in SCSS or Less.
    ///
    /// ```css
    /// // Use a block comment instead.
    /// a { color: red; }
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid declarations that browsers ignore. CSS doesn't support `//`
    /// comments, so a comment
    /// [becomes part of the next declaration or selector](https://stackoverflow.com/a/20192639/130652)
    /// and invalidates it.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    ///   //color: pink;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    ///   /* color: pink; */
    /// }
    /// ```
    "no-invalid-double-slash-comments", correctness,
    recommended = true,
    short_description = "Disallow invalid double-slash comments.";
    /// Rule implementation for `no-invalid-double-slash-comments`.
        #[derive(Debug, Clone)]
    pub struct NoInvalidDoubleSlashComments;
}

/// Returns the diagnostic message for an invalid double-slash CSS comment.
#[inline]
#[must_use]
pub const fn rejected_message() -> &'static str {
    "Invalid double-slash CSS comment"
}

/// Advances past a backslash escape sequence in `s` starting at `backslash_idx`.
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

/// Returns `true` if `b` can be part of a CSS identifier before `url(`.
#[inline]
#[must_use]
const fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b >= 0x80
}

/// Scans `source` for invalid `//` comments outside strings, `/* ... */` block comments,
/// `url(...)` functions, and parser-recognized `line_comments`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "stylesheet source length is bounded by u32 span offsets"
)]
fn double_slash_spans(source: &str, line_comments: &[Span]) -> Vec<Span> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::new();
    let mut i = 0;

    while i < len {
        if bytes.get(i..i + 2) == Some(b"/*") {
            i += 2;
            while i + 1 < len && bytes.get(i..i + 2) != Some(b"*/") {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }

        if bytes[i] == b'\'' || bytes[i] == b'"' {
            let quote = bytes[i];
            i += 1;
            while i < len {
                if bytes[i] == b'\\' {
                    i = skip_escape(source, i);
                } else if bytes[i] == quote {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }

        if i + 4 <= len
            && source
                .get(i..i + 4)
                .is_some_and(|s| s.eq_ignore_ascii_case("url("))
            && (i == 0 || !is_ident_byte(bytes[i - 1]))
        {
            i += 4;
            let mut depth = 1u32;
            while i < len && depth > 0 {
                match bytes[i] {
                    b'\\' => {
                        i = skip_escape(source, i);
                    }
                    b'\'' | b'"' => {
                        let quote = bytes[i];
                        i += 1;
                        while i < len {
                            if bytes[i] == b'\\' {
                                i = skip_escape(source, i);
                            } else if bytes[i] == quote {
                                i += 1;
                                break;
                            } else {
                                i += 1;
                            }
                        }
                    }
                    b'(' => {
                        depth += 1;
                        i += 1;
                    }
                    b')' => {
                        depth -= 1;
                        i += 1;
                    }
                    _ => {
                        i += 1;
                    }
                }
            }
            continue;
        }

        if bytes.get(i..i + 2) == Some(b"//") {
            if line_comments.iter().any(|span| span.start as usize == i) {
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }

            let preceded_by_boundary = i == 0
                || bytes[i - 1].is_ascii_whitespace()
                || matches!(bytes[i - 1], b'{' | b'}' | b';' | b',')
                || (i >= 2 && &bytes[i - 2..i] == b"*/");

            if preceded_by_boundary {
                let start = i;
                while i < len && bytes[i] != b'\n' && bytes[i] != b'\r' {
                    i += 1;
                }
                spans.push(Span {
                    start: start as u32,
                    end: i as u32,
                });
                continue;
            }
        }

        i += 1;
    }

    spans
}

/// Checks whether the line immediately preceding `offset` contains an
/// `/* oxstyle-disable-next-line ... */` or compatible
/// `/* stylelint-disable-next-line ... */` comment that suppresses this rule
/// (used as a fallback when `oxc_css_parser` stops lexing comments after the first `//`).
fn is_suppressed_on_previous_line(source: &str, offset: usize) -> bool {
    let before = &source[..offset];
    let line_start = before.rfind('\n').map_or(0, |idx| idx + 1);
    if line_start == 0 {
        return false;
    }
    let prev_line_end = line_start - 1;
    let prev_line_start = source[..prev_line_end].rfind('\n').map_or(0, |idx| idx + 1);
    let prev_line = source[prev_line_start..prev_line_end].trim();
    let Some(inner) = prev_line
        .strip_prefix("/*")
        .and_then(|s| s.strip_suffix("*/"))
        .map(str::trim)
    else {
        return false;
    };
    let Some(rest) = ["oxstyle-disable-next-line", "stylelint-disable-next-line"]
        .into_iter()
        .find_map(|prefix| inner.strip_prefix(prefix))
    else {
        return false;
    };
    let rules = rest.split("--").next().unwrap_or("").trim();
    rules.is_empty()
        || rules
            .split([',', ' ', '\t'])
            .any(|r| r.trim() == NoInvalidDoubleSlashComments::NAME)
}

impl crate::rules::CssRule for NoInvalidDoubleSlashComments {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        Some(NoInvalidDoubleSlashComments)
    }
    fn run_once<'a>(&self, ctx: &mut crate::lint::context::LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
    }
}

crate::impl_rule_runner!(NoInvalidDoubleSlashComments, run_once);

impl NoInvalidDoubleSlashComments {
    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        let line_comments: Vec<_> = ctx
            .comments
            .iter()
            .filter(|comment| comment.kind == CommentKind::Line)
            .map(|comment| comment.span)
            .collect();
        for span in double_slash_spans(ctx.source, &line_comments) {
            if is_suppressed_on_previous_line(ctx.source, span.start as usize) {
                continue;
            }
            ctx.report(Self::NAME, span, rejected_message());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{double_slash_spans, rejected_message};
    use crate::tester::{Tester, reject, reject_warnings};
    use oxc_css_parser::Span;
    use serde_json::json;

    const REJECTED: &str = rejected_message();

    #[test]
    fn stylelint_official_suite() {
        let accept = [
            "a { /* color: pink; */ }",
            "/* a { color: pink; } */",
            "a { background: url(//foo.com/bar.png) }",
            "/* stylelint-disable-next-line no-invalid-double-slash-comments */\n.a, // Comment 1\n/* stylelint-disable-next-line no-invalid-double-slash-comments */\n.b, // Comment 2\n.c {\n\tcolor: red;\n}",
            "/* oxstyle-disable-next-line no-invalid-double-slash-comments */\n.a, // Comment 1\n/* oxstyle-disable-next-line no-invalid-double-slash-comments */\n.b, // Comment 2\n.c {\n\tcolor: red;\n}",
        ];

        let fail = [
            reject("// Invalid comment {}\na {}", None, REJECTED, (1, 1, 1, 22)),
            reject("a {\n//color: pink;\n}", None, REJECTED, (2, 1, 2, 15)),
            reject("//a { color: pink; }", None, REJECTED, (1, 1, 1, 21)),
            reject("a, //div { color: pink; }", None, REJECTED, (1, 4, 1, 26)),
            reject("a, //div {\ncolor: pink; }", None, REJECTED, (1, 4, 1, 11)),
            reject("//@media { }", None, REJECTED, (1, 1, 1, 13)),
            reject_warnings(
                ".a, // Comment 1\n/* foo */\n.b, // Comment 2\n.c {\n\tcolor: red;\n}",
                None,
                vec![
                    (REJECTED.to_string(), (1, 5, 1, 17)),
                    (REJECTED.to_string(), (3, 5, 3, 17)),
                ],
            ),
        ];

        Tester::new(
            "no-invalid-double-slash-comments",
            json!(true),
            accept,
            &fail,
        )
        .test();
    }

    #[test]
    fn stylelint_official_scss_and_less_suites() {
        for syntax in ["postcss-scss", "postcss-less"] {
            Tester::new(
                "no-invalid-double-slash-comments",
                json!(true),
                ["// a { color: pink }", "a { \n// color: pink;\n }"],
                [],
            )
            .with_custom_syntax(syntax)
            .test();
        }
    }

    #[test]
    fn comment_placement_and_false_positives() {
        assert_eq!(
            double_slash_spans("// invalid selector", &[]),
            [Span { start: 0, end: 19 }]
        );
        assert_eq!(
            double_slash_spans("@media // invalid prelude", &[]),
            [Span { start: 7, end: 25 }]
        );
        assert!(double_slash_spans("a { background: url(//cdn.example/x); }", &[]).is_empty());
        assert!(double_slash_spans("a { background: url( //cdn.example/x ); }", &[]).is_empty());
        assert!(double_slash_spans("// valid scss", &[Span { start: 0, end: 13 }]).is_empty());

        let fail = [
            reject("a,//div { color: pink; }", None, REJECTED, (1, 3, 1, 25)),
            reject(
                "/* foo *///div { color: pink; }",
                None,
                REJECTED,
                (1, 10, 1, 32),
            ),
        ];
        Tester::new(
            "no-invalid-double-slash-comments",
            json!(true),
            ["a { content: \"// not a comment\"; }"],
            &fail,
        )
        .test();
    }
}
