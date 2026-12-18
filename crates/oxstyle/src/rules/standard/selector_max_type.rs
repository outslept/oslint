use crate::lint::standard::standard_selector_rule;
use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        OptionMatcher, ident_name, is_custom_element, options_matches, parse_option_matchers,
        secondary_has_flag, strip_selector_span,
    },
};
use oxc_css_parser::ast::{
    CombinatorKind, ComplexSelector, ComplexSelectorChild, CompoundSelector,
    PseudoClassSelectorArgKind as Arg, PseudoElementSelectorArgKind as ElementArg, SimpleSelector,
    TypeSelector,
};
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Limit the number of type selectors in a selector.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-max-type>
    ///
    /// ### What it does
    ///
    /// Counts the type selectors (`div`, `a`, `custom-element`) of every
    /// complex selector, including those inside functional pseudo-classes and
    /// pseudo-elements (`:not(baz)`, `:has(> div)`, `:nth-child(2n of div)`,
    /// `::slotted(div)`). The primary option is the maximum allowed count.
    /// `ignoreTypes` takes names or `/regex/` patterns. `ignore` takes
    /// `"descendant"`, `"child"`, `"compounded"`, `"next-sibling"` and
    /// `"custom-elements"`; a type selector in one of those positions is not
    /// counted. A rule nested in another rule (or in `@scope`) counts as a
    /// descendant when its selector has no `&`.
    ///
    /// ### Why is this bad?
    ///
    /// Type selectors tie styles to the markup structure, so a selector with
    /// many of them breaks as soon as the markup changes.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code with a maximum of `2`:
    ///
    /// ```css
    /// foo bar baz {}
    /// foo bar:not(baz) {}
    /// ```
    ///
    /// Examples of **correct** code with a maximum of `2`:
    ///
    /// ```css
    /// foo bar {}
    /// .foo bar baz.qux {}
    /// ```
    ///
    /// ### Known differences from stylelint
    ///
    /// Type selectors inside arguments the parser keeps as raw tokens
    /// (`:custom-fn(div)`) are not counted.
    "selector-max-type", restriction,
    short_description = "Limit the number of type selectors in a selector.";
    #[derive(Debug, Clone)]
    pub struct SelectorMaxType {
        max: u64,
        ignore_types: Vec<OptionMatcher>,
        ignore_descendant: bool,
        ignore_child: bool,
        ignore_compounded: bool,
        ignore_next_sibling: bool,
        ignore_custom_elements: bool,
    }
}

#[must_use]
pub fn expected_message(selector: &str, max: u64) -> String {
    format!("Too many type selectors in \"{selector}\", maximum {max}")
}

/// `@scope` makes the rules inside it behave like nested rules.
fn is_scope_at_rule(text: &str) -> bool {
    let Some(rest) = text.strip_prefix('@') else {
        return false;
    };
    let name_len = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .unwrap_or(rest.len());
    rest[..name_len].eq_ignore_ascii_case("scope")
}

/// Whether the rule owning the complex selector `node` sits inside another
/// rule or an `@scope` block.
fn is_nested_rule<'a>(node: &AstNode<'a>, ctx: &LintContext<'a>) -> bool {
    let mut parents = ctx
        .nodes()
        .ancestors(node.id())
        .filter(|ancestor| ancestor.id() != node.id())
        .peekable();
    // The rule's own selector list and the rule itself are not outer rules.
    if matches!(
        parents.peek().map(|ancestor| ancestor.kind()),
        Some(AstKind::SelectorList(_))
    ) {
        parents.next();
    }
    if matches!(
        parents.peek().map(|ancestor| ancestor.kind()),
        Some(AstKind::QualifiedRule(_))
    ) {
        parents.next();
    }
    parents.any(|ancestor| match ancestor.kind() {
        AstKind::QualifiedRule(_) => true,
        AstKind::AtRule(at_rule) => is_scope_at_rule(ctx.slice(at_rule.span)),
        _ => false,
    })
}

impl SelectorMaxType {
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
        for child in selector.children {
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
        // `&` anywhere in the selector (even inside `:is(&)`) cancels the
        // implicit descendant combinator, so this is decided after the walk.
        in_pseudos
            + if implicit_descendant && !*has_nesting {
                0
            } else {
                direct
            }
    }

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
                // stylelint skips a name glued to `&` (`&-bar`).
                if *idx > 0 && matches!(compound.children[*idx - 1], SimpleSelector::Nesting(_)) {
                    return false;
                }
                ident_name(&tag.name.name).is_some_and(|name| {
                    !options_matches(&self.ignore_types, name)
                        && !(self.ignore_custom_elements && is_custom_element(name))
                })
            })
            .count()
    }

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

