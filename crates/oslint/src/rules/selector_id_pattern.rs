//! Specifies a pattern for ID selectors (`selector-id-pattern`).
//!
//! # Checked Constructs
//!
//! 1. **ID selectors (`#id`)**: Inspects every ID selector in standard style
//!    rules (including inside functional pseudo-classes such as `:not(#foo)` or
//!    `:is(#foo, #bar)`) and matches the identifier name (without the leading
//!    `#`) against the configured pattern, while reporting `"#<name>"` in
//!    diagnostics.
//! 2. **Non-standard exclusions**: Skips keyframe blocks, Less detached
//!    rulesets, custom property sets, Less mixins (`#mixin() {}`), and
//!    selectors containing preprocessor interpolations (`#{...}`, `@{...}`) per
//!    `isStandardSyntaxRule`.

use oxc_css_parser::ast::QualifiedRule;

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{PatternMatcher, SelectorItemKind, is_standard_syntax_selector, scan_selector_items},
};

/// Formats the diagnostic message when an ID selector does not match the configured pattern.
#[must_use]
pub fn expected_message(selector: &str, pattern: &str) -> String {
    format!("Expected \"{selector}\" to match pattern \"{pattern}\"")
}

crate::define_stx_lint! {
    /// Requires ID selector names to match a regular expression.
    ///
    /// Set to a regex string, either bare or slash-delimited. Match against the ID
    /// without its leading `#`. Does not fix violations.
    ///
    /// Example: `#foo {}` matches `^[a-z]+$` but does not match `^[A-Z]+$`.
    "selector-id-pattern", style;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorIdPattern {
        /// Compiled pattern matcher for ID selector names.
        pub matcher: PatternMatcher,
    }
}

impl Rule for SelectorIdPattern {
    fn name(&self) -> &'static str {
        Self::NAME
    }
    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if ctx.in_keyframes() || ctx.less_detached_depth > 0 {
            return;
        }
        let raw_selector = ctx.slice(rule.selector.span);
        if raw_selector.trim_end().ends_with(':') || !is_standard_syntax_selector(raw_selector) {
            return;
        }
        for item in scan_selector_items(ctx.source, rule.selector.span) {
            if item.kind == SelectorItemKind::Id && !self.matcher.is_match(item.name) {
                let id_selector = format!("#{}", item.name);
                ctx.report(
                    self.name(),
                    item.span,
                    expected_message(&id_selector, &self.matcher.raw_pattern),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{SelectorIdPattern, expected_message};
    use crate::tester::{Tester, reject, reject_start, reject_warnings};

    const NAME: &str = SelectorIdPattern::NAME;

    const CSS_PASS: &[&str] = &[
        "a {}",
        ".foo {}",
        "[foo='bar'] {}",
        "#FOO {}",
        "a .foo > [foo='bar'], #FOO {}",
        "a /* #foo */ {}",
        ":root { --foo: 1px; }",
        "html { --foo: 1px; }",
        ":root { --custom-property-set: {} }",
        "html { --custom-property-set: {} }",
        "/* stylelint-disable-next-line selector-id-pattern */\na #foo, /* stylelint-disable-next-line selector-id-pattern */\na #bar,\n/* stylelint-disable-next-line selector-id-pattern */\na #foo\n{}",
    ];

    #[test]
    fn regex_config() {
        let pattern = "/^[A-Z]+$/";
        let fail = [
            reject(
                "a #foo {}",
                None,
                expected_message("#foo", pattern),
                (1, 3, 1, 7),
            ),
            reject(
                "#ABABA > #bar {}",
                None,
                expected_message("#bar", pattern),
                (1, 10, 1, 14),
            ),
            reject_warnings(
                "/* a comment */\na #foo, /* a comment */\na #bar,\n/* a comment */\na #foo\n{}",
                None,
                vec![
                    (expected_message("#foo", pattern), (2, 3, 2, 7)),
                    (expected_message("#bar", pattern), (3, 3, 3, 7)),
                    (expected_message("#foo", pattern), (5, 3, 5, 7)),
                ],
            ),
        ];
        Tester::new(NAME, json!([pattern]), CSS_PASS, fail).test();
    }

    #[test]
    fn string_config() {
        let pattern = "^[A-Z]+$";
        let fail = [
            reject_start("a #foo {}", None, expected_message("#foo", pattern), (1, 3)),
            reject_start(
                "#ABABA > #bar {}",
                None,
                expected_message("#bar", pattern),
                (1, 10),
            ),
        ];
        Tester::new(NAME, json!([pattern]), CSS_PASS, fail).test();
    }

    #[test]
    fn scss_syntax() {
        let pattern = "/^[A-Z]+$/";
        let pass = [
            "@for $n from 1 through 5 { #a#{$n} {} }",
            ".#{$a} {}",
            ".foo { .#{$a} {} }",
            "a { #ABABA {} }",
        ];
        let fail = [reject_start(
            "a { #bar {} }",
            None,
            expected_message("#bar", pattern),
            (1, 5),
        )];
        Tester::new(NAME, json!([pattern]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less_mixins_and_functional_pseudo_classes() {
        let pattern = "/^[A-Z]+$/";
        let pass = ["#mixin() {}", "#mixin(@a) {}", "a:is(#FOO, #BAR) {}"];
        let fail = [reject(
            "a:not(#bar) {}",
            None,
            expected_message("#bar", pattern),
            (1, 7, 1, 11),
        )];
        Tester::new(NAME, json!([pattern]), pass, fail)
            .with_custom_syntax("postcss-less")
            .test();
    }
}
