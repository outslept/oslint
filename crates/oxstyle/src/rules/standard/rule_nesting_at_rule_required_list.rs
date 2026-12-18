//! Requires each style rule to have a matching at-rule ancestor (`rule-nesting-at-rule-required-list`).
//!
//! # Checked Constructs
//!
//! 1. **Standard CSS style rules**: Inspects every standard style rule
//!    (`QualifiedRule` and `UnknownQualifiedRule`) and verifies that at least
//!    one ancestor up to the stylesheet root is an `AtRule` whose name matches
//!    the configured patterns (`findNodeUpToRoot`).
//! 2. **Non-standard syntax exclusions (`isStandardSyntaxRule`)**: Ignores rules
//!    with non-standard preprocessor selectors such as SCSS `%placeholder`
//!    selectors, SCSS `#{...}` / Less `@{...}` interpolations, Less `.mixin()`
//!    definitions, custom property sets (`--foo: {}`), and SCSS nested
//!    properties (`font: { size: 12px; }`).

use crate::{
    context::LintContext,
    lint::semantic::AstKind,
    utils::{
        OptionMatcher, is_standard_syntax_selector, options_matches, parse_primary_option_matchers,
    },
};
use oxc_css_parser::{
    Span,
    ast::{AtRule, QualifiedRule},
};

/// Formats the diagnostic message when a rule is not nested inside a required at-rule.
#[must_use]
pub fn expected_message(patterns: &[String]) -> String {
    let joined = patterns
        .iter()
        .map(|p| format!("\"{p}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!("Expected rule to be nested in an at-rule matching pattern(s): {joined}")
}

/// Returns `true` if `at_rule` is a standard CSS at-rule rather than a Less
/// variable/detached ruleset declaration (`@name: { ... };`).
#[inline]
fn is_standard_at_rule(at_rule: &AtRule<'_>, source: &str) -> bool {
    let name_end = at_rule.name.span.end as usize;
    source.as_bytes().get(name_end) != Some(&b':')
}

crate::define_oxstyle_rule! {
    /// Require each style rule to have a matching at-rule ancestor.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/rule-nesting-at-rule-required-list>
    ///
    /// ### What it does
    ///
    /// Set the primary option to a string or an array of strings containing
    /// exact at-rule names or slash-delimited regexes, without `@`. Any ancestor
    /// can match, not just the immediate parent. With an empty list, no style
    /// rule can satisfy the requirement.
    ///
    /// With `["layer"]`, this rule passes:
    ///
    /// ```css
    /// @layer base { a { color: red; } }
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, require every rule to be inside a
    /// `layer` at-rule, as
    /// [unlayered normal declarations always beat layered ones](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/At-rules/@layer#description).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: red; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @layer {
    ///   a { color: red; }
    /// }
    /// ```
    "rule-nesting-at-rule-required-list", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct RuleNestingAtRuleRequiredList {
        /// Compiled string or regex matchers for required ancestor at-rules.
        required: Vec<OptionMatcher>,
        /// Raw pattern strings preserved for diagnostic messages.
        patterns: Vec<String>,
    }
}

impl RuleNestingAtRuleRequiredList {
    /// Creates a new rule instance from the primary configuration value.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        let patterns = match primary {
            serde_json::Value::String(s) => vec![s.clone()],
            serde_json::Value::Array(items) => items
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
            _ => Vec::new(),
        };
        Self {
            required: parse_primary_option_matchers(primary),
            patterns,
        }
    }

    /// Checks whether a standard rule with the given `selector` and `span` has a required at-rule ancestor.
    fn check_rule(
        &self,
        selector: &str,
        span: Span,
        node: &crate::lint::semantic::AstNode<'_>,
        ctx: &mut LintContext<'_>,
    ) {
        if selector.trim_end().ends_with(':') || !is_standard_syntax_selector(selector) {
            return;
        }

        let found = ctx.nodes().ancestors(node.id()).any(|ancestor| {
            matches!(
                ancestor.kind(),
                AstKind::AtRule(a)
                    if is_standard_at_rule(a, ctx.source)
                        && options_matches(&self.required, a.name.name)
            )
        });
        if found {
            return;
        }

        ctx.report(Self::NAME, span, expected_message(&self.patterns));
    }
}

impl crate::rules::CssRule for RuleNestingAtRuleRequiredList {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        Some(RuleNestingAtRuleRequiredList::from_config(primary))
    }

    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::QualifiedRule(rule) = node.kind() else {
            return;
        };
        self.check_qualified_rule(rule, node, ctx);
    }
}

crate::impl_rule_runner!(RuleNestingAtRuleRequiredList, run = [QualifiedRule]);

impl RuleNestingAtRuleRequiredList {
    fn check_qualified_rule<'a>(
        &self,
        rule: &'a QualifiedRule<'a>,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        let selector = ctx.slice(rule.selector.span);
        self.check_rule(selector, rule.span, node, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject};
    use serde_json::json;

    #[test]
    fn stylelint_default_config() {
        let pass = vec![
            "@layer { a { color: red; } }",
            "@supports (color: red) { a { color: red; } }",
            "@scope (a) { a { color: red; } }",
            "@media all {}",
            "@layer { @media all { a { color: red; } } }",
            "@font-face { font-family: \"foo\"; }",
        ];
        let fail = vec![
            reject(
                "a { color: red; }",
                None,
                expected_message(&["layer".into(), "/^s/".into()]),
                (1, 1, 1, 18),
            ),
            reject(
                "@media all { a { color: red; } }",
                None,
                expected_message(&["layer".into(), "/^s/".into()]),
                (1, 14, 1, 31),
            ),
            reject(
                "a { @layer { color: red; } }",
                None,
                expected_message(&["layer".into(), "/^s/".into()]),
                (1, 1, 1, 29),
            ),
        ];
        Tester::new(
            "rule-nesting-at-rule-required-list",
            json!(["layer", "/^s/"]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn single_string_and_regex_flags() {
        let pass = vec![
            "@layer utilities { .btn { color: red; } }",
            "@layer { .card { & > .title { color: blue; } } }",
        ];
        let fail = vec![reject(
            ".btn { color: red; }",
            None,
            expected_message(&["layer".into()]),
            (1, 1, 1, 21),
        )];
        Tester::new(
            "rule-nesting-at-rule-required-list",
            json!("layer"),
            &pass,
            &fail,
        )
        .test();

        let pass_regex = vec!["@MEDIA screen { a { color: red; } }"];
        let fail_regex = vec![reject(
            "@supports (display: grid) { a { color: red; } }",
            None,
            expected_message(&["/^media$/i".into()]),
            (1, 29, 1, 46),
        )];
        Tester::new(
            "rule-nesting-at-rule-required-list",
            json!("/^media$/i"),
            &pass_regex,
            &fail_regex,
        )
        .test();
    }

    #[test]
    fn non_standard_preprocessor_rules_ignored() {
        Tester::new(
            "rule-nesting-at-rule-required-list",
            json!(["layer"]),
            [
                "%placeholder { color: red; }",
                ".foo-#{$bar} { color: red; }",
            ],
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            "rule-nesting-at-rule-required-list",
            json!(["layer"]),
            [".mixin() { color: red; }", ".mixin-arg(@a) { color: @a; }"],
            &[reject(
                "@layer: { a { color: red; } };",
                None,
                expected_message(&["layer".into()]),
                (1, 11, 1, 28),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
