//! Specifies a pattern for class selectors (`selector-class-pattern`).
//!
//! # Checked Constructs
//!
//! 1. **Class selectors in standard CSS rules**: Inspects every `.class`
//!    selector in standard style rules (`isStandardSyntaxRule`) and matches
//!    the class identifier (without the leading `.`) against the configured
//!    regular expression.
//! 2. **Keyframe & non-standard syntax exclusions**: Skips rules inside
//!    `@keyframes` (`isKeyframeRule`, such as `.5% {}`), SCSS/Less
//!    interpolated selectors (`#{...}`, `@{...}`), Less mixin definitions
//!    (`.mixin() {}`), and custom property sets (`--foo: {}`).

use crate::{
    context::{AstParent, LintContext},
    rules::Rule,
    utils::{PatternMatcher, SelectorItemKind, is_standard_syntax_selector, scan_selector_items},
};
use oxc_css_parser::{Span, ast::QualifiedRule};

/// Formats the diagnostic message when a class selector does not match the configured pattern.
#[must_use]
pub fn expected_message(selector: &str, pattern: &str) -> String {
    format!("Expected \"{selector}\" to match pattern \"{pattern}\"")
}

/// Strips a leading vendor prefix (e.g. `-webkit-`) from an identifier if present.
#[inline]
fn strip_vendor_prefix(s: &str) -> &str {
    if let Some(rest) = s.strip_prefix('-')
        && !rest.starts_with('-')
        && let Some(idx) = rest.find('-')
    {
        return &rest[idx + 1..];
    }
    s
}

/// Returns `true` if the current rule is a keyframe block inside `@keyframes` (`isKeyframeRule`).
#[inline]
fn is_keyframe_rule(ctx: &LintContext<'_>) -> bool {
    ctx.in_keyframes()
        || matches!(
            ctx.ancestors.last(),
            Some(AstParent::AtRule(at_rule))
                if strip_vendor_prefix(at_rule.name.name).eq_ignore_ascii_case("keyframes")
        )
}

crate::define_stx_lint! {
    /// Requires class selector names to match a regular expression.
    ///
    /// Set to a regex string such as `"^[A-Z]+$"` or `"/^[A-Z]+$/"`. Match against the
    /// class name without its leading dot. Does not fix violations.
    ///
    /// Example: `.foo {}` does not match `^[A-Z]+$`.
    "selector-class-pattern", style;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorClassPattern {
        /// Compiled regular expression matcher for class names.
        pub matcher: PatternMatcher,
    }
}

impl SelectorClassPattern {
    /// Checks all class selectors within `selector_span`.
    fn check_selector_span(&self, selector_span: Span, ctx: &mut LintContext<'_>) {
        if is_keyframe_rule(ctx) {
            return;
        }

        let selector = ctx.slice(selector_span);
        if selector.trim_end().ends_with(':') || !is_standard_syntax_selector(selector) {
            return;
        }

        for item in scan_selector_items(ctx.source, selector_span) {
            if item.kind == SelectorItemKind::Class && !self.matcher.is_match(item.name) {
                let full_class = format!(".{}", item.name);
                ctx.report(
                    self.name(),
                    item.span,
                    expected_message(&full_class, &self.matcher.raw_pattern),
                );
            }
        }
    }
}

impl Rule for SelectorClassPattern {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        self.check_selector_span(rule.selector.span, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    fn basic_az_accept() -> Vec<&'static str> {
        vec![
            "a {}",
            "#foo {}",
            "[foo='bar'] {}",
            ".FOO {}",
            "a #foo > [foo='bar'], .FOO {}",
            "a /* .foo */ {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "@keyframes a { 0%, 48.59% {} }",
            "@keyframes a { .5% {} }",
            "@keyframes a { entry 0%, exit 48.59% {} }",
            "/* stylelint-disable-next-line selector-class-pattern */\na .foo, /* stylelint-disable-next-line selector-class-pattern */\na .foo,\n/* stylelint-disable-next-line selector-class-pattern */\na .foo\n{}",
            "a {\n\t/* stylelint-disable-next-line selector-class-pattern */\n\t& .foo, /* stylelint-disable-next-line selector-class-pattern */\n\t& .foo,\n\t/* stylelint-disable-next-line selector-class-pattern */\n\t& .foo\n\t{}\n}",
        ]
    }

