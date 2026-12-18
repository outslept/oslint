//! Require or disallow whitespace on the inside of comment markers (`comment-whitespace-inside`).
//!
//! # Checked Constructs
//!
//! 1. **Standard CSS block comments (`/* ... */`)**:
//!    - Checks for whitespace immediately after the opening marker (`/*`, `/**`, etc.)
//!      and immediately before the closing marker (`*/`, `**/`, etc.).
//!    - Any additional asterisks adjacent to the opening or closing delimiter are
//!      treated as part of the marker.
//! 2. **Ignored comments**:
//!    - Non-standard single-line comments (`// ...`) in SCSS and Less
//!      (`isStandardSyntaxComment`).
//!    - Sourcemap and copyright/license comments matching `/^\/\*[#!]\s/`
//!      (e.g. `/*# sourceMappingURL=... */` and `/*! copyright */`).
use crate::context::LintContext;
use crate::diagnostic::Fix;
use crate::rules::CssRule;
use oxc_css_parser::Span;
use oxc_css_parser::token::{Comment, CommentKind};
use serde_json::Value;

/// Primary mode for `comment-whitespace-inside`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Require whitespace at the inner edges of block comments.
    Always,
    /// Disallow whitespace at the inner edges of block comments.
    Never,
}

crate::define_oxstyle_rule! {
    /// Require or forbid whitespace at the inner edges of block comments.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/comment-whitespace-inside>
    ///
    /// ### What it does
    ///
    /// Use `"always"` to require whitespace after the opener and before the
    /// closer, or `"never"` to forbid it. There are no secondary options.
    /// Extra delimiter asterisks are treated as part of the delimiters. Line
    /// comments and openers of the form `/*# ` or `/*! ` are skipped.
    ///
    /// With `"always"`:
    ///
    /// ```css
    /// /*note*/   /* reported */
    /// /* note */ /* accepted */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, require a space inside comment
    /// markers for readability.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// /*comment*/
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// /* comment */
    /// ```
    "comment-whitespace-inside", style, fix = fix,
    short_description = "Require or disallow whitespace on the inside of comment markers.";
    #[derive(Debug, Clone)]
    pub struct CommentWhitespaceInside {
        /// Configured whitespace mode (`"always"` or `"never"`).
        mode: Mode,
    }
}

/// Diagnostic message when whitespace is expected after `/*`.
const EXPECTED_OPENING_MSG: &str = "Expected whitespace after \"/*\"";
/// Diagnostic message when whitespace is disallowed after `/*`.
const REJECTED_OPENING_MSG: &str = "Expected no whitespace after \"/*\"";
/// Diagnostic message when whitespace is expected before `*/`.
const EXPECTED_CLOSING_MSG: &str = "Expected whitespace before \"*/\"";
/// Diagnostic message when whitespace is disallowed before `*/`.
const REJECTED_CLOSING_MSG: &str = "Expected no whitespace before \"*/\"";

impl CssRule for CommentWhitespaceInside {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let mode = match primary?.as_str()? {
            "always" => Mode::Always,
            "never" => Mode::Never,
            _ => return None,
        };
        Some(Self { mode })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let comments = ctx.comments;
        for comment in comments {
            self.check_comment(comment, ctx);
        }
    }
}

