use oxc_css_parser::{
    Allocator, ParserBuilder, Span,
    ast::{
        ComplexSelector, ComplexSelectorChild, CompoundSelector, InterpolableIdent, NsPrefixKind,
        PseudoClassSelectorArgKind, PseudoElementSelectorArgKind, QualifiedRule, SelectorList,
        SimpleSelector, TokenSeq, TypeSelector, UnknownQualifiedRule,
    },
};
use serde_json::{Map, Value};

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        AN_PLUS_B_NOTATION_PSEUDO_CLASSES, AN_PLUS_B_OF_S_NOTATION_PSEUDO_CLASSES,
        HTML_TYPE_SELECTORS, LINGUISTIC_PSEUDO_CLASSES, MATHML_TYPE_SELECTORS, OptionMatcher,
        SHADOW_TREE_PSEUDO_ELEMENTS, SVG_TYPE_SELECTORS, ident_name, in_set_ignore_case,
        is_custom_element, is_standard_syntax_rule, options_matches, parse_option_matchers,
        secondary_has_flag,
    },
};

const NAME: &str = SelectorTypeNoUnknown::NAME;
const MAX_FRAGMENT_PARENS: usize = 64;

#[derive(Clone, Copy, Default)]
pub(super) struct SelectorPosition<'a> {
    offset: u32,
    argument_of: Option<(&'a str, bool)>,
    pub(super) previous_element: Option<&'a str>,
    pub(super) has_nesting: bool,
}

impl SelectorPosition<'_> {
    pub(super) fn span(self, start: u32, end: u32) -> Span {
        Span {
            start: self.offset + start,
            end: self.offset + end,
        }
    }
}

pub(super) fn walk_selectors(
    source: &str,
    list: &SelectorList<'_>,
    check: impl FnMut(&SimpleSelector<'_>, SelectorPosition<'_>),
) {
    SelectorWalker { source, check }.list(list, SelectorPosition::default());
}

pub(super) fn walk_selector_fragment(
    source: &str,
    tokens: &TokenSeq<'_>,
    check: impl FnMut(&SimpleSelector<'_>, SelectorPosition<'_>),
) {
    SelectorWalker { source, check }.fragment(tokens, SelectorPosition::default());
}

struct SelectorWalker<'a, F> {
    source: &'a str,
    check: F,
}

