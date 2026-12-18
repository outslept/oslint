use crate::lint::standard::standard_selector_rule;
use oxc_css_parser::ast::{Combinator, CombinatorKind};
use serde_json::Value;

use crate::context::LintContext;
use crate::lint::semantic::{AstKind, AstNode};
use crate::rules::CssRule;
use crate::utils::{
    OptionMatcher, is_js_whitespace, options_matches, parse_option_matchers, strip_selector_span,
};

crate::define_oxstyle_rule! {
    /// Limit the number of compound selectors in a selector.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-max-compound-selectors>
    ///
    /// ### What it does
    ///
    /// Counts the compound selectors of every complex selector in a style rule and
    /// reports selectors that exceed the configured maximum. A compound selector is a
    /// run of simple selectors with no combinator between them, so the count is the
    /// number of combinators plus one. Combinators inside functional pseudo-classes
    /// such as `:not()`, `:is()`, `:where()` and `:has()` are counted as well.
    ///
    /// The secondary option `ignoreSelectors` takes strings and `/regex/` patterns.
    /// Matching nodes are removed before counting. Pseudo-classes and pseudo-elements
    /// are matched by their name without arguments (`::v-deep`).
    ///
    /// ### Why is this bad?
    ///
    /// Long selectors couple styles to the document structure, are expensive to match
    /// and have high specificity.
    ///
    /// ### Examples
    ///
    /// With a maximum of `2`, the following is reported:
    ///
    /// ```css
    /// a b c {}
    /// a b:not(c d) {}
    /// ```
    ///
    /// The following is accepted:
    ///
    /// ```css
    /// a b {}
    /// a { b { c {} } }
    /// ```
    ///
    /// ### Known differences from stylelint
    ///
    /// Selectors inside the arguments of unknown functional pseudo-classes
    /// (`:custom-fn(a b)`) are not visible to the rule, because the parser exposes
    /// those arguments as a raw token sequence.
    "selector-max-compound-selectors", restriction,
    short_description = "Limit the number of compound selectors in a selector.";
    #[derive(Debug, Clone)]
    pub struct SelectorMaxCompoundSelectors {
        max: u64,
        ignore: Vec<OptionMatcher>,
    }
}

#[must_use]
pub fn expected_message(selector: &str, max: u64) -> String {
    format!("Too many compound selectors in \"{selector}\", maximum {max}")
}

impl CssRule for SelectorMaxCompoundSelectors {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        Some(Self {
            max: primary?.as_u64()?,
            ignore: parse_option_matchers(secondary.and_then(Value::as_object), "ignoreSelectors"),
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

        let raw = ctx.slice(list.span).trim_matches(is_js_whitespace);
        if !raw.contains(['>', '+', '~']) && !raw.contains(is_js_whitespace) {
            return;
        }

        if self.count_compounds(node, ctx) <= self.max {
            return;
        }

        let (span, text) = strip_selector_span(ctx.source, selector.span);
        let message = expected_message(text, self.max);
        ctx.report(Self::NAME, span, message);
    }
}

impl SelectorMaxCompoundSelectors {
    /// Mirrors stylelint: flatten the selector into the list of its nodes, drop the
    /// ignored ones, then count inner combinators that are not followed by another
    /// combinator.
    fn count_compounds<'a>(&self, node: &AstNode<'a>, ctx: &LintContext<'a>) -> u64 {
        let nodes = ctx.nodes();
        // One entry per surviving node; `true` marks a combinator.
        let mut flat: Vec<bool> = Vec::new();
        let mut push = |is_combinator: bool, value: &str| {
            if !options_matches(&self.ignore, value) {
                flat.push(is_combinator);
            }
        };

        for descendant in nodes.descendants(node.id()) {
            match descendant.kind() {
                AstKind::Combinator(combinator) => {
                    // The leading combinator of a relative selector is pushed with it.
                    if matches!(
                        nodes.parent_kind(descendant.id()),
                        Some(AstKind::RelativeSelector(_))
                    ) {
                        continue;
                    }
                    push(true, combinator_value(combinator, ctx));
                }
                AstKind::RelativeSelector(relative) => {
                    push(false, ctx.slice(descendant.span()));
                    if let Some(combinator) = &relative.combinator {
                        push(true, combinator_value(combinator, ctx));
                    }
                }
                AstKind::ComplexSelector(_) => {
                    // Already represented by its relative selector.
                    if matches!(
                        nodes.parent_kind(descendant.id()),
                        Some(AstKind::RelativeSelector(_))
                    ) {
                        continue;
                    }
                    push(false, ctx.slice(descendant.span()));
                }
                AstKind::TagNameSelector(_)
                | AstKind::UniversalSelector(_)
                | AstKind::IdSelector(_)
                | AstKind::ClassSelector(_)
                | AstKind::AttributeSelector(_)
                | AstKind::NestingSelector(_) => {
                    push(false, ctx.slice(descendant.span()));
                }
                AstKind::PseudoClassSelector(pseudo) => {
                    push(
                        false,
                        ctx.slice_range(pseudo.span.start, pseudo.name.span().end),
                    );
                }
                AstKind::PseudoElementSelector(pseudo) => {
                    push(
                        false,
                        ctx.slice_range(pseudo.span.start, pseudo.name.span().end),
                    );
                }
                _ => {}
            }
        }