impl CommentWhitespaceInside {
    fn check_comment<'a>(&self, comment: &'a Comment<'a>, ctx: &mut LintContext<'a>) {
        if comment.kind != CommentKind::Block {
            return;
        }
        let raw = ctx.slice(comment.span);
        if !(raw.starts_with("/*") && raw.ends_with("*/") && raw.len() >= 4) {
            return;
        }
        let bytes = raw.as_bytes();
        // Return early if sourcemap or copyright comment: /^\/\*[#!]\s/
        if matches!(bytes.get(2), Some(b'#' | b'!'))
            && raw[3..].chars().next().is_some_and(char::is_whitespace)
        {
            return;
        }
        let interior = &raw[2..raw.len() - 2];
        // Opener: /^\/\*+/ (mandatory "/*" plus any leading '*' in the interior)
        let extra_opener_stars = interior.bytes().take_while(|&b| b == b'*').count();
        let opener_len = 2 + extra_opener_stars;
        // Closer: /\*+\/$/ (mandatory "*/" plus any trailing '*' in the remaining interior)
        let extra_closer_stars = interior[extra_opener_stars..]
            .bytes()
            .rev()
            .take_while(|&b| b == b'*')
            .count();
        let closer_len = 2 + extra_closer_stars;
        let closer_start = raw.len() - closer_len;
        let inner = &raw[opener_len..closer_start];
        // Left whitespace after opener
        let left_word_len = inner
            .bytes()
            .take_while(|b| b.is_ascii_whitespace())
            .count();
        // Right whitespace before closer
        let right_word_len = inner
            .bytes()
            .rev()
            .take_while(|b| b.is_ascii_whitespace())
            .count();
        let base = comment.span.start;
        // Stylelint reports an edit for the first warning only; the second one has `fix: undefined`.
        let mut has_emitted_fix = false;
        match self.mode {
            Mode::Never => {
                if left_word_len > 0 {
                    let start = base + opener_len as u32;
                    let end = start + left_word_len as u32;
                    let span = Span { start, end };
                    has_emitted_fix = true;
                    ctx.report_with_fix(
                        Self::NAME,
                        span,
                        REJECTED_OPENING_MSG.to_string(),
                        Some(Fix::single(span, "")),
                    );
                }
                if right_word_len > 0 {
                    let end = base + closer_start as u32;
                    let start = end - right_word_len as u32;
                    let span = Span { start, end };
                    let fix = (!has_emitted_fix).then(|| Fix::single(span, ""));
                    ctx.report_with_fix(Self::NAME, span, REJECTED_CLOSING_MSG.to_string(), fix);
                }
            }
            Mode::Always => {
                if left_word_len == 0 {
                    let pos = base + opener_len as u32;
                    let next_char_len = raw[opener_len..].chars().next().map_or(1, char::len_utf8);
                    let warn_span = Span {
                        start: pos,
                        end: (pos + next_char_len as u32).min(comment.span.end),
                    };
                    let fix_span = Span {
                        start: pos,
                        end: pos,
                    };
                    has_emitted_fix = true;
                    ctx.report_with_fix(
                        Self::NAME,
                        warn_span,
                        EXPECTED_OPENING_MSG.to_string(),
                        Some(Fix::single(fix_span, " ")),
                    );
                }
                if right_word_len == 0 {
                    let prev_char_len = raw[..closer_start]
                        .chars()
                        .next_back()
                        .map_or(1, char::len_utf8);
                    let warn_start = base + closer_start.saturating_sub(prev_char_len) as u32;
                    let warn_span = Span {
                        start: warn_start,
                        end: (warn_start + prev_char_len as u32).min(comment.span.end),
                    };
                    let fix_pos = base + closer_start as u32;
                    let fix_span = Span {
                        start: fix_pos,
                        end: fix_pos,
                    };
                    let fix = (!has_emitted_fix).then(|| Fix::single(fix_span, " "));
                    ctx.report_with_fix(
                        Self::NAME,
                        warn_span,
                        EXPECTED_CLOSING_MSG.to_string(),
                        fix,
                    );
                }
            }
        }
    }
}

crate::impl_rule_runner!(CommentWhitespaceInside, run_once);

