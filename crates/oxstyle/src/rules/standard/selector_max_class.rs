//! Limit the number of class selectors in a selector.
use crate::context::LintContext;
use crate::lint::semantic::{AstKind, AstNode};
use crate::lint::standard::standard_selector_rule;
use crate::rules::CssRule;
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Limit the number of class selectors in a selector.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-max-class>
    ///
    /// ### What it does
    ///
    /// Counts the class selectors in each complex selector of a style rule,
    /// including the ones inside functional pseudo-classes such as `:not()`,
    /// `:is()`, `:where()` and `:has()`, and reports the selector when the count
    /// exceeds the primary option, a non-negative integer. Selectors containing
    /// preprocessor interpolation are skipped.
    ///
    /// ### Why is this bad?
    ///
    /// Selectors with many classes are tightly coupled to the markup and hard to
    /// override.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for a maximum of `2`:
    ///
    /// ```css
    /// .ab.cd.ef {}
    /// ```
    ///
    /// Examples of **correct** code for a maximum of `2`:
    ///
    /// ```css
    /// .ab.cd {}
    /// ```
    "selector-max-class", restriction,
    short_description = "Limit the number of class selectors in a selector.";
    #[derive(Debug, Clone)]
    pub struct SelectorMaxClass {
        max: u64,
    }
}

#[must_use]
pub fn expected_message(selector: &str, max: u64) -> String {
    format!("Too many class selectors in \"{selector}\", maximum {max}")
}

impl CssRule for SelectorMaxClass {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        Some(Self {
            max: primary?.as_u64()?,
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let Some(rule_list) = standard_selector_rule(ctx, node) else {
            return;
        };
        // Selectors nested in `:not()` and the like are counted as part of the
        // complex selector of the rule that contains them.
        let Some(AstKind::SelectorList(parent)) = ctx.nodes().parent_kind(node.id()) else {
            return;
        };
        if parent.span != rule_list.span {
            return;
        }
        let count = ctx
            .nodes()
            .descendants(node.id())
            .filter(|inner| matches!(inner.kind(), AstKind::ClassSelector(_)))
            .count() as u64;
        if count > self.max {
            let span = node.span();
            let selector = ctx.slice(span);
            ctx.report(Self::NAME, span, expected_message(selector, self.max));
        }
    }
}

crate::impl_rule_runner!(SelectorMaxClass, run = [ComplexSelector]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{FailCase, Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorMaxClass::NAME;

    #[test]
    fn max_0() {
        let pass = [concat!(
            "/* stylelint-disable-next-line selector-max-class */\n",
            ".foo, /* stylelint-disable-next-line selector-max-class */\n",
            ".bar,\n",
            "/* stylelint-disable-next-line selector-max-class */\n",
            ".foo\n",
            "{}"
        )];
        let fail = [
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
        Tester::new(RULE_NAME, json!([0]), pass, fail).test();
    }

    #[test]
    fn max_2() {
        let pass = [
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
        let fail = [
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
        Tester::new(RULE_NAME, json!([2]), pass, fail).test();
    }

    #[test]
    fn scss_syntax() {
        let pass = [".foo #{$test} {}", ".foo.bar #{$test} {}"];
        let fail = [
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
        Tester::new(RULE_NAME, json!([0]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less_syntax() {
        let pass = [".foo @{test} {}", ".setFont(@size) { font-size: @size; }"];
        let fail = [reject(
            ".foo { .setFont(12px) }",
            None,
            expected_message(".foo", 0),
            (1, 1, 1, 5),
        )];
        Tester::new(RULE_NAME, json!([0]), pass, fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!([1]),
            [".foo when (@mode = huge) {}"],
            [reject(
                ".foo.bar when (@mode = huge) {}",
                None,
                expected_message(".foo.bar", 1),
                (1, 1, 1, 9),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn interpolation_is_skipped() {
        Tester::new(
            RULE_NAME,
            json!([0]),
            [".foo#{$name}.bar {}"],
            Vec::<FailCase>::new(),
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