impl<F: FnMut(&SimpleSelector<'_>, SelectorPosition<'_>)> SelectorWalker<'_, F> {
    fn list(&mut self, list: &SelectorList<'_>, at: SelectorPosition<'_>) {
        for selector in &list.selectors {
            self.complex(selector, at);
        }
    }

    fn complex<'a>(&mut self, selector: &ComplexSelector<'a>, mut at: SelectorPosition<'a>) {
        for child in &selector.children {
            if let ComplexSelectorChild::CompoundSelector(compound) = child {
                self.compound(compound, &mut at);
            }
        }
    }

    fn compound<'a>(&mut self, compound: &CompoundSelector<'a>, at: &mut SelectorPosition<'a>) {
        at.has_nesting = false;
        for node in &compound.children {
            (self.check)(node, *at);
            let mut inner = SelectorPosition {
                offset: at.offset,
                ..SelectorPosition::default()
            };
            match node {
                SimpleSelector::Nesting(_) => at.has_nesting = true,
                SimpleSelector::PseudoClass(pseudo) => {
                    if let InterpolableIdent::Literal(name) = &pseudo.name {
                        inner.argument_of = Some((name.raw, false));
                    }
                    let Some(arg) = &pseudo.arg else { continue };
                    match &arg.kind {
                        PseudoClassSelectorArgKind::SelectorList(list) => self.list(list, inner),
                        PseudoClassSelectorArgKind::RelativeSelectorList(list) => {
                            for relative in &list.selectors {
                                self.complex(&relative.complex_selector, inner);
                            }
                        }
                        PseudoClassSelectorArgKind::CompoundSelectorList(list) => {
                            for compound in &list.selectors {
                                self.compound(compound, &mut inner.clone());
                            }
                        }
                        PseudoClassSelectorArgKind::Nth(nth) => {
                            if let Some(list) =
                                nth.matcher.as_ref().and_then(|m| m.selector.as_ref())
                            {
                                self.list(list, inner);
                            }
                        }
                        PseudoClassSelectorArgKind::TokenSeq(tokens) => {
                            self.fragment(tokens, inner)
                        }
                        _ => {}
                    }
                }
                SimpleSelector::PseudoElement(pseudo) => {
                    if let InterpolableIdent::Literal(name) = &pseudo.name {
                        at.previous_element = Some(name.raw);
                        inner.argument_of = Some((name.raw, true));
                    } else {
                        at.previous_element = Some("");
                    }
                    let Some(arg) = &pseudo.arg else { continue };
                    match &arg.kind {
                        PseudoElementSelectorArgKind::CompoundSelector(compound) => {
                            self.compound(compound, &mut inner);
                        }
                        PseudoElementSelectorArgKind::CompoundSelectorList(list) => {
                            for compound in &list.selectors {
                                self.compound(compound, &mut inner.clone());
                            }
                        }
                        PseudoElementSelectorArgKind::TokenSeq(tokens) => {
                            self.fragment(tokens, inner);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    fn fragment(&mut self, tokens: &TokenSeq<'_>, mut at: SelectorPosition<'_>) {
        if tokens.tokens.is_empty() {
            return;
        }
        let span = at.span(tokens.span.start, tokens.span.end);
        let Some(raw) = self.source.get(span.start as usize..span.end as usize) else {
            return;
        };
        if raw.matches('(').nth(MAX_FRAGMENT_PARENS - 1).is_some() {
            return;
        }
        let allocator = Allocator::default();
        let mut parser = ParserBuilder::new(&allocator, raw).build();
        if let Ok(list) = parser.parse::<SelectorList>() {
            at.offset = span.start;
            self.list(&list, at);
        }
    }
}

fn ignores_argument_type(name: &str, element: bool) -> bool {
    in_set_ignore_case(AN_PLUS_B_NOTATION_PSEUDO_CLASSES, name)
        || in_set_ignore_case(AN_PLUS_B_OF_S_NOTATION_PSEUDO_CLASSES, name)
        || in_set_ignore_case(LINGUISTIC_PSEUDO_CLASSES, name)
        || in_set_ignore_case(SHADOW_TREE_PSEUDO_ELEMENTS, name)
        || matches!(
            (name, element),
            (
                "highlight"
                    | "view-transition-group"
                    | "view-transition-image-pair"
                    | "view-transition-new"
                    | "view-transition-old",
                true
            ) | (
                "active-view-transition-type" | "-moz-locale-dir" | "state",
                false
            )
        )
}

fn may_have_type(selector: &str) -> bool {
    let bytes = selector.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_alphabetic)
        || bytes.windows(2).any(|pair| {
            pair[1].is_ascii_alphabetic()
                && !pair[0].is_ascii_alphabetic()
                && !b".#[:-".contains(&pair[0])
        })
}

crate::define_stx_lint! {
    /// Reports type selectors outside the known HTML, SVG, and MathML tag sets.
    ///
    /// Set to `true`. `ignore` accepts `"custom-elements"` and `"default-namespace"`.
    /// `ignoreNamespaces` and `ignoreTypes` accept strings or `/regex/` patterns.
    /// SVG names are case-sensitive; keyframe selectors are skipped. Does not fix violations.
    ///
    /// Example: `x-widget {}` is reported unless `"custom-elements"` is ignored.
    "selector-type-no-unknown", correctness, recommended = true;
    pub struct SelectorTypeNoUnknown {
        ignore_custom_elements: bool,
        ignore_default_namespace: bool,
        ignore_namespaces: Vec<OptionMatcher>,
        ignore_types: Vec<OptionMatcher>,
    }
}

impl SelectorTypeNoUnknown {
    pub fn from_secondary(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore_custom_elements: secondary_has_flag(secondary, "ignore", "custom-elements"),
            ignore_default_namespace: secondary_has_flag(secondary, "ignore", "default-namespace"),
            ignore_namespaces: parse_option_matchers(secondary, "ignoreNamespaces"),
            ignore_types: parse_option_matchers(secondary, "ignoreTypes"),
        }
    }

    fn check_selector_list_at<'a>(
        &self,
        list: &SelectorList<'_>,
        offset: u32,
        ctx: &mut LintContext<'a>,
    ) {
        let mut walker = SelectorWalker {
            source: ctx.source,
            check: |node: &SimpleSelector<'_>, at: SelectorPosition<'_>| {
                if at.has_nesting {
                    return;
                }
                let SimpleSelector::Type(TypeSelector::TagName(tag)) = node else {
                    return;
                };
                let InterpolableIdent::Literal(ident) = &tag.name.name else {
                    return;
                };
                let namespace = match tag
                    .name
                    .prefix
                    .as_ref()
                    .and_then(|prefix| prefix.kind.as_ref())
                {
                    Some(NsPrefixKind::Universal(_)) => Some("*"),
                    Some(NsPrefixKind::Ident(name)) => ident_name(name),
                    None => None,
                };
                let name = ident.name;
                if (self.ignore_default_namespace && namespace.is_none())
                    || namespace.is_some_and(|ns| options_matches(&self.ignore_namespaces, ns))
                    || options_matches(&self.ignore_types, name)
                    || (self.ignore_custom_elements && is_custom_element(name))
                    || at
                        .argument_of
                        .is_some_and(|(name, element)| ignores_argument_type(name, element))
                    || name.starts_with('%')
                    || (name.starts_with('/') && name.ends_with('/'))
                {
                    return;
                }
                let lower = name.to_lowercase();
                if HTML_TYPE_SELECTORS.contains(&lower.as_str())
                    || matches!(
                        lower.as_str(),
                        "fencedframe"
                            | "listbox"
                            | "model"
                            | "portal"
                            | "selectlist"
                            | "geolocation"
                            | "usermedia"
                            | "install"
                    )
                    || SVG_TYPE_SELECTORS.contains(&name)
                    || MATHML_TYPE_SELECTORS.contains(&lower.as_str())
                {
                    return;
                }
                let end = if name == ident.raw {
                    ident.span.end
                } else {
                    ident
                        .raw
                        .char_indices()
                        .nth(name.chars().count())
                        .map_or(ident.span.end, |(offset, _)| {
                            ident.span.start + offset as u32
                        })
                };
                ctx.report(
                    NAME,
                    at.span(ident.span.start, end),
                    format!("Unknown type selector \"{name}\""),
                );
            },
        };
        walker.list(
            list,
            SelectorPosition {
                offset,
                ..SelectorPosition::default()
            },
        );
    }
}

impl Rule for SelectorTypeNoUnknown {
    fn name(&self) -> &'static str {
        Self::NAME
    }
    fn check_stylesheet<'a>(
        &self,
        ast: &'a oxc_css_parser::ast::Stylesheet<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if !ast.statements.is_empty() {
            return;
        }
        if let Some(idx) = ctx.source.find("css`") {
            let inner_offset = idx + 4;
            let rest = &ctx.source[inner_offset..];
            if let Some(brace) = rest.find('{') {
                let inner_raw = &rest[..brace];
                if may_have_type(inner_raw) {
                    let allocator = Allocator::default();
                    let mut parser = ParserBuilder::new(&allocator, inner_raw).build();
                    if let Ok(list) = parser.parse::<SelectorList>() {
                        self.check_selector_list_at(&list, inner_offset as u32, ctx);
                    }
                }
            }
        }
    }
    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if ctx.in_keyframes()
            || !is_standard_syntax_rule(ctx.source, rule)
            || !may_have_type(ctx.slice(rule.selector.span))
        {
            return;
        }
        self.check_selector_list_at(&rule.selector, 0, ctx);
    }
    fn check_unknown_qualified_rule<'a>(
        &self,
        rule: &'a UnknownQualifiedRule<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if ctx.in_keyframes() {
            return;
        }
        let prelude_raw = ctx.slice(rule.prelude.span);
        if let Some(idx) = prelude_raw.find("css`") {
            let inner_offset = idx + 4;
            let inner_raw = &prelude_raw[inner_offset..];
            if !may_have_type(inner_raw) {
                return;
            }
            let allocator = Allocator::default();
            let mut parser = ParserBuilder::new(&allocator, inner_raw).build();
            if let Ok(list) = parser.parse::<SelectorList>() {
                self.check_selector_list_at(
                    &list,
                    rule.prelude.span.start + inner_offset as u32,
                    ctx,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::NAME;
    use crate::tester::{Tester, reject, reject_message, reject_start, reject_warnings};
    use serde_json::json;

    fn rejected(selector: &str) -> String {
        format!("Unknown type selector \"{selector}\"")
    }

    #[test]
    fn default_options() {
        Tester::new(
            NAME,
            json!(true),
            [
                "a {}",
                "input {}",
                "acronym {}",
                "HGrOuP {}",
                "iNpUt {}",
                "INPUT {}",
                "ul li {}",
                "ul > li {}",
                "ul + li {}",
                "ul ~ li {}",
                "@media only screen and (min-width: 35em) { a {} }",
                "a.class {}",
                "a#id {}",
                "a:hover {}",
                "a::before {}",
                "a[target] {}",
                ":lang(en) {}",
                "a:nth-of-type(n) {}",
                "a:nth-child(n) {}",
                "::highlight(bar) {}",
                "::view-transition-group(qux) {}",
                ":active-view-transition-type(foo) {}",
                "input:not(*) {}",
                "input:not(:checked) {}",
                "input:first-child:not(:checked) {}",
                "input:not(:nth-child(2n+1)) {}",
                ":not(::first-line) {}",
                "circle {}",
                "menuitem {}",
                "fencedframe, listbox, model, portal, selectlist, geolocation, usermedia, install {}",
                "foreignObject {}",
                "feDropShadow {}",
                "animateColor, color-profile {}",
                "@media keyframes { 0.0% {} 49.1% {} 100% {} }",
                "@media keyframes { 0%, 50.001%, 100% {} }",
                "@include keyframes(identifier) { 0% {} 100% {} }",
                "@keyframes a { entry 0%, exit 48.59% {} }",
                ":root { --foo: 1px; }",
                "html { --foo: 1px; }",
                ":root { --custom-property-set: {} }",
                "html { --custom-property-set: {} }",
                "abs {}",
                ".foo /deep/ .bar {}",
                ".foo /dEeP/ .bar {}",
                ".foo /DEEP/ .bar {}",
                ".foo /for/ .bar {}",
                "/* stylelint-disable-next-line selector-type-no-unknown */\nunknown, /* stylelint-disable-next-line selector-type-no-unknown */\nunknown,\n/* stylelint-disable-next-line selector-type-no-unknown */\nunknown\n{}",
            ],
            [
                reject("unknown {}", None, rejected("unknown"), (1, 1, 1, 8)),
                reject("uNkNoWn {}", None, rejected("uNkNoWn"), (1, 1, 1, 8)),
                reject("UNKNOWN {}", None, rejected("UNKNOWN"), (1, 1, 1, 8)),
                reject("ul unknown {}", None, rejected("unknown"), (1, 4, 1, 11)),
                reject("unknown[target] {}", None, rejected("unknown"), (1, 1, 1, 8)),
                reject(
                    "unknown:nth-child(even) {}",
                    None,
                    rejected("unknown"),
                    (1, 1, 1, 8),
                ),
                reject("from {}", None, rejected("from"), (1, 1, 1, 5)),
                reject(
                    "@media only screen and (min-width: 35em) { unknown {} }",
                    None,
                    rejected("unknown"),
                    (1, 44, 1, 51),
                ),
                reject(
                    "input:not(unknown) {}",
                    None,
                    rejected("unknown"),
                    (1, 11, 1, 18),
                ),
                reject("x-Foo {}", None, rejected("x-Foo"), (1, 1, 1, 6)),
                reject("X-foo {}", None, rejected("X-foo"), (1, 1, 1, 6)),
                reject("X-FOO {}", None, rejected("X-FOO"), (1, 1, 1, 6)),
                reject_warnings(
                                    "/* a comment */\nunknown, /* a comment */\nunknown,\n/* a comment */\nunknown\n{}",
                                    None,
                                    vec![
                                        (rejected("unknown"), (2, 1, 2, 8)),
                                        (rejected("unknown"), (3, 1, 3, 8)),
                                        (rejected("unknown"), (5, 1, 5, 8)),
                                    ],
                                ),
            ],
        )
        .test();
    }

    #[test]
    fn scss_syntax() {
        Tester::new(
            NAME,
            json!(true),
            [".foo { &-bar {} }", "#{$variable} {}", "%foo {}"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn less_syntax() {
        Tester::new(NAME, json!(true), ["@foo: {};"], [])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn ignore_types() {
        Tester::new(
            NAME,
            json!([true, { "ignoreTypes": ["unknown", "/^my-/", "/^your-/i"] }]),
            [
                "unknown {}",
                "my-type {}",
                "my-other-type {}",
                "your-type {}",
                "YOUR-TYPE {}",
            ],
            [
                reject_start("tag {}", None, rejected("tag"), (1, 1)),
                reject_start("uNkNoWn {}", None, rejected("uNkNoWn"), (1, 1)),
                reject_start("UNKNOWN {}", None, rejected("UNKNOWN"), (1, 1)),
                reject_start("notmytype {}", None, rejected("notmytype"), (1, 1)),
                reject_start("notyour-type {}", None, rejected("notyour-type"), (1, 1)),
            ],
        )
        .test();
    }

    #[test]
    fn ignore_types_regex() {
        Tester::new(
            NAME,
            json!([true, { "ignoreTypes": ["/^my-/"] }]),
            ["my-type {}"],
            [reject_start("tag {}", None, rejected("tag"), (1, 1))],
        )
        .test();
    }

    #[test]
    fn ignore_namespaces() {
        Tester::new(
            NAME,
            json!([true, { "ignoreNamespaces": ["unknown", "/^my-/"] }]),
            [
                "unknown|tag {}",
                "my-namespace|tag {}",
                "my-other-namespace|tag {}",
            ],
            [
                reject_start("tag {}", None, rejected("tag"), (1, 1)),
                reject_start("uNkNoWn|tag {}", None, rejected("tag"), (1, 9)),
                reject_start("UNKNOWN|tag {}", None, rejected("tag"), (1, 9)),
                reject_start("namespace|tag {}", None, rejected("tag"), (1, 11)),
            ],
        )
        .test();
    }

    #[test]
    fn ignore_namespaces_regex() {
        Tester::new(
            NAME,
            json!([true, { "ignoreNamespaces": ["/^my-/"] }]),
            ["my-namespace|tag {}"],
            [reject_start(
                "namespace|tag {}",
                None,
                rejected("tag"),
                (1, 11),
            )],
        )
        .test();
    }

    #[test]
    fn ignore_default_namespace() {
        Tester::new(
            NAME,
            json!([true, { "ignore": ["default-namespace"] }]),
            ["unknown {}", "namespaced|a {}"],
            [reject_start(
                "namespace|unknown {}",
                None,
                rejected("unknown"),
                (1, 11),
            )],
        )
        .test();
    }

    #[test]
    fn ignore_custom_elements() {
        Tester::new(
            NAME,
            json!([true, { "ignore": ["custom-elements"] }]),
            ["a {}", "x-foo {}", "custom-element::part(foo) {}"],
            [
                reject_start("unknown {}", None, rejected("unknown"), (1, 1)),
                reject_start("x-Foo {}", None, rejected("x-Foo"), (1, 1)),
            ],
        )
        .test();
    }

    #[test]
    fn naive_css_in_js() {
        Tester::new(
            NAME,
            json!(true),
            ["css` a {} `;"],
            [reject_message(
                "css` unknown {} `;",
                None,
                rejected("unknown"),
            )],
        )
        .with_custom_syntax("postcss-naive-css-in-js")
        .test();
    }

    #[test]
    fn known_types_and_function_arguments() {
        Tester::new(
            NAME,
            json!(true),
            [
                "acronym, HGrOuP, foreignObject, color-profile, ABS {}",
                "a:nth-child(2n of mystery)::part(panel), ::highlight(example), :state(opened) {}",
                "@keyframes fade { from {} to {} }",
            ],
            [
                reject(
                    "input:not(unknown) {}",
                    None,
                    "Unknown type selector \"unknown\"",
                    (1, 11, 1, 18),
                ),
                reject(
                    "a::slotted(mystery) {}",
                    None,
                    "Unknown type selector \"mystery\"",
                    (1, 12, 1, 19),
                ),
                reject(
                    "svg|foreignobject {}",
                    None,
                    "Unknown type selector \"foreignobject\"",
                    (1, 5, 1, 18),
                ),
                reject(
                    "x-widget {}",
                    None,
                    "Unknown type selector \"x-widget\"",
                    (1, 1, 1, 9),
                ),
                reject(
                    r"t\61 g {}",
                    None,
                    "Unknown type selector \"tag\"",
                    (1, 1, 1, 4),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn namespace_and_type_ignores() {
        Tester::new(
            NAME,
            json!([true, {
                "ignore": ["custom-elements", "default-namespace"],
                "ignoreNamespaces": ["*", "/^my-/i"],
                "ignoreTypes": ["Ignored"],
            }]),
            ["bare, |bare, *|bare, MY-ns|bare, ns|x-widget, ns|Ignored {}"],
            [
                reject(
                    "ns|x-Widget {}",
                    None,
                    "Unknown type selector \"x-Widget\"",
                    (1, 4, 1, 12),
                ),
                reject(
                    "ns|ignored {}",
                    None,
                    "Unknown type selector \"ignored\"",
                    (1, 4, 1, 11),
                ),
            ],
        )
        .test();
    }
}
