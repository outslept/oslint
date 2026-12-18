//! Disallows deprecated at-rules (`at-rule-no-deprecated`).
//!
//! # Checked Constructs
//!
//! 1. Standard-syntax at-rules at the root level or nested inside style/at-rule blocks.
//! 2. Names found in Stylelint's `deprecatedAtKeywords` set, matched case-insensitively.
//! 3. `@nest` with a block is autofixable: `@nest` and the whitespace/comments that
//!    follow it are removed, which turns the at-rule into a plain nested style rule.
//!    A blockless `@nest` is reported without a fix.
//! 4. Non-standard preprocessor constructs (Less variables such as `@viewport: 100vw`,
//!    mixin calls such as `@document()`, interpolated names such as `@nest-#{$var}`)
//!    are skipped by the standard-at-rule scanner.
//!
//! The `ignoreAtRules` secondary option is matched against the name as written
//! (case-sensitively), exactly like Stylelint's `optionsMatches`.

use memchr::memchr;
use oxc_css_parser::Span;
use serde_json::Value;

use crate::{
    context::LintContext,
    diagnostic::Fix,
    lint::semantic::AstKind,
    rules::CssRule,
    utils::{
        options::{OptionMatcher, options_matches, parse_option_matchers},
        reference::{DEPRECATED_AT_KEYWORDS, in_set_ignore_case},
        scan::for_each_standard_at_rule,
    },
};

crate::define_oxstyle_rule! {
    /// Disallows deprecated at-rules.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/at-rule-no-deprecated>
    ///
    /// ### What it does
    ///
    /// Reports any standard-syntax at-rule listed in Stylelint's `deprecatedAtKeywords`
    /// unless exempted by `ignoreAtRules`. A `@nest` rule with a block is autofixed by
    /// converting it into a standard nested style rule.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid at-rules that browsers may remove at any time, e.g. `@nest`. Some
    /// already have, and a removed at-rule is
    /// [ignored along with everything inside](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Syntax/Error_handling#at-rule_errors).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @viewport {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @starting-style {}
    /// ```
    "at-rule-no-deprecated", correctness, fix = conditional, recommended = true,
    short_description = "Disallow deprecated at-rules.";
    #[derive(Debug, Clone)]
    pub struct AtRuleNoDeprecated {
        /// Compiled matchers of the `ignoreAtRules` secondary option.
        ignore_at_rules: Vec<OptionMatcher>,
    }
}

/// Formats the diagnostic message; `at_rule` includes the leading `@`.
#[inline]
#[must_use]
fn rejected_message(at_rule: &str) -> String {
    format!("Deprecated at-rule \"{at_rule}\"")
}

/// The span of the node Stylelint calls `atRule.parent`, for the at-rule starting at `start`.
///
/// The flat node list puts the statements of a block under a `SimpleBlock`; Stylelint's
/// parent is the rule or at-rule that owns the block, so the `SimpleBlock` is skipped.
/// `None` when no at-rule node starts there (for instance when the file failed to parse).
fn parent_span(ctx: &LintContext<'_>, start: u32) -> Option<Span> {
    let nodes = ctx.nodes();
    let at_rule = nodes
        .iter()
        .find(|node| matches!(node.kind(), AstKind::AtRule(_)) && node.span().start == start)?;
    let mut parent = nodes.parent_node(at_rule.id())?;
    if matches!(parent.kind(), AstKind::SimpleBlock(_)) {
        parent = nodes.parent_node(parent.id())?;
    }
    Some(parent.span())
}

impl CssRule for AtRuleNoDeprecated {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        // Stylelint declares no `possible` values for the primary option, so only `true` is valid.
        if !matches!(primary, Some(Value::Bool(true))) {
            return None;
        }
        Some(Self {
            ignore_at_rules: parse_option_matchers(
                secondary.and_then(Value::as_object),
                "ignoreAtRules",
            ),
        })
    }

    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        memchr(b'@', ctx.source.as_bytes()).is_some()
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        for_each_standard_at_rule(ctx.source, |at_rule| {
            // Cheap set lookup first; `ignoreAtRules` may run a regex.
            if !in_set_ignore_case(DEPRECATED_AT_KEYWORDS, at_rule.name)
                || options_matches(&self.ignore_at_rules, at_rule.name)
            {
                return;
            }
            // Only a `@nest` with a block can be turned into a nested style rule.
            let fix = (at_rule.has_block && at_rule.name.eq_ignore_ascii_case("nest")).then(|| {
                let fix = Fix::single(
                    Span {
                        start: at_rule.span.start,
                        end: at_rule.prelude_span.start,
                    },
                    String::new(),
                );
                // Stylelint names the parent of the at-rule as the fix's node, so a second
                // `@nest` in the same parent gets no edit info.
                match parent_span(ctx, at_rule.span.start) {
                    Some(parent) => fix.with_node(parent),
                    None => fix,
                }
            });
            ctx.report_with_fix(
                Self::NAME,
                at_rule.span,
                rejected_message(at_rule.at_name),
                fix,
            );
        });
    }
}

