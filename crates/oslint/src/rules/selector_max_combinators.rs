//! Limits the number of combinators in a selector (`selector-max-combinators`).
//!
//! # Checked Constructs
//!
//! 1. **Each selector in a standard style rule**: Counts all combinators (`>`,
//!    `+`, `~`, descendant whitespace, etc.) within each top-level complex
//!    selector (including inside functional pseudo-classes such as `:not(...)`,
//!    `:is(...)`, `:where(...)`, and `:has(...)`).
//! 2. **Non-standard exclusions**: Ignores keyframe rules, Less detached
//!    rulesets, custom property sets, Less parametric/guarded mixins
//!    (`.for(@n: 1) when (@n <= 10) {}`), and selectors containing preprocessor
//!    interpolations (`#{...}`, `@{...}`) per `isStandardSyntaxRule`.

use oxc_css_parser::{Span, ast::QualifiedRule};

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{has_interpolation, is_standard_syntax_selector, selector_combinators_nested},
};

/// Formats the diagnostic message when a selector exceeds the maximum combinator count.
#[must_use]
pub fn expected_message(selector: &str, max: u64) -> String {
    format!("Too many combinators in \"{selector}\", maximum {max}")
}

/// Returns `true` if `selector` is a Less parametric mixin or guarded mixin definition.
fn is_less_mixin_or_guard(selector: &str) -> bool {
    let trimmed = selector.trim();
    if !(trimmed.starts_with('.') || trimmed.starts_with('#')) || !trimmed.ends_with(')') {
        return false;
    }
    trimmed.contains("when (")
        || trimmed.contains("when(")
        || trimmed.contains("(@")
        || trimmed.ends_with("()")
}