    #[test]
    fn stylelint_regex_and_string_configs() {
        let pass = basic_az_accept();
        let fail_regex = vec![
            reject(
                "a .foo {}",
                None,
                expected_message(".foo", "/^[A-Z]+$/"),
                (1, 3, 1, 7),
            ),
            reject(
                ".foo.BAR {}",
                None,
                expected_message(".foo", "/^[A-Z]+$/"),
                (1, 1, 1, 5),
            ),
            reject(
                "a, .foo {}",
                None,
                expected_message(".foo", "/^[A-Z]+$/"),
                (1, 4, 1, 8),
            ),
            reject(
                "a,\n\t.foo {}",
                None,
                expected_message(".foo", "/^[A-Z]+$/"),
                (2, 2, 2, 6),
            ),
            reject(
                ".ABABA > .bar {}",
                None,
                expected_message(".bar", "/^[A-Z]+$/"),
                (1, 10, 1, 14),
            ),
            reject_warnings(
                "/* a comment */\na .foo, /* a comment */\na .bar,\n/* a comment */\na .foo\n{}",
                None,
                vec![
                    (expected_message(".foo", "/^[A-Z]+$/"), (2, 3, 2, 7)),
                    (expected_message(".bar", "/^[A-Z]+$/"), (3, 3, 3, 7)),
                    (expected_message(".foo", "/^[A-Z]+$/"), (5, 3, 5, 7)),
                ],
            ),
        ];
        Tester::new(
            "selector-class-pattern",
            json!("/^[A-Z]+$/"),
            &pass,
            &fail_regex,
        )
        .test();

        let fail_string = vec![
            reject(
                "a .foo {}",
                None,
                expected_message(".foo", "^[A-Z]+$"),
                (1, 3, 1, 7),
            ),
            reject(
                ".ABABA > .bar {}",
                None,
                expected_message(".bar", "^[A-Z]+$"),
                (1, 10, 1, 14),
            ),
        ];
        Tester::new(
            "selector-class-pattern",
            json!("^[A-Z]+$"),
            &pass,
            &fail_string,
        )
        .test();
    }

    #[test]
    fn stylelint_scss_and_less() {
        Tester::new(
            "selector-class-pattern",
            json!("/^[A-Z]+$/"),
            [
                "@for $n from 1 through 5 { .A#{$n} {} }",
                "@for $n from 1 through 5 { .A { &B#{$n} {} }}",
                ".#{$a} {}",
                ".A#{$B} { &C {} &D, &E {} }",
            ],
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            "selector-class-pattern",
            json!("/^[A-Z]+$/"),
            [
                ".mixin-name() { }",
                ".A { .mixin-name; }",
                ".A { .mixin-name(@var); }",
                "#mixin-name() { }",
                ".A { #mixin-name; }",
                "#namespace { .mixin-name() {} }",
                ".A { #namespace > .mixin-name; }",
                ".A { #namespace .mixin-name; }",
                ".A { #namespace.mixin-name; }",
            ],
            &[],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn vendor_prefixed_keyframes_and_nested_pseudo_classes() {
        let pass = vec!["@-webkit-keyframes a { .5% {} }", ":is(.FOO, .BAR) {}"];
        let fail = vec![
            reject(
                ":is(.FOO, .bar) {}",
                None,
                expected_message(".bar", "/^[A-Z]+$/"),
                (1, 11, 1, 15),
            ),
            reject(
                "a:has(> .baz) {}",
                None,
                expected_message(".baz", "/^[A-Z]+$/"),
                (1, 9, 1, 13),
            ),
        ];
        Tester::new("selector-class-pattern", json!("/^[A-Z]+$/"), &pass, &fail).test();
    }
}