crate::impl_rule_runner!(AtRuleNoDeprecated, run_once);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_edit, reject_edit_warnings, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = AtRuleNoDeprecated::NAME;

    #[test]
    fn stylelint_default_options() {
        let pass = vec![
            "@position-try --foo {}",
            "@starting-style {}",
            "@container (min-width: 700px) {}",
            "@CONTAINER (min-width: 500px) {}",
            "a { @apply --foo; }",
        ];
        let fail = vec![
            reject(
                "@document url(http://www.w3.org/);",
                None,
                rejected_message("@document"),
                (1, 1, 1, 10),
            ),
            reject(
                "@VIEWPORT { orientation: landscape; }",
                None,
                rejected_message("@VIEWPORT"),
                (1, 1, 1, 10),
            ),
            reject(
                "a { @nest .foo & {} }",
                "a { .foo & {} }",
                rejected_message("@nest"),
                (1, 5, 1, 10),
            ),
            reject(
                "a { @NEST .foo & {} }",
                "a { .foo & {} }",
                rejected_message("@NEST"),
                (1, 5, 1, 10),
            ),
            reject(
                "a { @nest .foo /* comment */ & {} }",
                "a { .foo /* comment */ & {} }",
                rejected_message("@nest"),
                (1, 5, 1, 10),
            ),
            reject_warnings(
                "a { @nest .foo {} @nest .bar {} }",
                "a { .foo {} .bar {} }",
                vec![
                    (rejected_message("@nest"), (1, 5, 1, 10)),
                    (rejected_message("@nest"), (1, 19, 1, 24)),
                ],
            ),
        ];
        Tester::new(RULE_NAME, json!(true), &pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_default_options_edit_info() {
        let fail = vec![
            reject_edit_warnings(
                "@document url(http://www.w3.org/);",
                vec![(rejected_message("@document"), (1, 1, 1, 10), None)],
            ),
            reject_edit_warnings(
                "@VIEWPORT { orientation: landscape; }",
                vec![(rejected_message("@VIEWPORT"), (1, 1, 1, 10), None)],
            ),
            reject_edit(
                "a { @nest .foo & {} }",
                rejected_message("@nest"),
                (1, 5, 1, 10),
                (4, 10, ""),
            ),
            reject_edit(
                "a { @NEST .foo & {} }",
                rejected_message("@NEST"),
                (1, 5, 1, 10),
                (4, 10, ""),
            ),
            reject_edit(
                "a { @nest .foo /* comment */ & {} }",
                rejected_message("@nest"),
                (1, 5, 1, 10),
                (4, 10, ""),
            ),
            reject_edit_warnings(
                "a { @nest .foo {} @nest .bar {} }",
                vec![
                    (rejected_message("@nest"), (1, 5, 1, 10), Some((4, 10, ""))),
                    (rejected_message("@nest"), (1, 19, 1, 24), None),
                ],
            ),
        ];
        Tester::new(RULE_NAME, json!(true), [], &fail)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn stylelint_ignore_at_rules() {
        let pass = vec![
            "@document url(http://www.w3.org/);",
            "@viewport { orientation: landscape; }",
        ];
        let fail = vec![reject(
            "a { @nest .foo & {} }",
            None,
            rejected_message("@nest"),
            (1, 5, 1, 10),
        )];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreAtRules": ["document", "/^view/"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn only_true_enables_the_rule() {
        assert!(AtRuleNoDeprecated::from_configuration(Some(&json!(true)), None).is_some());
        assert!(AtRuleNoDeprecated::from_configuration(None, None).is_none());
        for primary in [
            json!(false),
            json!(null),
            json!("true"),
            json!(1),
            json!([true]),
            json!({}),
        ] {
            assert!(
                AtRuleNoDeprecated::from_configuration(Some(&primary), None).is_none(),
                "primary {primary} must not enable the rule"
            );
        }
    }

    #[test]
    fn ignore_at_rules_compares_the_name_as_written() {
        // The set lookup ignores case, `ignoreAtRules` does not.
        let fail = vec![reject(
            "@DOCUMENT url(http://www.w3.org/);",
            None,
            rejected_message("@DOCUMENT"),
            (1, 1, 1, 10),
        )];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreAtRules": ["document"] }]),
            [],
            &fail,
        )
        .test();
    }

    #[test]
    fn a_blockless_nest_is_reported_without_a_fix() {
        let fail = vec![reject_edit_warnings(
            "a { @nest .foo; }",
            vec![(rejected_message("@nest"), (1, 5, 1, 10), None)],
        )];
        Tester::new(RULE_NAME, json!(true), [], &fail)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn columns_count_characters_after_non_ascii_text() {
        let fail = vec![reject(
            "a { /* é */ @nest .foo & {} }",
            "a { /* é */ .foo & {} }",
            rejected_message("@nest"),
            (1, 13, 1, 18),
        )];
        Tester::new(RULE_NAME, json!(true), [], &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn deprecated_names_inside_comments_and_strings_are_ignored() {
        let pass = vec![
            "/* @document url(http://www.w3.org/); */\na { color: red; }",
            "a { content: \"@nest .foo {}\"; }",
        ];
        Tester::new(RULE_NAME, json!(true), &pass, []).test();
    }

    #[test]
    fn less_non_standard_at_rules_are_ignored() {
        let pass = vec![
            "@viewport: 100vw;\n.box { width: @viewport; }",
            "@document();",
            "@{nest} { color: red; }",
        ];
        let fail = vec![reject(
            "@viewport { width: device-width; }",
            None,
            rejected_message("@viewport"),
            (1, 1, 1, 10),
        )];
        Tester::new(RULE_NAME, json!(true), &pass, &fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn scss_interpolated_names_and_line_comments_are_ignored() {
        let pass = vec![
            "@nest-#{$var} { color: red; }",
            "// @viewport { width: 100px; }\na { color: red; }",
            "a { #{$sel} & { color: red; } }",
        ];
        let fail = vec![reject(
            "a { @nest /* comment */ .foo & {} }",
            "a { .foo & {} }",
            rejected_message("@nest"),
            (1, 5, 1, 10),
        )];
        Tester::new(RULE_NAME, json!(true), &pass, &fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
}
