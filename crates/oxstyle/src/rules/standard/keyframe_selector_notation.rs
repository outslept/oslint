//! Specifies keyword or percentage notation for keyframe selectors (`keyframe-selector-notation`).
//!

//!
//! # Checked Constructs
//! 1. **Keyframe selectors**: Inspects endpoint selectors (`from`, `to`, `0%`,
//!    `100%`) inside `@keyframes` at-rules (including case variations and
//!    vendor-prefixed variants such as `@-webkit-keyframes`, `@-moz-keyframes`,
//!    and `@-o-keyframes`, matching Stylelint's `atRuleRegexes.keyframesName`).
//! 2. **Ignored constructs**:
//!    - Intermediate percentage selectors (e.g., `20%`, `50%`, `80%`).
//!    - Scroll-driven animation `<timeline-range-name> <percentage>` selectors
//!      (e.g., `cover 0%`, `contain 100%`, `entry 0%`, `exit 100%`,
//!      `entry-crossing 0%`, `exit-crossing 100%`).
//!    - Keyword-only `@keyframes` blocks when configured with
//!      `"percentage-unless-within-keyword-only-block"`.

use super::keyframe_block_no_duplicate_selectors::{
    is_keyframes, selector_span, walk_keyframe_blocks,
};
use crate::{context::LintContext, diagnostic::Fix};
use oxc_css_parser::ast::AtRule;

/// Primary configuration mode for `keyframe-selector-notation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyframeSelectorMode {
    /// Require percentage notation unless every selector in the `@keyframes`
    /// block is `from` or `to`.
    #[default]
    PercentageUnlessWithinKeywordOnlyBlock,
    /// Always require `0%` and `100%` instead of `from` and `to`.
    Percentage,
    /// Always require `from` and `to` instead of bare `0%` and `100%`.
    Keyword,
}

crate::define_oxstyle_rule! {
    /// Enforces keyword or percentage notation for keyframe endpoints.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/keyframe-selector-notation>
    ///
    /// ### What it does
    ///
    /// Primary options:
    /// - `"percentage"`: replace `from` and `to` with `0%` and `100%`.
    /// - `"percentage-unless-within-keyword-only-block"`: do the same unless
    ///   every selector in the `@keyframes` rule is `from` or `to`.
    /// - `"keyword"`: replace bare `0%` and `100%` with `from` and `to`.
    ///
    /// Auto-fix changes only the selector, leaving other percentages and
    /// timeline ranges such as `entry 0%` alone.
    ///
    /// ```css
    /// @keyframes fade { from { opacity: 0; } } /* fixes to 0% with "percentage" */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. In
    /// [`@keyframes`](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/At-rules/@keyframes),
    /// `from` and `to` are equivalent to `0%` and `100%`.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @keyframes foo { 0% {} 100% {} }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @keyframes foo { from {} to {} }
    /// ```
    "keyframe-selector-notation", style, fix = fix, short_description = "Specify keyword or percentage notation for keyframe selectors";
    #[derive(Default, Debug, Clone)]
    pub struct KeyframeSelectorNotation {
        /// Configured notation mode for keyframe endpoint selectors.
        pub mode: KeyframeSelectorMode,
    }
}

/// Formats the diagnostic message when a keyframe selector does not match the configured notation.
#[inline]
#[must_use]
fn expected_message(selector: &str, fixed_selector: &str) -> String {
    format!("Expected \"{selector}\" to be \"{fixed_selector}\"")
}

/// Maps a keyword keyframe selector (`from` or `to`, matched ASCII case-insensitively)
/// to its percentage equivalent (`0%` or `100%`).
#[inline]
#[must_use]
fn keyword_percentage(selector: &str) -> Option<&'static str> {
    if selector.eq_ignore_ascii_case("from") {
        Some("0%")
    } else if selector.eq_ignore_ascii_case("to") {
        Some("100%")
    } else {
        None
    }
}

