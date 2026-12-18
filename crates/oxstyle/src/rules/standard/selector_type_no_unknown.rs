use crate::context::LintContext;
use crate::lint::semantic::{AstKind, AstNode};
use crate::lint::standard::standard_selector_rule;
use crate::rules::CssRule;
use crate::utils::{
    AN_PLUS_B_NOTATION_PSEUDO_CLASSES, AN_PLUS_B_OF_S_NOTATION_PSEUDO_CLASSES, HTML_TYPE_SELECTORS,
    LINGUISTIC_PSEUDO_CLASSES, MATHML_TYPE_SELECTORS, OptionMatcher, SHADOW_TREE_PSEUDO_ELEMENTS,
    SVG_TYPE_SELECTORS, ident_name, in_set_ignore_case, is_custom_element, options_matches,
    parse_option_matchers, secondary_has_flag,
};
use oxc_css_parser::{
    Allocator, ParserBuilder, Span,
    ast::{
        ComplexSelector, ComplexSelectorChild, CompoundSelector, InterpolableIdent, NsPrefixKind,
        PseudoClassSelectorArgKind, PseudoElementSelectorArgKind, SelectorList, SimpleSelector,
        TokenSeq,
    },
};
use serde_json::Value;

const MAX_FRAGMENT_PARENS: usize = 64;

