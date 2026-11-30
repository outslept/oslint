//! Limits the number of type selectors in a selector (`selector-max-type`).
//!
//! # Checked Constructs
//!
//! 1. **Each complex selector in a standard style rule**: Counts all standard
//!    type selectors (`div`, `a`, `custom-element`, etc.), including those
//!    nested inside functional pseudo-classes and pseudo-elements (`:not(baz)`,
//!    `:is(div)`, `:has(> div)`, `:nth-child(2n of div)`, `::slotted(div)`).
//! 2. **Combinator and compound exemptions**: Supports `ignore: ["descendant",
//!    "child", "compounded", "next-sibling", "custom-elements"]`, including
//!    implicit descendant combinators in nested rules (`isNestedRule` and
//!    `hasImplicitDescendantCombinator`).
//! 3. **Pattern exemptions**: Supports `ignoreTypes` with string and `/regex/`
//!    matchers.
//! 4. **Non-standard exclusions**: Skips keyframe rules (`0%`, `from`, `to`,
//!    `entry 0%`), non-standard preprocessor rules, and BEM suffixes attached
//!    to a nesting selector (`&-bar`, `&__bar`) per
//!    `isStandardSyntaxTypeSelector`.

use oxc_css_parser::{
    Span,
    ast::{
        CombinatorKind, ComplexSelector, ComplexSelectorChild, CompoundSelector,
        PseudoClassSelectorArgKind as Arg, PseudoElementSelectorArgKind as ElementArg,
        QualifiedRule, SimpleSelector, TypeSelector,
    },
};

use super::selector_max_specificity::is_nested;
use crate::{context::LintContext, rules::Rule, utils::*};

/// Type alias for the [`R`] rule struct.
pub type SelectorMaxType = R;

/// Formats the diagnostic message when a selector exceeds the maximum type selector count.
#[must_use]
pub fn expected_message(selector: &str, max: u64) -> String {
    format!("Too many type selectors in \"{selector}\", maximum {max}")
}

crate::define_stx_lint! {
    /// Limits the number of type selectors in each selector.
    ///
    /// Set to a non-negative integer. `ignoreTypes` takes names or `/regex/` patterns.
    /// `ignore` takes `"descendant"`, `"child"`, `"next-sibling"`, `"compounded"`,
    /// or `"custom-elements"` to omit types in those cases. Does not fix violations.
    ///
    /// Example: `:nth-child(2n of div) {}` exceeds a maximum of `0`; `2n` itself
    /// does not count as a type selector.
    "selector-max-type", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct R {
        /// Maximum allowed type selectors per complex selector.
        max: u64,
        /// Matchers for `ignoreTypes`.
        ignore_types: Vec<OptionMatcher>,
        /// Whether `ignore: ["descendant"]` is enabled.
        ignore_descendant: bool,
        /// Whether `ignore: ["child"]` is enabled.
        ignore_child: bool,
        /// Whether `ignore: ["compounded"]` is enabled.
        ignore_compounded: bool,
        /// Whether `ignore: ["next-sibling"]` is enabled.
        ignore_next_sibling: bool,
        /// Whether `ignore: ["custom-elements"]` is enabled.
        ignore_custom_elements: bool,
    }
}