#[cfg(test)]
mod tests {
    use super::{
        EXPECTED_CLOSING_MSG, EXPECTED_OPENING_MSG, REJECTED_CLOSING_MSG, REJECTED_OPENING_MSG,
    };
    use crate::tester::{Tester, reject, reject_start, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = "comment-whitespace-inside";

    #[test]
    fn always() {
        let pass = [
            "/* comment */",
            "/* comment comment */",
            "/* comment\ncomment */",
            "/* comment\n\ncomment */",
            "/** comment */",
            "/**** comment ***/",
            "/*\ncomment\n*/",
            "/*\tcomment   */",
            "/*! copyright */",
            "/*# sourcemap */",
            "/*!\ncopyright */",
            "/*#\nsourcemap */",
        ];
        let fail = [
            reject_start(
                "/*comment */",
                "/* comment */",
                EXPECTED_OPENING_MSG,
                (1, 3),
            )
            .with_edit_info(0, (1, 2, "* ")),
            reject_start(
                "/**comment **/",
                "/** comment **/",
                EXPECTED_OPENING_MSG,
                (1, 4),
            )
            .with_edit_info(0, (2, 3, "* ")),
            reject_start(
                "/* comment*/",
                "/* comment */",
                EXPECTED_CLOSING_MSG,
                (1, 10),
            )
            .with_edit_info(0, (9, 10, "t ")),
            reject_start(
                "/*comment comment */",
                "/* comment comment */",
                EXPECTED_OPENING_MSG,
                (1, 3),
            )
            .with_edit_info(0, (1, 2, "* ")),
            reject_start(
                "/* comment comment*/",
                "/* comment comment */",
                EXPECTED_CLOSING_MSG,
                (1, 18),
            )
            .with_edit_info(0, (17, 18, "t ")),
            reject_start(
                "/*comment\n\ncomment */",
                "/* comment\n\ncomment */",
                EXPECTED_OPENING_MSG,
                (1, 3),
            )
            .with_edit_info(0, (1, 2, "* ")),
            reject_start(
                "/* comment\n\ncomment*/",
                "/* comment\n\ncomment */",
                EXPECTED_CLOSING_MSG,
                (3, 7),
            )
            .with_edit_info(0, (18, 19, "t ")),
            reject_start(
                "/*!copyright */",
                "/* !copyright */",
                EXPECTED_OPENING_MSG,
                (1, 3),
            )
            .with_edit_info(0, (1, 2, "* ")),
            reject_start(
                "/*comment\n *comment\n *comment\n */",
                "/* comment\n *comment\n *comment\n */",
                EXPECTED_OPENING_MSG,
                (1, 3),
            )
            .with_edit_info(0, (1, 2, "* ")),
            reject_warnings(
                "/*comment*/",
                "/* comment */",
                vec![
                    (EXPECTED_OPENING_MSG.to_string(), (1, 3, 1, 4)),
                    (EXPECTED_CLOSING_MSG.to_string(), (1, 9, 1, 10)),
                ],
            )
            .with_edit_info(0, (1, 2, "* ")),
        ];
        Tester::new(RULE_NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn never() {
        let pass = [
            "/*comment*/",
            "/*comment comment*/",
            "/*comment\ncomment*/",
            "/*comment\n\ncomment*/",
            "/**comment*/",
            "/****comment***/",
            "/*! copyright */",
            "/*# sourcemap */",
        ];
        let fail = [
            reject_start("/* comment*/", "/*comment*/", REJECTED_OPENING_MSG, (1, 3))
                .with_edit_info(0, (2, 3, "")),
            reject_start(
                "/** comment*/",
                "/**comment*/",
                REJECTED_OPENING_MSG,
                (1, 4),
            )
            .with_edit_info(0, (3, 4, "")),
            reject_start("/*comment */", "/*comment*/", REJECTED_CLOSING_MSG, (1, 10))
                .with_edit_info(0, (9, 10, "")),
            reject(
                "/*  comment*/",
                "/*comment*/",
                REJECTED_OPENING_MSG,
                (1, 3, 1, 5),
            )
            .with_edit_info(0, (2, 4, "")),
            reject(
                "/*comment  */",
                "/*comment*/",
                REJECTED_CLOSING_MSG,
                (1, 10, 1, 12),
            )
            .with_edit_info(0, (9, 11, "")),
            reject_start("/*\ncomment*/", "/*comment*/", REJECTED_OPENING_MSG, (1, 3))
                .with_edit_info(0, (2, 3, "")),
            reject_start(
                "/*comment\n*/",
                "/*comment*/",
                REJECTED_CLOSING_MSG,
                (1, 10),
            )
            .with_edit_info(0, (9, 10, "")),
            reject_start(
                "/* comment comment*/",
                "/*comment comment*/",
                REJECTED_OPENING_MSG,
                (1, 3),
            )
            .with_edit_info(0, (2, 3, "")),
            reject_start(
                "/*comment comment */",
                "/*comment comment*/",
                REJECTED_CLOSING_MSG,
                (1, 18),
            )
            .with_edit_info(0, (17, 18, "")),
            reject_start(
                "/* comment\n\ncomment*/",
                "/*comment\n\ncomment*/",
                REJECTED_OPENING_MSG,
                (1, 3),
            )
            .with_edit_info(0, (2, 3, "")),
            reject(
                "/*comment\n\ncomment */",
                "/*comment\n\ncomment*/",
                REJECTED_CLOSING_MSG,
                (3, 8, 3, 9),
            )
            .with_edit_info(0, (18, 19, "")),
            reject(
                "/*comment\n *comment\n *comment\n */",
                "/*comment\n *comment\n *comment*/",
                REJECTED_CLOSING_MSG,
                (3, 10, 4, 2),
            )
            .with_edit_info(0, (29, 31, "")),
            reject(
                "/*comment\n \t*/",
                "/*comment*/",
                REJECTED_CLOSING_MSG,
                (1, 10, 2, 3),
            )
            .with_edit_info(0, (9, 12, "")),
        ];
        Tester::new(RULE_NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn stylelint_scss_always() {
        Tester::new(RULE_NAME, json!(["always"]), ["//comment"], [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_never() {
        Tester::new(RULE_NAME, json!(["never"]), ["// comment"], [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_less_always() {
        Tester::new(RULE_NAME, json!(["always"]), ["//comment"], [])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_less_never() {
        Tester::new(RULE_NAME, json!(["never"]), ["// comment"], [])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn utf8_and_both_edges_edge_cases() {
        let pass_always = ["/* привет */", "/* 🎨 */"];
        let fail_always = [
            reject(
                "/*привет */",
                "/* привет */",
                EXPECTED_OPENING_MSG,
                (1, 3, 1, 4),
            )
            .with_edit_info(0, (1, 2, "* ")),
            reject(
                "/* привет*/",
                "/* привет */",
                EXPECTED_CLOSING_MSG,
                (1, 9, 1, 10),
            )
            .with_edit_info(0, (8, 9, "т ")),
            reject_warnings(
                "/*привет*/",
                "/* привет */",
                vec![
                    (EXPECTED_OPENING_MSG.to_string(), (1, 3, 1, 4)),
                    (EXPECTED_CLOSING_MSG.to_string(), (1, 8, 1, 9)),
                ],
            )
            .with_edit_info(0, (1, 2, "* ")),
        ];
        Tester::new(RULE_NAME, json!(["always"]), pass_always, fail_always)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();

        let pass_never = ["/*привет*/", "/*🎨*/"];
        let fail_never = [reject_warnings(
            "/* привет */",
            "/*привет*/",
            vec![
                (REJECTED_OPENING_MSG.to_string(), (1, 3, 1, 4)),
                (REJECTED_CLOSING_MSG.to_string(), (1, 10, 1, 11)),
            ],
        )
        .with_edit_info(0, (2, 3, ""))];
        Tester::new(RULE_NAME, json!(["never"]), pass_never, fail_never)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn whitespace_only_comment_never() {
        // The same whitespace run is both the left and the right word.
        let fail = [reject_warnings(
            "/*   */",
            "/**/",
            vec![
                (REJECTED_OPENING_MSG.to_string(), (1, 3, 1, 6)),
                (REJECTED_CLOSING_MSG.to_string(), (1, 3, 1, 6)),
            ],
        )
        .with_edit_info(0, (2, 5, ""))];
        Tester::new(RULE_NAME, json!(["never"]), ["/**/"], fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn asterisk_only_comments_always() {
        // No inner text: the opener and the closer are carved out of the same asterisks.
        let fail = [
            reject_warnings(
                "/**/",
                "/* */",
                vec![
                    (EXPECTED_OPENING_MSG.to_string(), (1, 3, 1, 4)),
                    (EXPECTED_CLOSING_MSG.to_string(), (1, 2, 1, 3)),
                ],
            )
            .with_edit_info(0, (1, 2, "* ")),
            reject_warnings(
                "/***/",
                "/** */",
                vec![
                    (EXPECTED_OPENING_MSG.to_string(), (1, 4, 1, 5)),
                    (EXPECTED_CLOSING_MSG.to_string(), (1, 3, 1, 4)),
                ],
            )
            .with_edit_info(0, (2, 3, "* ")),
        ];
        Tester::new(RULE_NAME, json!(["always"]), ["/* */"], fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }
}
