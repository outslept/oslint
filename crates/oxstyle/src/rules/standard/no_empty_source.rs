//! Disallows empty sources (`no-empty-source`).
//!
//! # Checked Constructs
//!
//! 1. **Empty or Whitespace-Only Stylesheets**: Reports stylesheets that contain
//!    no statements or comments (only whitespace, tabs, newlines, or a UTF-8 BOM).
//! 2. **Configuration-Comment-Only Stylesheets**: Reports stylesheets whose only
//!    comments are Stylelint configuration comments (such as
//!    `/* oxstyle-disable foo */` or `/* stylelint-disable foo */`) and that contain no other statements or
//!    regular comments.
//! 3. **Non-Standard Residual Text (`#8547`)**: Treats stylesheets with non-empty
//!    trailing non-whitespace text (such as unparsed template interpolations) as
//!    non-empty.

use crate::context::LintContext;
use oxc_css_parser::{Span, ast::Stylesheet};

crate::define_oxstyle_rule! {
    /// Report empty stylesheets, including those with only whitespace or Stylelint
    /// configuration comments.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/no-empty-source>
    ///
    /// ### What it does
    ///
    /// Enable with `true`; there are no rule-specific options. An ordinary
    /// comment counts as content, so this stylesheet passes:
    ///
    /// ```css
    /// /* Styles will be added here. */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid leftovers from edits. An empty source does nothing.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// /* */
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: red; }
    /// ```
    "no-empty-source", suspicious,
    recommended = true,
    short_description = "Disallow empty sources.";
    /// Rule implementation for `no-empty-source`.
        #[derive(Debug, Clone)]
    pub struct NoEmptySource;
}

/// Returns the diagnostic message for an empty source.
#[inline]
#[must_use]
pub const fn rejected_message() -> &'static str {
    "Empty source"
}

/// Returns `true` if a source gap between block comments contains any notable content
/// (either non-comment non-whitespace text or a non-configuration `//` comment).
fn has_notable_gap_content(gap: &str, is_command: &impl Fn(&str) -> bool) -> bool {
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
            if !is_command(&gap[line_start..i]) {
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

impl crate::rules::CssRule for NoEmptySource {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        Some(NoEmptySource)
    }
    fn run_once<'a>(&self, ctx: &mut crate::lint::context::LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
    }
}

crate::impl_rule_runner!(NoEmptySource, run_once);

impl NoEmptySource {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "stylesheet source length is bounded by u32 span offsets"
    )]
    fn check_stylesheet<'a>(&self, ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        if !ast.statements.is_empty() {
            return;
        }
        let is_command = |text: &str| ctx.is_configuration_comment(text);
        let mut cursor = 0usize;
        for comment in ctx.comments {
            let c_start = comment.span.start as usize;
            let c_end = comment.span.end as usize;
            if c_start > cursor
                && has_notable_gap_content(&ctx.source[cursor..c_start], &is_command)
            {
                return;
            }
            if !is_command(comment.content) {
                return;
            }
            cursor = c_end;
        }
        if cursor < ctx.source.len() && has_notable_gap_content(&ctx.source[cursor..], &is_command)
        {
            return;
        }
        ctx.report(
            Self::NAME,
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
}