crate::define_stx_lint! {
    /// Limits the number of combinators in each selector.
    ///
    /// Set to a non-negative integer. Descendant whitespace counts as a combinator.
    /// Selectors with interpolation are skipped. Does not fix violations.
    ///
    /// Example: `a b {}` exceeds a maximum of `0`.
    "selector-max-combinators", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct R {
        /// Maximum allowed combinators per complex selector.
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
        if full_raw.trim_end().ends_with(':')
            || !is_standard_syntax_selector(full_raw)
            || is_less_mixin_or_guard(full_raw)
        {
            return;
        }

        for sel in &rule.selector.selectors {
            let raw = ctx.slice(sel.span);
            let leading_ws = raw.len() - raw.trim_start().len();
            let s = raw.trim();
            if has_interpolation(s) || is_less_mixin_or_guard(s) {
                continue;
            }

            let count = selector_combinators_nested(s).len() as u64;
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
            "foo {}",
            ".bar {}",
            "#foo {}",
            "[foo] {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "/* stylelint-disable-next-line selector-max-combinators */\na + b, /* stylelint-disable-next-line selector-max-combinators */\na + b,\n/* stylelint-disable-next-line selector-max-combinators */\na + b\n{}",
        ];
        let fail = vec![
            reject(
                "foo bar {}",
                None,
                expected_message("foo bar", 0),
                (1, 1, 1, 8),
            ),
            reject(
                "foo + bar {}",
                None,
                expected_message("foo + bar", 0),
                (1, 1, 1, 10),
            ),
            reject(
                "foo > bar {}",
                None,
                expected_message("foo > bar", 0),
                (1, 1, 1, 10),
            ),
            reject(
                "foo ~ bar {}",
                None,
                expected_message("foo ~ bar", 0),
                (1, 1, 1, 10),
            ),
            reject(
                "foo bar, .baz {}",
                None,
                expected_message("foo bar", 0),
                (1, 1, 1, 8),
            ),
            reject(
                ".foo, bar baz {}",
                None,
                expected_message("bar baz", 0),
                (1, 7, 1, 14),
            ),
            reject(
                "\t.foo,\n\tbar baz {}",
                None,
                expected_message("bar baz", 0),
                (2, 2, 2, 9),
            ),
            reject(
                "foo#bar ~ baz {}",
                None,
                expected_message("foo#bar ~ baz", 0),
                (1, 1, 1, 14),
            ),
            reject_warnings(
                "/* a comment */\na + b, /* a comment */\na + b,\n/* a comment */\na + b\n{}",
                None,
                vec![
                    (expected_message("a + b", 0), (2, 1, 2, 6)),
                    (expected_message("a + b", 0), (3, 1, 3, 6)),
                    (expected_message("a + b", 0), (5, 1, 5, 6)),
                ],
            ),
        ];
        Tester::new("selector-max-combinators", json!([0]), &pass, &fail).test();
    }

    #[test]
    fn stylelint_standard_max_2() {
        let pass = vec![
            "foo bar {}",
            "foo bar:hover {}",
            "foo bar, \nbaz quux {}",
            "foo bar:not(baz) {}",
            "foo { bar {} }",
            "foo { bar { baz {} } }",
            "foo { bar > & {} }",
            "foo, bar { & > quux {} }",
            "@media print { foo bar {} }",
            "foo { @media print { bar {} } }",
        ];
        let fail = vec![
            reject(
                "foo bar baz quux {}",
                None,
                expected_message("foo bar baz quux", 2),
                (1, 1, 1, 17),
            ),
            reject(
                "foo, \nbar baz quux bat {}",
                None,
                expected_message("bar baz quux bat", 2),
                (2, 1, 2, 17),
            ),
            reject(
                "foo bar baz quux:not(bat) {}",
                None,
                expected_message("foo bar baz quux:not(bat)", 2),
                (1, 1, 1, 26),
            ),
            reject(
                "foo { bar > & baz ~ quux {} }",
                None,
                expected_message("bar > & baz ~ quux", 2),
                (1, 7, 1, 25),
            ),
            reject(
                "foo, bar { & > baz ~ quux + bat {} }",
                None,
                expected_message("& > baz ~ quux + bat", 2),
                (1, 12, 1, 32),
            ),
        ];
        Tester::new("selector-max-combinators", json!([2]), &pass, &fail).test();
    }

    #[test]
    fn stylelint_scss() {
        let pass = vec![
            "@keyframes spin { #{50% - $n} {} }",
            "@for $n from 1 through 10 { .n-#{$n} { content: \"n: #{1 + 1}\"; } }",
            "@for $n from 1 through 10 { .n#{$n}-#{$n} { content: \"n: #{1 + 1}\"; } }",
            "@for $n from 1 through 10 { .n#{$n}n#{$n} { content: \"n: #{1 + 1}\"; } }",
            "@each $n in $vals { .n-#{$n} { content: \"n: #{1 + 1}\"; } }",
            "@while $n < 10 { .n-#{$n} { content: \"n: #{1 + 1}\"; } }",
            "div:nth-child(#{map-get($foo, bar)}) {}",
        ];
        let fail = vec![
            reject(
                "foo bar { @include test {} }",
                None,
                expected_message("foo bar", 0),
                (1, 1, 1, 8),
            ),
            reject(
                "foo + bar { @include test { .aa {} } }",
                None,
                expected_message("foo + bar", 0),
                (1, 1, 1, 10),
            ),
            reject(
                "foo > bar { @include test {} }",
                None,
                expected_message("foo > bar", 0),
                (1, 1, 1, 10),
            ),
            reject(
                "foo ~ bar { @include test {} }",
                None,
                expected_message("foo ~ bar", 0),
                (1, 1, 1, 10),
            ),
            reject(
                "foo bar, .baz { @include test {} }",
                None,
                expected_message("foo bar", 0),
                (1, 1, 1, 8),
            ),
            reject(
                ".foo, bar baz { @include test {} }",
                None,
                expected_message("bar baz", 0),
                (1, 7, 1, 14),
            ),
            reject(
                "\t.foo,\n\tbar baz { @include test {} }",
                None,
                expected_message("bar baz", 0),
                (2, 2, 2, 9),
            ),
            reject(
                "foo#bar ~ baz { @include test {} }",
                None,
                expected_message("foo#bar ~ baz", 0),
                (1, 1, 1, 14),
            ),
            reject(
                "@include test { foo bar {} }",
                None,
                expected_message("foo bar", 0),
                (1, 17, 1, 24),
            ),
        ];
        Tester::new("selector-max-combinators", json!([0]), &pass, &fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_less() {
        let pass = vec![
            ".for(@n: 1) when (@n <= 10) { .n-@{n} { content: %(\"n: %d\", 1 + 1); } .for(@n + 1); }",
            ".for(@n: 1) when (@n <= 10) { .n-@{n}-@{n} { content: %(\"n: %d\", 1 + 1); } .for(@n + 1); }",
            ".for(@n: 1) when (@n <= 10) { .n-@{n}n@{n} { content: %(\"n: %d\", 1 + 1); } .for(@n + 1); }",
            ".each(@vals, @n: 1) when (@n <= length(@vals)) { @val: extract(@vals, @n); .n-@{val} { content: %(\"n: %d\", 1 + 1); } .each(@vals, @n + 1); }",
            ".while(@n: 0) when (@n < 10) { .n-@{n} { content: %(\"n: %d\", 1 + 1); } .while(@n + 1) }",
        ];
        Tester::new("selector-max-combinators", json!([0]), &pass, &[])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn ignores_interpolation_in_functional_pseudo_classes() {
        Tester::new(
            "selector-max-combinators",
            json!([0]),
            ["a:nth-child(#{ $index > b }) {}", "a[title=\"b > c\"] {}"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