impl R {
    /// Constructs the rule from primary and optional secondary configuration.
    #[must_use]
    pub fn from_config(
        p: &serde_json::Value,
        secondary: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Option<Self> {
        Some(Self {
            max: p.as_u64()?,
            ignore_types: parse_option_matchers(secondary, "ignoreTypes"),
            ignore_descendant: secondary_has_flag(secondary, "ignore", "descendant"),
            ignore_child: secondary_has_flag(secondary, "ignore", "child"),
            ignore_compounded: secondary_has_flag(secondary, "ignore", "compounded"),
            ignore_next_sibling: secondary_has_flag(secondary, "ignore", "next-sibling"),
            ignore_custom_elements: secondary_has_flag(secondary, "ignore", "custom-elements"),
        })
    }

    /// Counts type selectors in `selector` and its functional pseudo arguments.
    fn count_types(
        &self,
        selector: &ComplexSelector<'_>,
        leading: Option<&CombinatorKind>,
        implicit_descendant: bool,
        has_nesting: &mut bool,
    ) -> usize {
        let mut direct = 0;
        let mut in_pseudos = 0;
        let mut previous = leading;
        let mut after_descendant = leading == Some(&CombinatorKind::Descendant);
        let mut after_child = leading == Some(&CombinatorKind::Child);

        for child in &selector.children {
            match child {
                ComplexSelectorChild::Combinator(combinator) => {
                    previous = Some(&combinator.kind);
                    after_descendant |= combinator.kind == CombinatorKind::Descendant;
                    after_child |= combinator.kind == CombinatorKind::Child;
                }
                ComplexSelectorChild::CompoundSelector(compound) => {
                    let ignore_tag = (self.ignore_descendant && after_descendant)
                        || (self.ignore_child && after_child)
                        || (self.ignore_next_sibling
                            && previous == Some(&CombinatorKind::NextSibling));
                    direct += self.count_tags(compound, ignore_tag);
                    in_pseudos += self.count_arguments(compound, has_nesting);
                    previous = None;
                }
            }
        }

        in_pseudos
            + if implicit_descendant && !*has_nesting {
                0
            } else {
                direct
            }
    }

    /// Counts standard type selectors directly inside `compound`.
    fn count_tags(&self, compound: &CompoundSelector<'_>, ignore_tag: bool) -> usize {
        if ignore_tag || (self.ignore_compounded && compound.children.len() > 1) {
            return 0;
        }

        compound
            .children
            .iter()
            .enumerate()
            .filter(|(idx, node)| {
                let SimpleSelector::Type(TypeSelector::TagName(tag)) = node else {
                    return false;
                };
                // Mirror `isStandardSyntaxTypeSelector`: a tag immediately following `&`
                // in the same compound selector (e.g. `&-bar`, `&__bar`) is a BEM
                // concatenation suffix, not a type selector.
                if *idx > 0 && matches!(compound.children[*idx - 1], SimpleSelector::Nesting(_)) {
                    return false;
                }
                ident_name(&tag.name.name).is_some_and(|name| {
                    !name.starts_with('%')
                        && !options_matches(&self.ignore_types, name)
                        && !(self.ignore_custom_elements && is_custom_element(name))
                })
            })
            .count()
    }

    /// Counts type selectors inside functional pseudo-class and pseudo-element arguments.
    fn count_arguments(&self, compound: &CompoundSelector<'_>, has_nesting: &mut bool) -> usize {
        compound
            .children
            .iter()
            .map(|node| match node {
                SimpleSelector::Nesting(_) => {
                    *has_nesting = true;
                    0
                }
                SimpleSelector::PseudoClass(pseudo) => {
                    match pseudo.arg.as_ref().map(|arg| &arg.kind) {
                        Some(Arg::SelectorList(list)) => list
                            .selectors
                            .iter()
                            .map(|sel| self.count_types(sel, None, false, has_nesting))
                            .sum(),
                        Some(Arg::RelativeSelectorList(list)) => list
                            .selectors
                            .iter()
                            .map(|rel| {
                                self.count_types(
                                    &rel.complex_selector,
                                    rel.combinator.as_ref().map(|c| &c.kind),
                                    false,
                                    has_nesting,
                                )
                            })
                            .sum(),
                        Some(Arg::CompoundSelectorList(list)) => list
                            .selectors
                            .iter()
                            .map(|sel| {
                                self.count_tags(sel, false) + self.count_arguments(sel, has_nesting)
                            })
                            .sum(),
                        Some(Arg::Nth(nth)) => nth
                            .matcher
                            .as_ref()
                            .and_then(|m| m.selector.as_ref())
                            .map_or(0, |list| {
                                list.selectors
                                    .iter()
                                    .map(|sel| self.count_types(sel, None, false, has_nesting))
                                    .sum()
                            }),
                        _ => 0,
                    }
                }
                SimpleSelector::PseudoElement(pseudo) => {
                    match pseudo.arg.as_ref().map(|arg| &arg.kind) {
                        Some(ElementArg::CompoundSelector(sel)) => {
                            self.count_tags(sel, false) + self.count_arguments(sel, has_nesting)
                        }
                        Some(ElementArg::CompoundSelectorList(list)) => list
                            .selectors
                            .iter()
                            .map(|sel| {
                                self.count_tags(sel, false) + self.count_arguments(sel, has_nesting)
                            })
                            .sum(),
                        _ => 0,
                    }
                }
                _ => 0,
            })
            .sum()
    }
}

impl Rule for R {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if !is_standard_syntax_rule(ctx.source, rule) || ctx.in_keyframes() {
            return;
        }