        let last = flat.len().saturating_sub(1);
        let combinators = flat
            .iter()
            .enumerate()
            .filter(|&(i, &is_combinator)| is_combinator && i != 0 && i != last && !flat[i + 1])
            .count();
        combinators as u64 + 1
    }
}

fn combinator_value<'a>(combinator: &Combinator, ctx: &LintContext<'a>) -> &'a str {
    if combinator.kind == CombinatorKind::Descendant {
        return " ";
    }
    ctx.slice(combinator.span).trim_matches(is_js_whitespace)
}

crate::impl_rule_runner!(SelectorMaxCompoundSelectors, run = [ComplexSelector]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{FailCase, Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorMaxCompoundSelectors::NAME;

    #[test]
    fn plain_selectors_and_combinators() {
        let pass = vec![
            "a.class#id[ type = \"value\"]::before { top: 0; }",
            "a[ type = \"value\"].class[data-val] { top: 0; }",
            "a b { top: 0; }",
            " a   b { top: 0; }",
            " a>  b { top: 0; }",
            " a  >  b { top: 0; }",
            " a  >b { top: 0; }",
            "a b, a b.c { top: 0; }",
            "a { b { top: 0; }}",
            "a { top: 0; d { top: 0; }}",
            "/* stylelint-disable-next-line selector-max-compound-selectors */\na b c, /* stylelint-disable-next-line selector-max-compound-selectors */\na b c,\n/* stylelint-disable-next-line selector-max-compound-selectors */\na b c\n{}",
        ];
        let fail = vec![
            reject(
                "a b c { top: 0; }",
                None,
                expected_message("a b c", 2),
                (1, 1, 1, 6),
            ),
            reject(
                "#id > .cl + .cl2 { top: 0; }",
                None,
                expected_message("#id > .cl + .cl2", 2),
                (1, 1, 1, 17),
            ),
            reject(
                "a c, d + e h { top: 0; }",
                None,
                expected_message("d + e h", 2),
                (1, 6, 1, 13),
            ),
            reject(
                "a ~ h + d { top: 0; }",
                None,
                expected_message("a ~ h + d", 2),
                (1, 1, 1, 10),
            ),
            reject_warnings(
                "/* a comment */\na b c, /* a comment */\na b c,\n/* a comment */\na b c\n{}",
                None,
                vec![
                    (expected_message("a b c", 2), (2, 1, 2, 6)),
                    (expected_message("a b c", 2), (3, 1, 3, 6)),
                    (expected_message("a b c", 2), (5, 1, 5, 6)),
                ],
            ),
        ];
        Tester::new(RULE_NAME, json!([2]), &pass, &fail).test();
    }

    #[test]
    fn not_and_attribute_selectors() {
        let pass = vec![
            ":not( a b ) {}",
            "[type=\"text\"] {top: 1px;}",
            "a [type=\"text\"] {}",
            " [type=\"text\"]#id.classname l {}",
        ];
        let fail = vec![
            reject(
                ":not(a b c) { top: 0; }",
                None,
                expected_message(":not(a b c)", 2),
                (1, 1, 1, 12),
            ),
            reject(
                "a b:not(c d) {}",
                None,
                expected_message("a b:not(c d)", 2),
                (1, 1, 1, 13),
            ),
            reject(
                "a b > c:not( d e ) { top: 0; }",
                None,
                expected_message("a b > c:not( d e )", 2),
                (1, 1, 1, 19),
            ),
            reject(
                "a b :not(d) { top: 0; }",
                None,
                expected_message("a b :not(d)", 2),
                (1, 1, 1, 12),
            ),
        ];
        Tester::new(RULE_NAME, json!([2]), &pass, &fail).test();
    }

    #[test]
    fn leading_combinator_of_relative_selector_is_counted() {
        Tester::new(
            RULE_NAME,
            json!([2]),
            ["a:has(> b) {}"],
            [reject(
                "a:has(> b c) {}",
                None,
                expected_message("a:has(> b c)", 2),
                (1, 1, 1, 13),
            )],
        )
        .test();
    }

    #[test]
    fn nested_selectors() {
        let pass = vec![
            ".cd .de,\n.ef > b {}",
            "a { b {} }",
            "div:hover { .de {} }",
            ".ab, .cd { & > .de {} }",
            ".cd { .de > & {} }",
            ".cd { @media print { .de {} } }",
            "@media print { .cd { .de {} } }",
        ];
        let fail = vec![reject(
            ".thing div,\n.burgers .bacon a {}",
            None,
            expected_message(".burgers .bacon a", 2),
            (2, 1, 2, 18),
        )];
        Tester::new(RULE_NAME, json!([2]), &pass, &fail).test();
    }

    #[test]
    fn scss() {
        let pass = vec![
            "#hello #{$test} {}",
            ".foo { margin: { left: 5px; top: 10px; }; }",
        ];
        let fail = vec![
            reject(
                "a b { @include test {} top: 0; }",
                None,
                expected_message("a b", 1),
                (1, 1, 1, 4),
            ),
            reject(
                "#id > .cl + .cl2 { @include test {} top: 0; }",
                None,
                expected_message("#id > .cl + .cl2", 1),
                (1, 1, 1, 17),
            ),
            reject_warnings(
                "a c, d + e h { @include test{} top: 0; }",
                None,
                vec![
                    (expected_message("a c", 1), (1, 1, 1, 4)),
                    (expected_message("d + e h", 1), (1, 6, 1, 13)),
                ],
            ),
            reject(
                "a ~ h + d { @include test {} top: 0; }",
                None,
                expected_message("a ~ h + d", 1),
                (1, 1, 1, 10),
            ),
            reject(
                "@include test { a b { top: 0; } }",
                None,
                expected_message("a b", 1),
                (1, 17, 1, 20),
            ),
        ];
        Tester::new(RULE_NAME, json!([1]), &pass, &fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less() {
        let pass = vec![
            "#hello @{test} {}",
            ".setFont(@size) { font-size: @size; }",
            ".test { .setFont(12px) }",
        ];
        Tester::new(RULE_NAME, json!([1]), &pass, Vec::<FailCase>::new())
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!([1]),
            ["a when (@mode = huge) {}"],
            [reject(
                "a b when (@mode = huge) {}",
                None,
                expected_message("a b", 1),
                (1, 1, 1, 4),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn ignore_selectors() {
        let config =
            json!([2, { "ignoreSelectors": ["::v-deep", "/-moz-.*/", "/-screen$/", ".ignored"] }]);
        let pass = vec![
            ".ignored .foo .bar {}",
            ".foo ::v-deep .bar {}",
            ".foo ::v-deep > .bar {}",
            ".foo::v-deep .bar {}",
            ".foo::v-deep > .bar {}",
            ".foo > ::v-deep .bar {}",
            ".foo input::-moz-placeholder {}",
            ".foo :-webkit-full-screen a {}",
            ".foo::v-deep :-webkit-full-screen a ::-moz-placeholder {}",
            ".foo { & ::v-deep > .bar {} }",
            ".foo .bar > .ignored.ignored {}",
            ".foo .bar > .ignored .ignored {}",
            ":not(.foo > .ignored > .bar) {}",
        ];
        let fail = vec![
            reject(
                ".foo .bar ::v-deep .baz {}",
                None,
                expected_message(".foo .bar ::v-deep .baz", 2),
                (1, 1, 1, 24),
            ),
            reject(
                ".foo .bar::v-deep .baz {}",
                None,
                expected_message(".foo .bar::v-deep .baz", 2),
                (1, 1, 1, 23),
            ),
            reject(
                ".foo { & ::v-deep > .bar .baz {} }",
                None,
                expected_message("& ::v-deep > .bar .baz", 2),
                (1, 8, 1, 30),
            ),
            reject(
                ".foo .bar > .baz.ignored {}",
                None,
                expected_message(".foo .bar > .baz.ignored", 2),
                (1, 1, 1, 25),
            ),
            reject(
                ".foo .bar > .ignored.baz {}",
                None,
                expected_message(".foo .bar > .ignored.baz", 2),
                (1, 1, 1, 25),
            ),
        ];
        Tester::new(RULE_NAME, config, &pass, &fail).test();
    }

    #[test]
    fn nest_at_rule_prelude_is_not_a_rule() {
        Tester::new(
            RULE_NAME,
            json!([3]),
            [".a { @nest .b:not(:hover, :focus) & { & .c {} } }"],
            Vec::<FailCase>::new(),
        )
        .test();
    }

    #[test]
    fn max_0_skips_selectors_without_combinator_characters() {
        Tester::new(
            RULE_NAME,
            json!([0]),
            ["a {}", "a,b {}"],
            [reject(
                "a b {}",
                None,
                expected_message("a b", 0),
                (1, 1, 1, 4),
            )],
        )
        .test();
    }
}
