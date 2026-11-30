//! Limits the number of compound selectors in a selector (`selector-max-compound-selectors`).
//!
//! # Checked Constructs
//!
//! 1. **Each selector in a standard style rule**: Walks all simple selectors,
//!    combinators, and nested selector containers (such as `:not(...)`,
//!    `:is(...)`, `:where(...)`, and `:has(...)`), filters out nodes matching
//!    `ignoreSelectors`, and counts the resulting compound selectors as
//!    `combinatorCount + 1` (ignoring edge and consecutive combinators).
//! 2. **Non-standard exclusions**: Ignores keyframe rules, Less detached
//!    rulesets, custom property sets, Less mixins (`.setFont(@size) {}`), and
//!    selectors containing preprocessor interpolations (`#{...}`, `@{...}`) per
//!    `isStandardSyntaxRule`.

use oxc_css_parser::{
    Span,
    ast::{
        Combinator, CombinatorKind, ComplexSelector, ComplexSelectorChild, CompoundSelector,
        PseudoClassSelectorArgKind, PseudoElementSelectorArgKind, QualifiedRule, SimpleSelector,
    },
};
use serde_json::{Map, Value};

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, has_interpolation, is_standard_syntax_selector, options_matches,
        parse_option_matchers, selector_combinators_nested,
    },
};

/// Formats the diagnostic message when a selector exceeds the maximum compound selector count.
#[must_use]
pub fn expected_message(selector: &str, max: u64) -> String {
    format!("Too many compound selectors in \"{selector}\", maximum {max}")
}

crate::define_stx_lint! {
    /// Limits the number of compound selectors in each selector.
    ///
    /// Set to a non-negative integer. Simple selectors with no intervening combinator
    /// form one compound. `ignoreSelectors` matches simple selectors by string or
    /// `/regex/` pattern before counting compounds. Selectors with interpolation
    /// are skipped. Does not fix violations.
    ///
    /// Example: `a b c {}` has three compounds and exceeds a maximum of `2`.
    "selector-max-compound-selectors", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct R {
        /// Maximum allowed compound selectors per complex selector.
        max: u64,
        /// Matchers for `ignoreSelectors`.
        ignore: Vec<OptionMatcher>,
    }
}

impl R {
    /// Constructs the rule from primary and optional secondary configuration.
    #[must_use]
    pub fn from_config(p: &Value, secondary: Option<&Map<String, Value>>) -> Option<Self> {
        Some(Self {
            max: p.as_u64()?,
            ignore: parse_option_matchers(secondary, "ignoreSelectors"),
        })
    }

    /// Counts compound selectors in `selector` after removing nodes matched by `ignoreSelectors`.
    fn count(&self, selector: &ComplexSelector<'_>, ctx: &LintContext<'_>) -> usize {
        if self.ignore.is_empty() {
            return selector_combinators_nested(ctx.slice(selector.span).trim()).len() + 1;
        }
        let mut nodes = Vec::new();
        walk_selector(selector, &mut |node| {
            if !options_matches(&self.ignore, node.value(ctx)) {
                nodes.push(matches!(node, SelectorNode::Combinator(_)));
            }
        });
        nodes
            .windows(2)
            .skip(1)
            .filter(|pair| pair[0] && !pair[1])
            .count()
            + 1
    }
}

/// AST node visited while walking a `ComplexSelector` and its nested selector lists.
pub(super) enum SelectorNode<'n, 'a> {
    /// A selector combinator (`>`, `+`, `~`, `||`, or descendant whitespace).
    Combinator(&'n Combinator),
    /// A simple selector component (type, class, ID, attribute, pseudo-class, or pseudo-element).
    Simple(&'n SimpleSelector<'a>),
    /// A nested selector container inside a functional pseudo-class or pseudo-element.
    Nested(Span),
}

impl SelectorNode<'_, '_> {
    /// Returns the string representation matched against `ignoreSelectors`
    /// (`selectorNode.value` for pseudo nodes, `selectorNode.toString()` otherwise).
    pub(super) fn value<'a>(&self, ctx: &LintContext<'a>) -> &'a str {
        match self {
            Self::Combinator(node) if node.kind == CombinatorKind::Descendant => " ",
            Self::Combinator(node) => ctx.slice(node.span),
            Self::Simple(SimpleSelector::PseudoClass(node)) => {
                ctx.slice_range(node.span.start, node.name.span().end)
            }
            Self::Simple(SimpleSelector::PseudoElement(node)) => {
                ctx.slice_range(node.span.start, node.name.span().end)
            }
            Self::Simple(node) => ctx.slice(node.span()),
            Self::Nested(span) => ctx.slice(*span),
        }
    }
}