// The walker below is kept only for the `@page` branch of
// `selector_pseudo_class_no_unknown`, which still re-parses token sequences.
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
        for selector in list.selectors {
            self.complex(selector, at);
        }
    }

    fn complex<'a>(&mut self, selector: &ComplexSelector<'a>, mut at: SelectorPosition<'a>) {
        for child in selector.children {
            if let ComplexSelectorChild::CompoundSelector(compound) = child {
                self.compound(compound, &mut at);
            }
        }
    }

    fn compound<'a>(&mut self, compound: &CompoundSelector<'a>, at: &mut SelectorPosition<'a>) {
        at.has_nesting = false;
        for node in compound.children {
            (self.check)(node, *at);
            let mut inner = SelectorPosition {
                offset: at.offset,
                ..SelectorPosition::default()
            };
            match node {
                SimpleSelector::Nesting(_) => at.has_nesting = true,
                SimpleSelector::PseudoClass(pseudo) => {
                    if let InterpolableIdent::Literal(name) = &pseudo.name {
                        inner.argument_of = Some((name.name, false));
                    }
                    let Some(arg) = &pseudo.arg else { continue };
                    match &arg.kind {
                        PseudoClassSelectorArgKind::SelectorList(list) => self.list(list, inner),
                        PseudoClassSelectorArgKind::RelativeSelectorList(list) => {
                            for relative in list.selectors {
                                self.complex(&relative.complex_selector, inner);
                            }
                        }
                        PseudoClassSelectorArgKind::CompoundSelectorList(list) => {
                            for compound in list.selectors {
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
                        at.previous_element = Some(name.name);
                        inner.argument_of = Some((name.name, true));
                    } else {
                        at.previous_element = Some("");
                    }
                    let Some(arg) = &pseudo.arg else { continue };
                    match &arg.kind {
                        PseudoElementSelectorArgKind::CompoundSelector(compound) => {
                            self.compound(compound, &mut inner);
                        }
                        PseudoElementSelectorArgKind::CompoundSelectorList(list) => {
                            for compound in list.selectors {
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

// Mirrors stylelint's STARTS_A_TAG_NAME_REGEX prefilter: it also decides
// which rules are checked at all (e.g. a tag starting with a non-ASCII
// letter is never reported there).
fn may_have_type(selector: &str) -> bool {
    let bytes = selector.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_alphabetic)
        || bytes.windows(2).any(|pair| {
            pair[1].is_ascii_alphabetic()
                && !pair[0].is_ascii_alphabetic()
                && !b".#[:-".contains(&pair[0])
        })
}

crate::define_oxstyle_rule! {
    /// Disallow unknown type selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-type-no-unknown>
    ///
    /// ### What it does
    ///
    /// Reports type selectors that are not in the HTML, SVG, or MathML tag
    /// sets. SVG names are case-sensitive, HTML and MathML names are not.
    /// Keyframe selectors and arguments of `:nth-*()`, `:lang()`, `::part()`,
    /// `::highlight()` and similar functions are never treated as types.
    ///
    /// Secondary options: `ignore` (`"custom-elements"`, `"default-namespace"`),
    /// `ignoreNamespaces` and `ignoreTypes` (strings or `/regex/` patterns).
    ///
    /// ### Why is this bad?
    ///
    /// A misspelled tag name silently matches nothing.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code:
    ///
    /// ```css
    /// unknown {}
    /// ul unknown {}
    /// input:not(unknown) {}
    /// ```
    ///
    /// Examples of **correct** code:
    ///
    /// ```css
    /// a {}
    /// foreignObject {}
    /// ul > li {}
    /// ```
    ///
    /// ### Known differences from stylelint
    ///
    /// Tag selectors inside arguments the parser keeps as raw tokens (for
    /// example `:custom-fn(div)`) are not visited. The naive css-in-js
    /// `css\`...\`` form is not supported either.
    "selector-type-no-unknown", correctness, recommended = true,
    short_description = "Disallow unknown type selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorTypeNoUnknown {
        ignore_custom_elements: bool,
        ignore_default_namespace: bool,
        ignore_namespaces: Vec<OptionMatcher>,
        ignore_types: Vec<OptionMatcher>,
    }
}

pub fn rejected_message(name: &str) -> String {
    format!("Unknown type selector \"{name}\"")
}

impl CssRule for SelectorTypeNoUnknown {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            ignore_custom_elements: secondary_has_flag(secondary, "ignore", "custom-elements"),
            ignore_default_namespace: secondary_has_flag(secondary, "ignore", "default-namespace"),
            ignore_namespaces: parse_option_matchers(secondary, "ignoreNamespaces"),
            ignore_types: parse_option_matchers(secondary, "ignoreTypes"),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::SelectorList(list) = node.kind() else {
            return;
        };
        if node.flags().in_keyframes() {
            return;
        }
        let Some(own) = standard_selector_rule(ctx, node) else {
            return;
        };
        if list.span != own.span || !may_have_type(ctx.slice(list.span)) {
            return;
        }
        let source = ctx.source;

        let mut found: Vec<(Span, String)> = Vec::new();
        let nodes = ctx.nodes();
        for tag_node in nodes.descendants(node.id()) {
            let AstKind::TagNameSelector(tag) = tag_node.kind() else {
                continue;
            };
            let InterpolableIdent::Literal(ident) = &tag.name.name else {
                continue;
            };
            let name: &str = ident.name;

            let namespace = match tag
                .name
                .prefix
                .as_ref()
                .and_then(|prefix| prefix.kind.as_ref())
            {
                Some(NsPrefixKind::Universal(_)) => Some("*"),
                Some(NsPrefixKind::Ident(prefix)) => ident_name(prefix),
                None => None,
            };
            if (self.ignore_default_namespace && namespace.is_none())
                || namespace.is_some_and(|ns| options_matches(&self.ignore_namespaces, ns))
                || options_matches(&self.ignore_types, name)
                || (self.ignore_custom_elements && is_custom_element(name))
            {
                continue;
            }

            // The nearest enclosing pseudo decides whether this is an argument
            // that is not a type (`:nth-child(2n of x)`, `::highlight(x)`, ...).
            let ignored_argument = nodes
                .ancestors(tag_node.id())
                .take_while(|ancestor| ancestor.id() != node.id())
                .find_map(|ancestor| match ancestor.kind() {
                    AstKind::PseudoClassSelector(pseudo) => Some((&pseudo.name, false)),
                    AstKind::PseudoElementSelector(pseudo) => Some((&pseudo.name, true)),
                    _ => None,
                })
                .is_some_and(|(pseudo_name, element)| {
                    matches!(
                        pseudo_name,
                        InterpolableIdent::Literal(pseudo)
                            if ignores_argument_type(pseudo.span.slice(source), element)
                    )
                });
            if ignored_argument {
                continue;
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
                continue;
            }

            // stylelint reports `index + tagName.length`, where the name is
            // unescaped; map that length back onto the raw text.
            let raw = ident.span.slice(source);
            let end = if name == raw {
                ident.span.end
            } else {
                raw.char_indices()
                    .nth(name.chars().count())
                    .map_or(ident.span.end, |(offset, _)| {
                        ident.span.start + offset as u32
                    })
            };
            found.push((
                Span {
                    start: ident.span.start,
                    end,
                },
                rejected_message(name),
            ));
        }

        for (span, message) in found {
            ctx.report(Self::NAME, span, message);
        }
    }
}

crate::impl_rule_runner!(SelectorTypeNoUnknown, run = [SelectorList]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{FailCase, Tester, reject, reject_start, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorTypeNoUnknown::NAME;

    #[test]
    fn default_options() {
        Tester::new(
            RULE_NAME,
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
                "abs {}",
                ".foo /deep/ .bar {}",
                ".foo /dEeP/ .bar {}",
                ".foo /DEEP/ .bar {}",
                ".foo /for/ .bar {}",
                "/* stylelint-disable-next-line selector-type-no-unknown */\nunknown, /* stylelint-disable-next-line selector-type-no-unknown */\nunknown,\n/* stylelint-disable-next-line selector-type-no-unknown */\nunknown\n{}",
            ],
            [
                reject("unknown {}", None, rejected_message("unknown"), (1, 1, 1, 8)),
                reject("uNkNoWn {}", None, rejected_message("uNkNoWn"), (1, 1, 1, 8)),
                reject("UNKNOWN {}", None, rejected_message("UNKNOWN"), (1, 1, 1, 8)),
                reject("ul unknown {}", None, rejected_message("unknown"), (1, 4, 1, 11)),
                reject(
                    "unknown[target] {}",
                    None,
                    rejected_message("unknown"),
                    (1, 1, 1, 8),
                ),
                reject(
                    "unknown:nth-child(even) {}",
                    None,
                    rejected_message("unknown"),
                    (1, 1, 1, 8),
                ),
                reject("from {}", None, rejected_message("from"), (1, 1, 1, 5)),
                reject(
                    "@media only screen and (min-width: 35em) { unknown {} }",
                    None,
                    rejected_message("unknown"),
                    (1, 44, 1, 51),
                ),
                reject(
                    "input:not(unknown) {}",
                    None,
                    rejected_message("unknown"),
                    (1, 11, 1, 18),
                ),
                reject("x-Foo {}", None, rejected_message("x-Foo"), (1, 1, 1, 6)),
                reject("X-foo {}", None, rejected_message("X-foo"), (1, 1, 1, 6)),
                reject("X-FOO {}", None, rejected_message("X-FOO"), (1, 1, 1, 6)),
                reject_warnings(
                    "/* a comment */\nunknown, /* a comment */\nunknown,\n/* a comment */\nunknown\n{}",
                    None,
                    vec![
                        (rejected_message("unknown"), (2, 1, 2, 8)),
                        (rejected_message("unknown"), (3, 1, 3, 8)),
                        (rejected_message("unknown"), (5, 1, 5, 8)),
                    ],
                ),
            ],
        )
        .test();
    }

    #[test]
    fn scss_syntax() {
        Tester::new(
            RULE_NAME,
            json!(true),
            [".foo { &-bar {} }", "#{$variable} {}", "%foo {}"],
            Vec::<FailCase>::new(),
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn less_detached_ruleset() {
        Tester::new(
            RULE_NAME,
            json!(true),
            ["@foo: {};"],
            Vec::<FailCase>::new(),
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn less_conditional_rule_is_checked() {
        Tester::new(
            RULE_NAME,
            json!(true),
            Vec::<&str>::new(),
            [reject(
                "unknown when (@mode = huge) {}",
                None,
                rejected_message("unknown"),
                (1, 1, 1, 8),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn ignore_types() {
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreTypes": ["unknown", "/^my-/", "/^your-/i"] }]),
            [
                "unknown {}",
                "my-type {}",
                "my-other-type {}",
                "your-type {}",
                "YOUR-TYPE {}",
            ],
            [
                reject_start("tag {}", None, rejected_message("tag"), (1, 1)),
                reject_start("uNkNoWn {}", None, rejected_message("uNkNoWn"), (1, 1)),
                reject_start("UNKNOWN {}", None, rejected_message("UNKNOWN"), (1, 1)),
                reject_start("notmytype {}", None, rejected_message("notmytype"), (1, 1)),
                reject_start(
                    "notyour-type {}",
                    None,
                    rejected_message("notyour-type"),
                    (1, 1),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn ignore_types_regex() {
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreTypes": ["/^my-/"] }]),
            ["my-type {}"],
            [reject_start(
                "tag {}",
                None,
                rejected_message("tag"),
                (1, 1),
            )],
        )
        .test();
    }

    #[test]
    fn ignore_namespaces() {
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreNamespaces": ["unknown", "/^my-/"] }]),
            [
                "unknown|tag {}",
                "my-namespace|tag {}",
                "my-other-namespace|tag {}",
            ],
            [
                reject_start("tag {}", None, rejected_message("tag"), (1, 1)),
                reject_start("uNkNoWn|tag {}", None, rejected_message("tag"), (1, 9)),
                reject_start("UNKNOWN|tag {}", None, rejected_message("tag"), (1, 9)),
                reject_start("namespace|tag {}", None, rejected_message("tag"), (1, 11)),
            ],
        )
        .test();
    }

    #[test]
    fn ignore_namespaces_regex() {
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreNamespaces": ["/^my-/"] }]),
            ["my-namespace|tag {}"],
            [reject_start(
                "namespace|tag {}",
                None,
                rejected_message("tag"),
                (1, 11),
            )],
        )
        .test();
    }

    #[test]
    fn ignore_default_namespace() {
        Tester::new(
            RULE_NAME,
            json!([true, { "ignore": ["default-namespace"] }]),
            ["unknown {}", "namespaced|a {}"],
            [reject_start(
                "namespace|unknown {}",
                None,
                rejected_message("unknown"),
                (1, 11),
            )],
        )
        .test();
    }

    #[test]
    fn ignore_custom_elements() {
        Tester::new(
            RULE_NAME,
            json!([true, { "ignore": ["custom-elements"] }]),
            ["a {}", "x-foo {}", "custom-element::part(foo) {}"],
            [
                reject_start("unknown {}", None, rejected_message("unknown"), (1, 1)),
                reject_start("x-Foo {}", None, rejected_message("x-Foo"), (1, 1)),
            ],
        )
        .test();
    }

    #[test]
    fn wildcard_namespace_can_be_ignored() {
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreNamespaces": ["*"] }]),
            ["*|bare {}"],
            [reject_start(
                "ns|bare {}",
                None,
                rejected_message("bare"),
                (1, 4),
            )],
        )
        .test();
    }

    #[test]
    fn nth_child_selector_argument_is_not_a_type() {
        Tester::new(
            RULE_NAME,
            json!(true),
            ["a:nth-child(2n of mystery) {}"],
            Vec::<FailCase>::new(),
        )
        .test();
    }

    #[test]
    fn nearest_pseudo_decides_whether_an_argument_is_ignored() {
        Tester::new(
            RULE_NAME,
            json!(true),
            Vec::<&str>::new(),
            [reject(
                "a:nth-child(2n of :not(unknown)) {}",
                None,
                rejected_message("unknown"),
                (1, 24, 1, 31),
            )],
        )
        .test();
    }

    #[test]
    fn slotted_argument_is_a_type() {
        Tester::new(
            RULE_NAME,
            json!(true),
            Vec::<&str>::new(),
            [reject(
                "a::slotted(mystery) {}",
                None,
                rejected_message("mystery"),
                (1, 12, 1, 19),
            )],
        )
        .test();
    }

    #[test]
    fn svg_names_are_case_sensitive_after_a_namespace() {
        Tester::new(
            RULE_NAME,
            json!(true),
            Vec::<&str>::new(),
            [reject(
                "svg|foreignobject {}",
                None,
                rejected_message("foreignobject"),
                (1, 5, 1, 18),
            )],
        )
        .test();
    }

    #[test]
    fn unknown_custom_element_is_reported_by_default() {
        Tester::new(
            RULE_NAME,
            json!(true),
            Vec::<&str>::new(),
            [reject(
                "x-widget {}",
                None,
                rejected_message("x-widget"),
                (1, 1, 1, 9),
            )],
        )
        .test();
    }

    #[test]
    fn escaped_name_is_reported_by_unescaped_length() {
        Tester::new(
            RULE_NAME,
            json!(true),
            Vec::<&str>::new(),
            [reject(
                r"t\61 g {}",
                None,
                rejected_message("tag"),
                (1, 1, 1, 4),
            )],
        )
        .test();
    }
}
