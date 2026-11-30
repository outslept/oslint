//! Disallows empty sources (`no-empty-source`).
//!
//! # Checked Constructs
//!
//! 1. **Empty or Whitespace-Only Stylesheets**: Reports stylesheets that contain
//!    no statements or comments (only whitespace, tabs, newlines, or a UTF-8 BOM).
//! 2. **Configuration-Comment-Only Stylesheets**: Reports stylesheets whose only
//!    comments are Stylelint configuration comments (such as
//!    `/* stylelint-disable foo */`) and that contain no other statements or
//!    regular comments.
//! 3. **Non-Standard Residual Text (`#8547`)**: Treats stylesheets with non-empty
//!    trailing non-whitespace text (such as unparsed template interpolations) as
//!    non-empty.

use crate::{context::LintContext, rules::Rule};
use oxc_css_parser::{Span, ast::Stylesheet};

crate::define_stx_lint! {
    /// Report empty stylesheets, including those with only whitespace or
    /// Stylelint configuration comments.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/no-empty-source>
    ///
    /// Enable with `true`; there are no rule-specific options. An ordinary
    /// comment counts as content, so this stylesheet passes:
    ///
    /// ```css
    /// /* Styles will be added here. */
    /// ```
    "no-empty-source", suspicious,
    recommended = true,
    short_description = "Disallow empty sources.";
    /// Rule implementation for `no-empty-source`.
    pub struct NoEmptySource;
}

/// Returns the diagnostic message for an empty source.
#[inline]
#[must_use]
pub const fn rejected_message() -> &'static str {
    "Empty source"
}

/// Returns `true` if `content` (the text inside a comment) is a Stylelint
/// configuration command (`stylelint-disable*`, `stylelint-enable`, `stylelint-configure`).
fn is_configuration_comment(content: &str) -> bool {
    let trimmed = content.trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}');
    for prefix in [
        "stylelint-disable-next-line",
        "stylelint-disable-line",
        "stylelint-disable",
        "stylelint-enable",
        "stylelint-configure",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix)
            && (rest.is_empty() || rest.starts_with(char::is_whitespace))
        {
            return true;
        }
    }
    false
}

/// Returns `true` if a source gap between block comments contains any notable content
/// (either non-comment non-whitespace text or a non-configuration `//` comment).
fn has_notable_gap_content(gap: &str) -> bool {
    let bytes = gap.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            let line_start = i + 2;
            i += 2;
            while i < len && bytes[i] != b'\n' && bytes[i] != b'\r' {
                i += 1;
            }
            if !is_configuration_comment(&gap[line_start..i]) {
                return true;
            }
            continue;
        }

        let ch = gap[i..].chars().next().unwrap_or(' ');
        if !ch.is_whitespace() && ch != '\u{feff}' {
            return true;
        }
        i += ch.len_utf8();
    }

    false
}

impl Rule for NoEmptySource {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "stylesheet source length is bounded by u32 span offsets"
    )]
    fn check_stylesheet<'a>(&self, ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        if !ast.statements.is_empty() {
            return;
        }

        let mut cursor = 0usize;
        for comment in ctx.comments {
            let c_start = comment.span.start as usize;
            let c_end = comment.span.end as usize;
            if c_start > cursor && has_notable_gap_content(&ctx.source[cursor..c_start]) {
                return;
            }
            if !is_configuration_comment(comment.content) {
                return;
            }
            cursor = c_end;
        }

        if cursor < ctx.source.len() && has_notable_gap_content(&ctx.source[cursor..]) {
            return;
        }

        ctx.report(
            self.name(),
            Span {
                start: 0,
                end: ctx.source.len() as u32 + 1,
            },
            rejected_message(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::rejected_message;
    use crate::tester::{Tester, reject};
    use serde_json::json;

    const RULE_NAME: &str = "no-empty-source";
    const REJECTED: &str = rejected_message();

    #[test]
    fn default_config() {
        let pass = [
            ".class {}",
            "   .class {}   ",
            "/* comment */",
            "\n.class {}",
            "\r\n.class {}",
            "/* stylelint-disable */",
            "/* stylelint-disable no-empty-source */",
        ];
        let fail = [
            reject("", None, REJECTED, (1, 1, 1, 2)),
            reject("   ", None, REJECTED, (1, 1, 1, 5)),
            reject("\t", None, REJECTED, (1, 1, 1, 3)),
            reject("\n", None, REJECTED, (1, 1, 2, 2)),
            reject("\r\n", None, REJECTED, (1, 1, 2, 2)),
            reject("\n\n\n", None, REJECTED, (1, 1, 4, 2)),
            reject("\r\n\r\n\r\n", None, REJECTED, (1, 1, 4, 2)),
            reject("  \n  ", None, REJECTED, (1, 1, 2, 4)),
            reject("  \r\n  ", None, REJECTED, (1, 1, 2, 4)),
            reject("/* stylelint-disable foo */", None, REJECTED, (1, 1, 1, 29)),
        ];
        Tester::new(RULE_NAME, json!([true]), pass, fail).test();
    }

    #[test]
    fn edge_cases_and_comments() {
        let pass = [
            "/* stylelint-disable--not-a-command */",
            "/* config */\n/* ordinary comment */",
        ];
        let fail = [
            reject(
                "/* stylelint-disable foo -- reason */",
                None,
                REJECTED,
                (1, 1, 1, 39),
            ),
            reject(
                "/* stylelint-disable foo */\n/* stylelint-enable foo */",
                None,
                REJECTED,
                (1, 1, 2, 28),
            ),
        ];
        Tester::new(RULE_NAME, json!([true]), pass, fail).test();

        Tester::new(
            RULE_NAME,
            json!([true]),
            ["// ordinary single-line comment\n"],
            [reject(
                "// stylelint-disable foo\n",
                None,
                REJECTED,
                (1, 1, 2, 2),
            )],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    #[ignore = "postcss-html not supported"]
    fn html_syntax() {
        let fail = [reject("<style>\n</style>", None, REJECTED, (2, 1, 2, 2))];
        Tester::new(RULE_NAME, json!([true]), ["<html></html>"], fail)
            .with_custom_syntax("postcss-html")
            .test();
    }

    #[test]
    #[ignore = "naiveCssInJs not supported"]
    fn css_in_js_syntax() {
        Tester::new(RULE_NAME, json!([true]), ["css` $var `;"], [])
            .with_custom_syntax("naiveCssInJs")
            .test();
    }
}