/// Recursively walks all combinators, simple selectors, and nested selector containers in `selector`.
pub(super) fn walk_selector(
    selector: &ComplexSelector<'_>,
    visit: &mut impl FnMut(SelectorNode<'_, '_>),
) {
    for child in &selector.children {
        match child {
            ComplexSelectorChild::Combinator(node) => visit(SelectorNode::Combinator(node)),
            ComplexSelectorChild::CompoundSelector(node) => walk_compound(node, visit),
        }
    }
}

/// Walks a `CompoundSelector` and any nested selector arguments of its pseudo-classes/pseudo-elements.
fn walk_compound(compound: &CompoundSelector<'_>, visit: &mut impl FnMut(SelectorNode<'_, '_>)) {
    for node in &compound.children {
        visit(SelectorNode::Simple(node));
        let complex_list = match node {
            SimpleSelector::PseudoClass(pseudo) => match pseudo.arg.as_ref().map(|arg| &arg.kind) {
                Some(PseudoClassSelectorArgKind::SelectorList(list)) => Some(list),
                Some(PseudoClassSelectorArgKind::Nth(nth)) => {
                    nth.matcher.as_ref().and_then(|m| m.selector.as_ref())
                }
                Some(PseudoClassSelectorArgKind::RelativeSelectorList(list)) => {
                    for selector in &list.selectors {
                        visit(SelectorNode::Nested(selector.span));
                        if let Some(node) = &selector.combinator {
                            visit(SelectorNode::Combinator(node));
                        }
                        walk_selector(&selector.complex_selector, visit);
                    }
                    None
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(list) = complex_list {
            for selector in &list.selectors {
                visit(SelectorNode::Nested(selector.span));
                walk_selector(selector, visit);
            }
        }
        let compounds: &[CompoundSelector<'_>] = match node {
            SimpleSelector::PseudoClass(pseudo) => match pseudo.arg.as_ref().map(|arg| &arg.kind) {
                Some(PseudoClassSelectorArgKind::CompoundSelectorList(list)) => &list.selectors,
                _ => &[],
            },
            SimpleSelector::PseudoElement(pseudo) => match pseudo.arg.as_ref().map(|arg| &arg.kind)
            {
                Some(PseudoElementSelectorArgKind::CompoundSelector(selector)) => {
                    std::slice::from_ref(selector)
                }
                Some(PseudoElementSelectorArgKind::CompoundSelectorList(list)) => &list.selectors,
                _ => &[],
            },
            _ => &[],
        };
        for selector in compounds {
            visit(SelectorNode::Nested(selector.span));
            walk_compound(selector, visit);
        }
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

            let count = self.count(sel, ctx) as u64;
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
    fn stylelint_plain_selectors_and_combinators() {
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
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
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
        Tester::new("selector-max-compound-selectors", json!([2]), &pass, &fail).test();
    }

    #[test]
    fn stylelint_not_and_attr_selectors() {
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
            reject(
                "a b :not(d) { top: 0; }",
                None,
                expected_message("a b :not(d)", 2),
                (1, 1, 1, 12),
            ),
        ];
        Tester::new("selector-max-compound-selectors", json!([2]), &pass, &fail).test();
    }

    #[test]
    fn stylelint_nested_selectors() {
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
        Tester::new("selector-max-compound-selectors", json!([2]), &pass, &fail).test();
    }

    #[test]
    fn stylelint_scss_and_less() {
        let scss_pass = vec![
            "#hello #{$test} {}",
            ".foo { margin: { left: 5px; top: 10px; }; }",
        ];
        let scss_fail = vec![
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
        Tester::new(
            "selector-max-compound-selectors",
            json!([1]),
            &scss_pass,
            &scss_fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();

        let less_pass = vec![
            "#hello @{test} {}",
            ".setFont(@size) { font-size: @size; }",
            ".test { .setFont(12px) }",
        ];
        Tester::new(
            "selector-max-compound-selectors",
            json!([1]),
            &less_pass,
            &[],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn stylelint_ignore_selectors_and_issue_2453() {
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
        Tester::new(
            "selector-max-compound-selectors",
            json!([2, { "ignoreSelectors": ["::v-deep", "/-moz-.*/", "/-screen$/", ".ignored"] }]),
            &pass,
            &fail,
        )
        .test();

        Tester::new(
            "selector-max-compound-selectors",
            json!([3]),
            [".a { @nest .b:not(:hover, :focus) & { & .c {} } }"],
            [],
        )
        .test();
    }

    #[test]
    fn ignores_interpolation_as_compounds() {
        Tester::new(
            "selector-max-compound-selectors",
            json!([0]),
            ["a#{$selector} b {}"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
