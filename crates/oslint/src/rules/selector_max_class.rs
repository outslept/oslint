//! Limits the number of class selectors in a selector (`selector-max-class`).
//!
//! # Checked Constructs
//!
//! 1. **Each selector in a standard style rule**: Counts all `.class`
//!    selectors within each top-level complex selector (including inside
//!    functional pseudo-classes such as `:not(...)`, `:is(...)`, `:where(...)`,
//!    and `:has(...)`).
//! 2. **Non-standard exclusions**: Ignores keyframe rules, Less detached
//!    rulesets, custom property sets, Less parametric mixins
//!    (`.setFont(@size) {}`), and selectors containing preprocessor
//!    interpolations (`#{...}`, `@{...}`) per `isStandardSyntaxRule`.

use oxc_css_parser::{Span, ast::QualifiedRule};

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{count_selector_classes, has_interpolation, is_standard_syntax_selector},
};

/// Formats the diagnostic message when a selector exceeds the maximum class selector count.
#[must_use]
pub fn expected_message(selector: &str, max: u64) -> String {
    format!("Too many class selectors in \"{selector}\", maximum {max}")
}

crate::define_stx_lint! {
    /// Limits the number of class selectors in each selector.
    ///
    /// Set to a non-negative integer. Selectors containing preprocessor interpolation
    /// are skipped. Does not fix violations.
    ///
    /// Example: `.foo {}` exceeds a maximum of `0`.
    "selector-max-class", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct R {
        /// Maximum allowed class selectors per complex selector.
        max: u64,
    }
}

impl R {
    /// Constructs the rule from the primary configuration value.
    #[must_use]
    pub fn from_config(p: &serde_json::Value) -> Option<Self> {
        Some(Self { max: p.as_u64()? })
    }
}

impl Rule for R {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if ctx.in_keyframes() || ctx.less_detached_depth > 0 {
            return;
        }

        let full_raw = ctx.slice(rule.selector.span);
        if full_raw.trim_end().ends_with(':') || !is_standard_syntax_selector(full_raw) {
            return;
        }

        for sel in &rule.selector.selectors {
            let raw = ctx.slice(sel.span);
            let leading_ws = raw.len() - raw.trim_start().len();
            let s = raw.trim();
            if has_interpolation(s) {
                continue;
            }

            let count = count_selector_classes(s) as u64;
            if count > self.max {
                let span = Span {
                    start: sel.span.start + leading_ws as u32,
                    end: sel.span.start + (leading_ws + s.len()) as u32,
                };
                ctx.report(self.name(), span, expected_message(s, self.max));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::expected_message;
    use crate::tester::{Tester, reject, reject_warnings};

    #[test]
    fn stylelint_sanity_checks_max_0() {
        let pass = vec![
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "/* stylelint-disable-next-line selector-max-class */\n.foo, /* stylelint-disable-next-line selector-max-class */\n.bar,\n/* stylelint-disable-next-line selector-max-class */\n.foo\n{}",
        ];
        let fail = vec![
            reject(".foo {}", None, expected_message(".foo", 0), (1, 1, 1, 5)),
            reject_warnings(
                "/* a comment */\n.foo, /* a comment */\n.bar,\n/* a comment */\n.foo\n{}",
                None,
                vec![
                    (expected_message(".foo", 0), (2, 1, 2, 5)),
                    (expected_message(".bar", 0), (3, 1, 3, 5)),
                    (expected_message(".foo", 0), (5, 1, 5, 5)),
                ],
            ),
        ];
        Tester::new("selector-max-class", json!([0]), &pass, &fail).test();
    }

    #[test]
    fn stylelint_standard_max_2() {
        let pass = vec![
            ".ab {}",
            ".ab.cd {}",
            ".ab .cd {}",
            ".ab, \n.cd {}",
            ".ab.cd, \n.ef.gh {}",
            ".ab.cd[disabled]:hover {}",
            ".ab { .cd {} }",
            ".ab { .cd > & {} }",
            ".ab, .cd { & > .ef {} }",
            ".ab { &:hover > .ef.gh {} }",
            ".ab { @include test { .ef { &:hover .gh {} } } }",
            "@media print { .ab.cd {} }",
            ".ab { @media print { .cd {} } }",
        ];
        let fail = vec![
            reject(
                ".ab.cd.ef {}",
                None,
                expected_message(".ab.cd.ef", 2),
                (1, 1, 1, 10),
            ),
            reject(
                ":not(.ab.cd.ef) {}",
                None,
                expected_message(":not(.ab.cd.ef)", 2),
                (1, 1, 1, 16),
            ),
            reject(
                ".ab.cd :not(.ef.gh) {}",
                None,
                expected_message(".ab.cd :not(.ef.gh)", 2),
                (1, 1, 1, 20),
            ),
            reject(
                ".ab .cd .ef {}",
                None,
                expected_message(".ab .cd .ef", 2),
                (1, 1, 1, 12),
            ),
            reject(
                ".ab, \n.cd.ef.gh {}",
                None,
                expected_message(".cd.ef.gh", 2),
                (2, 1, 2, 10),
            ),
            reject(
                ".ab.cd.ef :not(.gh) {}",
                None,
                expected_message(".ab.cd.ef :not(.gh)", 2),
                (1, 1, 1, 20),
            ),
        ];
        Tester::new("selector-max-class", json!([2]), &pass, &fail).test();
    }

    #[test]
    fn stylelint_scss() {
        let pass = vec![".foo #{$test} {}", ".foo.bar #{$test} {}"];
        let fail = vec![
            reject(
                ".foo { margin: { left: 0; top: 0; }; }",
                None,
                expected_message(".foo", 0),
                (1, 1, 1, 5),
            ),
            reject(
                "@include test { .foo {} }",
                None,
                expected_message(".foo", 0),
                (1, 17, 1, 21),
            ),
        ];
        Tester::new("selector-max-class", json!([0]), &pass, &fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_less() {
        let pass = vec![".foo @{test} {}", ".setFont(@size) { font-size: @size; }"];
        let fail = vec![reject(
            ".foo { .setFont(12px) }",
            None,
            expected_message(".foo", 0),
            (1, 1, 1, 5),
        )];
        Tester::new("selector-max-class", json!([0]), &pass, &fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn ignores_preprocessor_interpolation_and_attributes() {
        Tester::new(
            "selector-max-class",
            json!([0]),
            [".foo#{$name}.bar {}", "a[title=\".foo.bar\"] {}"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new("selector-max-class", json!([0]), [".@{name}.bar {}"], [])
            .with_custom_syntax("postcss-less")
            .test();
    }
}