impl crate::rules::CssRule for KeyframeSelectorNotation {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let mode = match primary.as_str() {
            Some("percentage") => KeyframeSelectorMode::Percentage,
            Some("keyword") => KeyframeSelectorMode::Keyword,
            _ => KeyframeSelectorMode::PercentageUnlessWithinKeywordOnlyBlock,
        };
        Some(KeyframeSelectorNotation { mode })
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

crate::impl_rule_runner!(KeyframeSelectorNotation, run = [AtRule]);

impl KeyframeSelectorNotation {
    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if !is_keyframes(at_rule, ctx.source) {
            return;
        }
        let Some(block) = &at_rule.block else {
            return;
        };
        let mut selectors = Vec::new();
        walk_keyframe_blocks(block, &mut |frame| {
            selectors.extend(
                frame
                    .selectors
                    .iter()
                    .map(|selector| (selector_span(selector), frame.span)),
            );
        });
        if self.mode == KeyframeSelectorMode::PercentageUnlessWithinKeywordOnlyBlock
            && selectors
                .iter()
                .all(|&(span, _)| keyword_percentage(ctx.slice(span)).is_some())
        {
            return;
        }
        for (span, frame_span) in selectors {
            let raw = ctx.slice(span);
            let expected = match self.mode {
                KeyframeSelectorMode::Keyword => match raw {
                    "0%" => Some("from"),
                    "100%" => Some("to"),
                    _ => None,
                },
                KeyframeSelectorMode::Percentage
                | KeyframeSelectorMode::PercentageUnlessWithinKeywordOnlyBlock => {
                    keyword_percentage(raw)
                }
            };
            if let Some(expected) = expected {
                ctx.report_with_fix(
                    Self::NAME,
                    span,
                    expected_message(raw, expected),
                    Fix::single(span, expected).with_node(frame_span),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::expected_message;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = "keyframe-selector-notation";

    const ACCEPT_TIMELINE_RANGE_NAME_TEST_CASES: [&str; 7] = [
        "@keyframes foo { cover 0% {} cover 100% {} }",
        "@keyframes foo { contain 0% {} contain 100% {} }",
        "@keyframes foo { entry 0% {} entry 100% {} }",
        "@keyframes foo { exit 0% {} exit 100% {} }",
        "@keyframes foo { entry-crossing 0% {} entry-crossing 100% {} }",
        "@keyframes foo { exit-crossing 0% {} exit-crossing 100% {} }",
        "@keyframes foo { cover {} }",
    ];

    #[test]
    fn stylelint_keyword() {
        let mut pass = vec![
            "@keyframes foo { from {} }",
            "@keyframes foo { to {} }",
            "@keyframes foo { from {} to {} }",
            "@keyframes foo { from {} from {} to {} }",
            "@keyframes foo { from {} 50% {} to {} }",
            "@keyframes foo { from, to {} }",
            "@keyframes foo { {} }",
            "@keyframes foo { .from {} }",
        ];
        pass.extend_from_slice(&ACCEPT_TIMELINE_RANGE_NAME_TEST_CASES);

        let fail = [
            reject(
                "@keyframes foo { 0% {} }",
                "@keyframes foo { from {} }",
                expected_message("0%", "from"),
                (1, 18, 1, 20),
            )
            .with_edit_info(0, (17, 19, "from")),
            reject(
                "@keyframes foo { 100% {} }",
                "@keyframes foo { to {} }",
                expected_message("100%", "to"),
                (1, 18, 1, 22),
            )
            .with_edit_info(0, (17, 21, "to")),
            reject_warnings(
                "@keyframes foo { 0% {} 100% {} }",
                "@keyframes foo { from {} to {} }",
                vec![
                    (expected_message("0%", "from"), (1, 18, 1, 20)),
                    (expected_message("100%", "to"), (1, 24, 1, 28)),
                ],
            )
            .with_edit_info(0, (17, 19, "from"))
            .with_edit_info(1, (23, 27, "to")),
            reject_warnings(
                "@keyframes foo { 0%, 0% {} }",
                "@keyframes foo { from, from {} }",
                vec![
                    (expected_message("0%", "from"), (1, 18, 1, 20)),
                    (expected_message("0%", "from"), (1, 22, 1, 24)),
                ],
            )
            .with_edit_info(0, (17, 19, "from")),
            reject_warnings(
                "@keyframes foo { 100%, 0% {} }",
                "@keyframes foo { to, from {} }",
                vec![
                    (expected_message("100%", "to"), (1, 18, 1, 22)),
                    (expected_message("0%", "from"), (1, 24, 1, 26)),
                ],
            )
            .with_edit_info(0, (17, 21, "to")),
            reject_warnings(
                "@keyframes foo { 0% {} 0% {} 100% {} }",
                "@keyframes foo { from {} from {} to {} }",
                vec![
                    (expected_message("0%", "from"), (1, 18, 1, 20)),
                    (expected_message("0%", "from"), (1, 24, 1, 26)),
                    (expected_message("100%", "to"), (1, 30, 1, 34)),
                ],
            )
            .with_edit_info(0, (17, 19, "from"))
            .with_edit_info(1, (23, 25, "from"))
            .with_edit_info(2, (29, 33, "to")),
            reject_warnings(
                "@keyframes foo { 0% {} 50% {} 100% {} }",
                "@keyframes foo { from {} 50% {} to {} }",
                vec![
                    (expected_message("0%", "from"), (1, 18, 1, 20)),
                    (expected_message("100%", "to"), (1, 31, 1, 35)),
                ],
            )
            .with_edit_info(0, (17, 19, "from"))
            .with_edit_info(1, (30, 34, "to")),
            reject_warnings(
                "@keyframes foo { 0%, 100% {} }",
                "@keyframes foo { from, to {} }",
                vec![
                    (expected_message("0%", "from"), (1, 18, 1, 20)),
                    (expected_message("100%", "to"), (1, 22, 1, 26)),
                ],
            )
            .with_edit_info(0, (17, 19, "from")),
        ];

        Tester::new(RULE_NAME, json!("keyword"), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_percentage() {
        let mut pass = vec![
            "@keyframes foo { 0% {} }",
            "@keyframes foo { 100% {} }",
            "@keyframes foo { 0% {} 100% {} }",
            "@keyframes foo { 0% {} 0% {} 100% {} }",
            "@keyframes foo { 0%, 100% {} }",
            "@keyframes foo {\n\t/* stylelint-disable-next-line keyframe-selector-notation */\n\tfrom, /* stylelint-disable-next-line keyframe-selector-notation */\n\tfrom,\n\t/* stylelint-disable-next-line keyframe-selector-notation */\n\tfrom\n\t{}\n}",
        ];
        pass.extend_from_slice(&ACCEPT_TIMELINE_RANGE_NAME_TEST_CASES);

        let fail = [
            reject(
                "@keyframes foo { from {} }",
                "@keyframes foo { 0% {} }",
                expected_message("from", "0%"),
                (1, 18, 1, 22),
            )
            .with_edit_info(0, (17, 21, "0%")),
            reject(
                "@keyframes foo { to {} }",
                "@keyframes foo { 100% {} }",
                expected_message("to", "100%"),
                (1, 18, 1, 20),
            )
            .with_edit_info(0, (17, 19, "100%")),
            reject_warnings(
                "@keyframes foo { from {} to {} }",
                "@keyframes foo { 0% {} 100% {} }",
                vec![
                    (expected_message("from", "0%"), (1, 18, 1, 22)),
                    (expected_message("to", "100%"), (1, 26, 1, 28)),
                ],
            )
            .with_edit_info(0, (17, 21, "0%"))
            .with_edit_info(1, (25, 27, "100%")),
            reject_warnings(
                "@keyframes foo { from {} from {} to {} }",
                "@keyframes foo { 0% {} 0% {} 100% {} }",
                vec![
                    (expected_message("from", "0%"), (1, 18, 1, 22)),
                    (expected_message("from", "0%"), (1, 26, 1, 30)),
                    (expected_message("to", "100%"), (1, 34, 1, 36)),
                ],
            )
            .with_edit_info(0, (17, 21, "0%"))
            .with_edit_info(1, (25, 29, "0%"))
            .with_edit_info(2, (33, 35, "100%")),
            reject_warnings(
                "@keyframes foo { from {} 50% {} to {} }",
                "@keyframes foo { 0% {} 50% {} 100% {} }",
                vec![
                    (expected_message("from", "0%"), (1, 18, 1, 22)),
                    (expected_message("to", "100%"), (1, 33, 1, 35)),
                ],
            )
            .with_edit_info(0, (17, 21, "0%"))
            .with_edit_info(1, (32, 34, "100%")),
            reject_warnings(
                "@keyframes foo { from, to {} }",
                "@keyframes foo { 0%, 100% {} }",
                vec![
                    (expected_message("from", "0%"), (1, 18, 1, 22)),
                    (expected_message("to", "100%"), (1, 24, 1, 26)),
                ],
            )
            .with_edit_info(0, (17, 21, "0%")),
            reject_warnings(
                "@keyframes foo {\n\t/* a comment */\n\tfrom, /* a comment */\n\tfrom,\n\t/* a comment */\n\tfrom\n\t{}\n}",
                "@keyframes foo {\n\t/* a comment */\n\t0%, /* a comment */\n\t0%,\n\t/* a comment */\n\t0%\n\t{}\n}",
                vec![
                    (expected_message("from", "0%"), (3, 2, 3, 6)),
                    (expected_message("from", "0%"), (4, 2, 4, 6)),
                    (expected_message("from", "0%"), (6, 2, 6, 6)),
                ],
            )
            .with_edit_info(0, (35, 39, "0%")),
        ];

        Tester::new(RULE_NAME, json!("percentage"), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_percentage_unless_within_keyword_only_block() {
        let mut pass = vec![
            "@keyframes foo { 0% {} 100% {} }",
            "@keyframes foo { 0% {} 20%,80% {} 100% {} }",
            "@keyframes foo { 0%,100% {} }",
            "@keyframes foo { from {} to {} }",
            "@keyframes foo { from,to {} }",
            "@keyframes foo { from {} TO {} }",
            "@keyframes foo { from,TO {} }",
        ];
        pass.extend_from_slice(&ACCEPT_TIMELINE_RANGE_NAME_TEST_CASES);

        let fail = [
            reject(
                "@keyframes foo { from {} 100% {} }",
                "@keyframes foo { 0% {} 100% {} }",
                expected_message("from", "0%"),
                (1, 18, 1, 22),
            )
            .with_edit_info(0, (17, 21, "0%")),
            reject(
                "@keyframes foo { 0% {} to {} }",
                "@keyframes foo { 0% {} 100% {} }",
                expected_message("to", "100%"),
                (1, 24, 1, 26),
            )
            .with_edit_info(0, (23, 25, "100%")),
            reject_warnings(
                "@keyframes foo { from {} 20%,80% {} to {} }",
                "@keyframes foo { 0% {} 20%,80% {} 100% {} }",
                vec![
                    (expected_message("from", "0%"), (1, 18, 1, 22)),
                    (expected_message("to", "100%"), (1, 37, 1, 39)),
                ],
            )
            .with_edit_info(0, (17, 21, "0%"))
            .with_edit_info(1, (36, 38, "100%")),
            reject(
                "@keyframes foo { from,100% {} }",
                "@keyframes foo { 0%,100% {} }",
                expected_message("from", "0%"),
                (1, 18, 1, 22),
            )
            .with_edit_info(0, (17, 21, "0%")),
            reject(
                "@keyframes foo { 0%,to {} }",
                "@keyframes foo { 0%,100% {} }",
                expected_message("to", "100%"),
                (1, 21, 1, 23),
            )
            .with_edit_info(0, (20, 22, "100%")),
            reject(
                "@keyframes foo { 0%,TO {} }",
                "@keyframes foo { 0%,100% {} }",
                expected_message("TO", "100%"),
                (1, 21, 1, 23),
            )
            .with_edit_info(0, (20, 22, "100%")),
        ];

        Tester::new(
            RULE_NAME,
            json!("percentage-unless-within-keyword-only-block"),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn percentage_fixes_only_the_selectors() {
        let fail = [reject_warnings(
            "@keyframes foo {\n  /* lead, { */\n  FROM, /* between, } */\n  to /* tail, */ {}\n}",
            "@keyframes foo {\n  /* lead, { */\n  0%, /* between, } */\n  100% /* tail, */ {}\n}",
            vec![
                (expected_message("FROM", "0%"), (3, 3, 3, 7)),
                (expected_message("to", "100%"), (4, 3, 4, 5)),
            ],
        )];
        Tester::new(RULE_NAME, json!("percentage"), [], fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn keyword_only_exception_uses_the_entire_block() {
        let pass = ["@keyframes foo { /* before, */ from, TO /* after, */ {} }"];
        let fail = [reject(
            "@-o-keyframes foo {\n  from {}\n  entry 0% {}\n}",
            "@-o-keyframes foo {\n  0% {}\n  entry 0% {}\n}",
            expected_message("from", "0%"),
            (2, 3, 2, 7),
        )];
        Tester::new(
            RULE_NAME,
            json!("percentage-unless-within-keyword-only-block"),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn keyword_only_fixes_bare_endpoint_percentages() {
        let fail = [reject(
            "@keyframes foo {\n  entry 0%, /* keep, */ 100% {}\n}",
            "@keyframes foo {\n  entry 0%, /* keep, */ to {}\n}",
            expected_message("100%", "to"),
            (2, 25, 2, 29),
        )];
        Tester::new(RULE_NAME, json!("keyword"), [], fail)
            .with_fix(true)
            .test();
    }
}