        let implicit_descendant = self.ignore_descendant && is_nested(ctx);
        for sel in &rule.selector.selectors {
            if self.count_types(sel, None, implicit_descendant, &mut false) as u64 > self.max {
                let (stripped_span, s) = strip_selector_span(ctx.source, sel.span);
                ctx.report(self.name(), stripped_span, expected_message(s, self.max));
            }
        }
    }
}

/// Computes the trimmed span and slice of a selector (`getStrippedSelectorSource`).
fn strip_selector_span(source: &str, span: Span) -> (Span, &str) {
    let raw = &source[span.start as usize..span.end as usize];
    let trimmed_start = raw.trim_start();
    let leading = raw.len() - trimmed_start.len();
    let trimmed = trimmed_start.trim_end();
    let new_start = span.start + leading as u32;
    let new_end = new_start + trimmed.len() as u32;
    (
        Span {
            start: new_start,
            end: new_end,
        },
        trimmed,
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::expected_message as expected;
    use crate::tester::{Tester, reject, reject_message, reject_warnings};

    const NAME: &str = super::R::NAME;

    #[test]
    fn sanity_checks() {
        let pass = [
            ".bar {}",
            "#foo {}",
            "[foo] {}",
            ":root { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "@import \"foo.css\";",
            ".foo { & {} }",
            ".foo { &.bar {} }",
            ".foo { &-bar {} }",
            ".foo { &__bar {} }",
            ".foo { & [class*=bar] {} }",
            ".foo { @nest & {} }",
            ".foo:nth-child(3n + 1) {}",
            ".foo:nth-child(n) {}",
            ".foo:nth-child(odd) {}",
            ".foo:nth-child(even) {}",
            ".foo:nth-child(-n) {}",
            ".foo { &:nth-child(3n + 1) {} }",
            "@keyframes spin { 0% {} }",
            "@keyframes spin { to {} from {} }",
            "@keyframes a { entry 0%, exit 48.59% {} }",
            "/* stylelint-disable-next-line selector-max-type */\na, /* stylelint-disable-next-line selector-max-type */\nb,\n/* stylelint-disable-next-line selector-max-type */\nc\n{}",
        ];
        let fail = [
            reject("foo {}", None, expected("foo", 0), (1, 1, 1, 4)),
            reject(
                ".bar > foo {}",
                None,
                expected(".bar > foo", 0),
                (1, 1, 1, 11),
            ),
            reject("foo.bar {}", None, expected("foo.bar", 0), (1, 1, 1, 8)),
            reject(
                ".foo, .bar, foo.baz {}",
                None,
                expected("foo.baz", 0),
                (1, 13, 1, 20),
            ),
            reject(".foo { div {} }", None, expected("div", 0), (1, 8, 1, 11)),
            reject(
                ".foo { .baz, div {} }",
                None,
                expected("div", 0),
                (1, 14, 1, 17),
            ),
            reject(
                "@supports (display: grid) { @media (min-width: 10rem) { div {} } }",
                None,
                expected("div", 0),
                (1, 57, 1, 60),
            ),
            reject_warnings(
                "/* a comment */\na, /* a comment */\nb,\n/* a comment */\nc\n{}",
                None,
                vec![
                    (expected("a", 0), (2, 1, 2, 2)),
                    (expected("b", 0), (3, 1, 3, 2)),
                    (expected("c", 0), (5, 1, 5, 2)),
                ],
            ),
        ];
        Tester::new(NAME, json!([0]), pass, fail).test();
    }

    #[test]
    fn standard_tests() {
        let pass = [
            "foo {}",
            "foo:hover {}",
            "foo bar {}",
            "foo, \nbar {}",
            "foo bar, \nbaz quux {}",
            "foo { bar {} }",
            "foo { bar > & {} }",
            "foo, bar { & > foo {} }",
            "@media print { foo bar {} }",
            "foo { @media print { bar {} } }",
        ];
        let fail = [
            reject(
                "foo bar baz {}",
                None,
                expected("foo bar baz", 2),
                (1, 1, 1, 12),
            ),
            reject(
                "foo, \nbar baz foo {}",
                None,
                expected("bar baz foo", 2),
                (2, 1, 2, 12),
            ),
            reject(
                "foo bar:not(baz) {}",
                None,
                expected("foo bar:not(baz)", 2),
                (1, 1, 1, 17),
            ),
            reject(
                "foo bar baz:not(quux) {}",
                None,
                expected("foo bar baz:not(quux)", 2),
                (1, 1, 1, 22),
            ),
        ];
        Tester::new(NAME, json!([2]), pass, fail).test();
    }

    #[test]
    fn ignore_descendant() {
        let pass = [
            ".foo div {}",
            "#bar div.foo {}",
            ".foo { div {} }",
            "@scope (.foo) { div {} }",
            ".foo { div, a {} }",
            ".foo { div, .bar& {} }",
        ];
        let fail = [
            reject("div {}", None, expected("div", 0), (1, 1, 1, 4)),
            reject(".foo { div& {} }", None, expected("div&", 0), (1, 8, 1, 12)),
            reject(
                ".foo { div:is(&) {} }",
                None,
                expected("div:is(&)", 0),
                (1, 8, 1, 17),
            ),
            reject(
                ".foo { & :is(div) {} }",
                None,
                expected("& :is(div)", 0),
                (1, 8, 1, 18),
            ),
            reject_warnings(
                ".foo { div&, a& {} }",
                None,
                vec![
                    (expected("div&", 0), (1, 8, 1, 12)),
                    (expected("a&", 0), (1, 14, 1, 16)),
                ],
            ),
            reject(".foo, div {}", None, expected("div", 0), (1, 7, 1, 10)),
            reject("div.foo {}", None, expected("div.foo", 0), (1, 1, 1, 8)),
            reject("div .foo {}", None, expected("div .foo", 0), (1, 1, 1, 9)),
            reject(
                ".foo > div {}",
                None,
                expected(".foo > div", 0),
                (1, 1, 1, 11),
            ),
            reject(
                ".foo + div {}",
                None,
                expected(".foo + div", 0),
                (1, 1, 1, 11),
            ),
            reject(
                ".foo ~ div {}",
                None,
                expected(".foo ~ div", 0),
                (1, 1, 1, 11),
            ),
            reject(
                "@media(min-width: 10rem) { div {} }",
                None,
                expected("div", 0),
                (1, 28, 1, 31),
            ),
            reject(
                "@include placeholder { div {} }",
                None,
                expected("div", 0),
                (1, 24, 1, 27),
            ),
        ];
        Tester::new(NAME, json!([0, { "ignore": ["descendant"] }]), pass, fail).test();
    }

    #[test]
    fn ignore_compounded() {
        let pass = [
            "div.foo {}",
            "div#foo {}",
            "div[something] {}",
            "#bar div.foo {}",
        ];
        let fail = [
            reject("div {}", None, expected("div", 0), (1, 1, 1, 4)),
            reject(".foo, div {}", None, expected("div", 0), (1, 7, 1, 10)),
            reject(".foo div {}", None, expected(".foo div", 0), (1, 1, 1, 9)),
        ];
        Tester::new(NAME, json!([0, { "ignore": ["compounded"] }]), pass, fail).test();
    }

    #[test]
    fn ignore_child() {
        let pass = [".foo > div {}", "#bar > div.foo {}", ".foo, #bar > div {}"];
        let fail = [
            reject("div {}", None, expected("div", 0), (1, 1, 1, 4)),
            reject(".foo, div {}", None, expected("div", 0), (1, 7, 1, 10)),
            reject("div.foo {}", None, expected("div.foo", 0), (1, 1, 1, 8)),
            reject(".foo div {}", None, expected(".foo div", 0), (1, 1, 1, 9)),
            reject(
                ".foo + div {}",
                None,
                expected(".foo + div", 0),
                (1, 1, 1, 11),
            ),
            reject(
                ".foo ~ div {}",
                None,
                expected(".foo ~ div", 0),
                (1, 1, 1, 11),
            ),
            reject(
                "div > foo {}",
                None,
                expected("div > foo", 0),
                (1, 1, 1, 10),
            ),
            reject("div > a {}", None, expected("div > a", 0), (1, 1, 1, 8)),
            reject(
                "div > #foo {}",
                None,
                expected("div > #foo", 0),
                (1, 1, 1, 11),
            ),
            reject(
                "div > [something] {}",
                None,
                expected("div > [something]", 0),
                (1, 1, 1, 18),
            ),
            reject("a > .foo {}", None, expected("a > .foo", 0), (1, 1, 1, 9)),
            reject(
                "#bar > div, div {}",
                None,
                expected("div", 0),
                (1, 13, 1, 16),
            ),
        ];
        Tester::new(NAME, json!([0, { "ignore": ["child"] }]), pass, fail).test();
    }

    #[test]
    fn ignore_custom_elements() {
        let pass = ["x-foo {}", ".foo x-foo {}", "custom-element::part(foo) {}"];
        let fail = [
            reject("x-Foo {}", None, expected("x-Foo", 0), (1, 1, 1, 6)),
            reject(
                "x-foo div {}",
                None,
                expected("x-foo div", 0),
                (1, 1, 1, 10),
            ),
        ];
        Tester::new(
            NAME,
            json!([0, { "ignore": ["custom-elements"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn ignore_combinations() {
        Tester::new(
            NAME,
            json!([0, { "ignore": ["compounded", "descendant"] }]),
            ["#bar div.foo {}"],
            [reject(
                "bar div.foo {}",
                None,
                expected("bar div.foo", 0),
                (1, 1, 1, 12),
            )],
        )
        .test();

        Tester::new(
            NAME,
            json!([0, { "ignore": ["child", "descendant"] }]),
            ["#bar > div foo {}"],
            [],
        )
        .test();

        Tester::new(
            NAME,
            json!([0, { "ignore": ["child", "compounded"] }]),
            ["#bar > div.foo {}"],
            [],
        )
        .test();
    }

    #[test]
    fn scss_max_0() {
        let pass = ["// Comment\n.c {}"];
        let fail = [
            reject(
                ".foo { div { @include test-mixin {} } }",
                None,
                expected("div", 0),
                (1, 8, 1, 11),
            ),
            reject(
                "@for $n from 1 through 5 { .foo-#{$n} { div { content: \"#{$n}\"; } } }",
                None,
                expected("div", 0),
                (1, 41, 1, 44),
            ),
            reject(
                ".foo { .baz, div { @include test-mixin {} } }",
                None,
                expected("div", 0),
                (1, 14, 1, 17),
            ),
            reject(
                ".foo { .baz { @include test-mixin {} .nested { div {} } } }",
                None,
                expected("div", 0),
                (1, 48, 1, 51),
            ),
            reject(
                "@include test-mixin { div {} }",
                None,
                expected("div", 0),
                (1, 23, 1, 26),
            ),
            reject(
                ".foo { @include test-mixin { div {} } }",
                None,
                expected("div", 0),
                (1, 30, 1, 33),
            ),
            reject(
                "a { @extend placeholder; }",
                None,
                expected("a", 0),
                (1, 1, 1, 2),
            ),
            reject_warnings(
                "a { &:hover { } }",
                None,
                vec![(expected("a", 0), (1, 1, 1, 2))],
            ),
        ];
        Tester::new(NAME, json!([0]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less_max_0() {
        let pass = ["// Comment\n.c {}", "foo-@{n} { content: \"\"; }"];
        let fail = [
            reject("@foo: { div {} };", None, expected("div", 0), (1, 9, 1, 12)),
            reject(
                ".for(@n: 1) when (@n <= 5) { .foo-@{n} { div { content: \"@{n}\"; } } .for (@n + 1); }",
                None,
                expected("div", 0),
                (1, 42, 1, 45),
            ),
            reject(
                "foo-@{n} { div { content: \"\"; } }",
                None,
                expected("div", 0),
                (1, 12, 1, 15),
            ),
            reject(
                "div { foo-@{n} { content: \"\"; } }",
                None,
                expected("div", 0),
                (1, 1, 1, 4),
            ),
        ];
        Tester::new(NAME, json!([0]), pass, fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn ignore_types() {
        let pass = [
            "fieldset {}",
            "my-type {}",
            "my-other-type {}",
            "my-type { --foo: 1px; }",
            "my-type { --custom-property-set: {} }",
        ];
        let fail = [
            reject("a {}", None, expected("a", 0), (1, 1, 1, 2)),
            reject(
                "not-my-type {}",
                None,
                expected("not-my-type", 0),
                (1, 1, 1, 12),
            ),
        ];
        Tester::new(
            NAME,
            json!([0, { "ignoreTypes": ["fieldset", "/^my-/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn ignore_next_sibling() {
        let pass = [
            ".foo + a {}",
            ".foo, .bar + a {}",
            ".foo + a + b {}",
            ".foo { & .bar + a {} }",
            ".foo + .baz, .bar + baz {}",
            ".foo \n+\n a {}",
        ];
        let fail = [
            reject("foo {}", None, expected("foo", 0), (1, 1, 1, 4)),
            reject("bar baz {}", None, expected("bar baz", 0), (1, 1, 1, 8)),
            reject(
                "bar + baz {}",
                None,
                expected("bar + baz", 0),
                (1, 1, 1, 10),
            ),
            reject(
                "foo + bar + baz {}",
                None,
                expected("foo + bar + baz", 0),
                (1, 1, 1, 16),
            ),
            reject("foo, .bar + baz {}", None, expected("foo", 0), (1, 1, 1, 4)),
            reject(
                ".foo + bar, baz {}",
                None,
                expected("baz", 0),
                (1, 13, 1, 16),
            ),
            reject(
                ".foo + .bar { & baz {} }",
                None,
                expected("& baz", 0),
                (1, 15, 1, 20),
            ),
            reject(
                ".foo + .bar { & .baz + .foo { & foo + bar {} } }",
                None,
                expected("& foo + bar", 0),
                (1, 31, 1, 42),
            ),
        ];
        Tester::new(NAME, json!([0, { "ignore": ["next-sibling"] }]), pass, fail).test();
    }

    #[test]
    fn ignores_anb_and_non_selector_arguments() {
        Tester::new(
            NAME,
            json!([0, {"ignore": ["custom-elements"]}]),
            [
                ":nth-child(odd) {}",
                ":nth-child(2n + 1) {}",
                "custom-element::part(foo) {}",
            ],
            [reject_message(
                ":nth-child(2n of div) {}",
                None,
                "Too many type selectors in \":nth-child(2n of div)\", maximum 0",
            )],
        )
        .test();
    }

    #[test]
    fn ignores_explicit_and_implicit_descendants() {
        Tester::new(
            NAME,
            json!([0, {"ignore": ["descendant"]}]),
            [
                ".a div {}",
                ".a { div, a {} }",
                "@scope (.a) { div {} }",
                ".a .b > div {}",
            ],
            [
                reject_message(
                    ".a > div {}",
                    None,
                    "Too many type selectors in \".a > div\", maximum 0",
                ),
                reject_message(
                    ".a { div:is(&) {} }",
                    None,
                    "Too many type selectors in \"div:is(&)\", maximum 0",
                ),
                reject_message(
                    ".a { :is(div) {} }",
                    None,
                    "Too many type selectors in \":is(div)\", maximum 0",
                ),
            ],
        )
        .test();
    }

    #[test]
    fn distinguishes_child_and_next_sibling() {
        Tester::new(
            NAME,
            json!([0, {"ignore": ["child"]}]),
            [".a > .b + div {}"],
            &[],
        )
        .test();
        Tester::new(
            NAME,
            json!([0, {"ignore": ["next-sibling"]}]),
            [".a { & .b + div {} }"],
            [reject_message(
                ".a + .b div {}",
                None,
                "Too many type selectors in \".a + .b div\", maximum 0",
            )],
        )
        .test();
    }

    #[test]
    fn ignores_compounded_types() {
        Tester::new(
            NAME,
            json!([0, {"ignore": ["compounded"]}]),
            ["a.foo {}", "div[data-foo] {}"],
            [reject_message(
                ".a div {}",
                None,
                "Too many type selectors in \".a div\", maximum 0",
            )],
        )
        .test();
    }
}
