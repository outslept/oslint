use crate::lint::standard::standard_selector_rule;
use serde_json::Value;

use crate::context::LintContext;
use crate::lint::semantic::{AstKind, AstNode};
use crate::rules::CssRule;

crate::define_oxstyle_rule! {
    /// Limit the number of combinators in a selector.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-max-combinators>
    ///
    /// ### What it does
    ///
    /// Counts every combinator (`>`, `+`, `~`, descendant whitespace, ...) in each
    /// complex selector of a style rule, including combinators inside functional
    /// pseudo-classes such as `:not()`, `:is()`, `:where()` and `:has()`, and reports
    /// selectors that exceed the configured maximum.
    ///
    /// ### Why is this bad?
    ///
    /// Long chains of combinators couple styles to the document structure and make
    /// selectors expensive to match and hard to read.
    ///
    /// ### Examples
    ///
    /// With a maximum of `2`, the following is reported:
    ///
    /// ```css
    /// foo bar baz quux {}
    /// ```
    ///
    /// The following is accepted:
    ///
    /// ```css
    /// foo bar:not(baz) {}
    /// ```
    "selector-max-combinators", restriction,
    short_description = "Limit the number of combinators in a selector.";
    #[derive(Debug, Clone)]
    pub struct SelectorMaxCombinators {
        max: u64,
    }
}

#[must_use]
pub fn expected_message(selector: &str, max: u64) -> String {
    format!("Too many combinators in \"{selector}\", maximum {max}")
}

impl CssRule for SelectorMaxCombinators {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        Some(Self {
            max: primary?.as_u64()?,
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::ComplexSelector(selector) = node.kind() else {
            return;
        };
        let Some(list) = standard_selector_rule(ctx, node) else {
            return;
        };
        // Nested selectors (inside `:not()` etc.) are counted by their top-level
        // selector, so only the selectors of the rule's own list are checked.
        if !list.selectors.iter().any(|own| own.span == selector.span) {
            return;
        }

        let count = {
            let nodes = ctx.nodes();
            nodes
                .descendants(node.id())
                .filter(|descendant| match descendant.kind() {
                    // A leading combinator of a relative selector is counted below.
                    AstKind::Combinator(_) => !matches!(
                        nodes.parent_kind(descendant.id()),
                        Some(AstKind::RelativeSelector(_))
                    ),
                    AstKind::RelativeSelector(relative) => relative.combinator.is_some(),
                    _ => false,
                })
                .count() as u64
        };
        if count <= self.max {
            return;
        }

        let message = expected_message(ctx.slice(selector.span), self.max);
        ctx.report(Self::NAME, selector.span, message);
    }
}

crate::impl_rule_runner!(SelectorMaxCombinators, run = [ComplexSelector]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{FailCase, Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorMaxCombinators::NAME;

    #[test]
    fn sanity_checks_max_0() {
        let pass = vec![
            "foo {}",
            ".bar {}",
            "#foo {}",
            "[foo] {}",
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
        Tester::new(RULE_NAME, json!([0]), &pass, &fail).test();
    }

    #[test]
    fn standard_max_2() {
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
        Tester::new(RULE_NAME, json!([2]), &pass, &fail).test();
    }

    #[test]
    fn combinators_inside_functional_pseudo_classes_are_counted() {
        Tester::new(
            RULE_NAME,
            json!([1]),
            ["a:not(b) {}", "a > b {}"],
            [
                reject(
                    "a:not(b c) d {}",
                    None,
                    expected_message("a:not(b c) d", 1),
                    (1, 1, 1, 13),
                ),
                reject(
                    "a:has(> b c) {}",
                    None,
                    expected_message("a:has(> b c)", 1),
                    (1, 1, 1, 13),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn nested_selector_is_reported_once() {
        Tester::new(
            RULE_NAME,
            json!([0]),
            ["a {}"],
            [reject(
                "a:is(b c) {}",
                None,
                expected_message("a:is(b c)", 0),
                (1, 1, 1, 10),
            )],
        )
        .test();
    }

    #[test]
    fn scss() {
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
        Tester::new(RULE_NAME, json!([0]), &pass, &fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less() {
        let pass = vec![
            ".for(@n: 1) when (@n <= 10) { .n-@{n} { content: %(\"n: %d\", 1 + 1); } .for(@n + 1); }",
            ".for(@n: 1) when (@n <= 10) { .n-@{n}-@{n} { content: %(\"n: %d\", 1 + 1); } .for(@n + 1); }",
            ".for(@n: 1) when (@n <= 10) { .n-@{n}n@{n} { content: %(\"n: %d\", 1 + 1); } .for(@n + 1); }",
            ".each(@vals, @n: 1) when (@n <= length(@vals)) { @val: extract(@vals, @n); .n-@{val} { content: %(\"n: %d\", 1 + 1); } .each(@vals, @n + 1); }",
            ".while(@n: 0) when (@n < 10) { .n-@{n} { content: %(\"n: %d\", 1 + 1); } .while(@n + 1) }",
        ];
        Tester::new(RULE_NAME, json!([0]), &pass, Vec::<FailCase>::new())
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!([0]),
            ["a when (@mode = huge) {}"],
            [reject(
                "a b when (@mode = huge) {}",
                None,
                expected_message("a b", 0),
                (1, 1, 1, 4),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