impl CssRule for SelectorMaxType {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            max: primary?.as_u64()?,
            ignore_types: parse_option_matchers(secondary, "ignoreTypes"),
            ignore_descendant: secondary_has_flag(secondary, "ignore", "descendant"),
            ignore_child: secondary_has_flag(secondary, "ignore", "child"),
            ignore_compounded: secondary_has_flag(secondary, "ignore", "compounded"),
            ignore_next_sibling: secondary_has_flag(secondary, "ignore", "next-sibling"),
            ignore_custom_elements: secondary_has_flag(secondary, "ignore", "custom-elements"),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::ComplexSelector(selector) = node.kind() else {
            return;
        };
        if node.flags().in_keyframes() {
            return;
        }
        let Some(list) = standard_selector_rule(ctx, node) else {
            return;
        };
        // Selectors nested in functional pseudo-classes are counted as part
        // of the complex selector that contains them.
        if !list.selectors.iter().any(|own| own.span == selector.span) {
            return;
        }
        let implicit_descendant = self.ignore_descendant && is_nested_rule(node, ctx);
        let count = self.count_types(selector, None, implicit_descendant, &mut false);
        if count as u64 <= self.max {
            return;
        }
        let source = ctx.source;
        let (span, text) = strip_selector_span(source, selector.span);
        ctx.report(Self::NAME, span, expected_message(text, self.max));
    }
}

crate::impl_rule_runner!(SelectorMaxType, run = [ComplexSelector]);

#[cfg(test)]
mod tests {
    use super::expected_message as expected;
    use super::*;
    use crate::tester::{FailCase, Tester, reject, reject_message, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorMaxType::NAME;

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
        Tester::new(RULE_NAME, json!([0]), pass, fail).test();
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
        Tester::new(RULE_NAME, json!([2]), pass, fail).test();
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
        Tester::new(
            RULE_NAME,
            json!([0, { "ignore": ["descendant"] }]),
            pass,
            fail,
        )
        .test();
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
        Tester::new(
            RULE_NAME,
            json!([0, { "ignore": ["compounded"] }]),
            pass,
            fail,
        )
        .test();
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
        Tester::new(RULE_NAME, json!([0, { "ignore": ["child"] }]), pass, fail).test();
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
            RULE_NAME,
            json!([0, { "ignore": ["custom-elements"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn ignore_combinations() {
        Tester::new(
            RULE_NAME,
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
            RULE_NAME,
            json!([0, { "ignore": ["child", "descendant"] }]),
            ["#bar > div foo {}"],
            Vec::<FailCase>::new(),
        )
        .test();
        Tester::new(
            RULE_NAME,
            json!([0, { "ignore": ["child", "compounded"] }]),
            ["#bar > div.foo {}"],
            Vec::<FailCase>::new(),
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
        Tester::new(RULE_NAME, json!([0]), pass, fail)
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
        Tester::new(RULE_NAME, json!([0]), pass, fail)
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
            RULE_NAME,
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
        Tester::new(
            RULE_NAME,
            json!([0, { "ignore": ["next-sibling"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn type_selector_in_nth_child_of_is_counted() {
        Tester::new(
            RULE_NAME,
            json!([0]),
            [":nth-child(odd) {}", ":nth-child(2n + 1) {}"],
            [reject_message(
                ":nth-child(2n of div) {}",
                None,
                expected(":nth-child(2n of div)", 0),
            )],
        )
        .test();
    }

    #[test]
    fn child_and_next_sibling_are_distinct() {
        Tester::new(
            RULE_NAME,
            json!([0, { "ignore": ["child"] }]),
            [".a > .b + div {}"],
            Vec::<FailCase>::new(),
        )
        .test();
        Tester::new(
            RULE_NAME,
            json!([0, { "ignore": ["next-sibling"] }]),
            [".a { & .b + div {} }"],
            [reject_message(
                ".a + .b div {}",
                None,
                expected(".a + .b div", 0),
            )],
        )
        .test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!([0]),
            [".foo when (@mode = huge) {}"],
            [reject(
                "a.foo when (@mode = huge) {}",
                None,
                expected("a.foo", 0),
                (1, 1, 1, 6),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
