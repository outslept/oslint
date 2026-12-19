//! Disallow unknown pseudo-class selectors.
use super::selector_type_no_unknown::walk_selector_fragment;
use crate::context::LintContext;
use crate::lint::semantic::{AstKind, AstNode, AstNodeId};
use crate::lint::standard::standard_selector_rule;
use crate::rules::CssRule;
use crate::utils::{
    AT_RULE_PAGE_PSEUDO_CLASSES, LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, OptionMatcher, PSEUDO_CLASSES,
    PSEUDO_ELEMENTS, WEBKIT_SCROLLBAR_PSEUDO_CLASSES, WEBKIT_SCROLLBAR_PSEUDO_ELEMENTS,
    in_set_ignore_case, is_standard_syntax_at_rule, options_matches, parse_option_matchers,
    selector_pseudos, vendor_prefix,
};
use oxc_css_parser::{
    Span,
    ast::{AtRulePrelude, InterpolableIdent, PseudoElementSelector, SelectorList, SimpleSelector},
};
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Disallow unknown pseudo-class selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-pseudo-class-no-unknown>
    ///
    /// ### What it does
    ///
    /// Reports pseudo-classes that are not part of the CSS specifications, in
    /// style rule selectors and in `@page` preludes. Vendor-prefixed names are
    /// accepted in style rules, but not in `@page`. Webkit scrollbar
    /// pseudo-classes are accepted only after a webkit scrollbar pseudo-element,
    /// directly or through nesting. The `ignorePseudoClasses` secondary option
    /// takes names without the colon or `/regex/` patterns.
    ///
    /// ### Why is this bad?
    ///
    /// A misspelled or unsupported pseudo-class makes the whole selector
    /// match nothing, and the browser drops the rule silently.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code:
    ///
    /// ```css
    /// a:unknown { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code:
    ///
    /// ```css
    /// a:hover { color: pink; }
    /// ```
    ///
    /// ### Known differences from stylelint
    ///
    /// Pseudo-classes nested inside the arguments of functional pseudo-classes
    /// that the parser keeps as a raw token sequence (for example
    /// `:custom-fn(:bogus)`) are not checked, because they are not part of the
    /// AST. Consequences:
    ///
    /// - `a:custom-fn(:Unknown)` reports only `:custom-fn`, while stylelint
    ///   also reports `:Unknown`.
    /// - `a:custom-fn(:bogus)` with `ignorePseudoClasses: ["custom-fn"]`
    ///   reports nothing, while stylelint reports `:bogus`.
    ///
    /// Arguments of `:not`, `:is`, `:where`, `:has` and `:nth-child` are parsed
    /// as selectors and are checked as usual.
    "selector-pseudo-class-no-unknown", correctness, recommended = true,
    short_description = "Disallow unknown pseudo-class selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorPseudoClassNoUnknown {
        ignore: Vec<OptionMatcher>,
    }
}

pub fn rejected_message(selector: &str) -> String {
    format!("Unknown pseudo-class selector \"{selector}\"")
}

/// What the name alone says about a pseudo-class in a style rule.
enum ByName {
    Known,
    Unknown,
    /// Known only after a webkit scrollbar pseudo-element.
    ScrollbarOnly,
}

fn classify(name: &str) -> ByName {
    if vendor_prefix(name).is_some() {
        ByName::Known
    } else if in_set_ignore_case(PSEUDO_ELEMENTS, name) {
        // A pseudo-element name written with a single colon.
        ByName::Unknown
    } else if in_set_ignore_case(PSEUDO_CLASSES, name) {
        ByName::Known
    } else if in_set_ignore_case(WEBKIT_SCROLLBAR_PSEUDO_CLASSES, name) {
        ByName::ScrollbarOnly
    } else {
        ByName::Unknown
    }
}

fn is_scrollbar_element(pseudo: &PseudoElementSelector<'_>, source: &str) -> bool {
    let InterpolableIdent::Literal(name) = &pseudo.name else {
        return false;
    };
    in_set_ignore_case(WEBKIT_SCROLLBAR_PSEUDO_ELEMENTS, name.span.slice(source))
}

/// Nearest ancestor that owns a flat run of sibling simple selectors.
///
/// Nested selectors live under a functional pseudo or their own complex
/// selector, so two nodes with the same scope are siblings in the sense of
/// postcss-selector-parser, whatever wrapper nodes the parser adds.
fn selector_scope(ctx: &LintContext<'_>, id: AstNodeId) -> Option<AstNodeId> {
    ctx.nodes()
        .ancestors(id)
        .find(|ancestor| {
            matches!(
                ancestor.kind(),
                AstKind::ComplexSelector(_)
                    | AstKind::PseudoClassSelector(_)
                    | AstKind::PseudoElementSelector(_)
            )
        })
        .map(|ancestor| ancestor.id())
}

struct Preceding {
    /// `Some(is_scrollbar)` for the nearest preceding `::` pseudo-element.
    element_is_scrollbar: Option<bool>,
    /// `&` met before any combinator while looking backwards.
    nesting_in_compound: bool,
}

/// Mirrors stylelint's backwards `prev()` walk over sibling nodes.
fn preceding(ctx: &LintContext<'_>, node: &AstNode<'_>) -> Preceding {
    let mut result = Preceding {
        element_is_scrollbar: None,
        nesting_in_compound: false,
    };
    let Some(scope) = selector_scope(ctx, node.id()) else {
        return result;
    };
    let siblings: Vec<_> = ctx
        .nodes()
        .descendants(scope)
        .take_while(|candidate| candidate.id() < node.id())
        .filter(|candidate| selector_scope(ctx, candidate.id()) == Some(scope))
        .collect();
    let mut crossed_combinator = false;
    for sibling in siblings.into_iter().rev() {
        match sibling.kind() {
            AstKind::Combinator(_) => crossed_combinator = true,
            AstKind::NestingSelector(_) if !crossed_combinator => {
                result.nesting_in_compound = true;
            }
            AstKind::PseudoElementSelector(pseudo) => {
                result.element_is_scrollbar = Some(is_scrollbar_element(pseudo, ctx.source));
                break;
            }
            _ => {}
        }
    }
    result
}

/// Checks the selectors of enclosing rules, not the rule that owns the pseudo-class.
fn has_scrollbar_ancestor(
    ctx: &LintContext<'_>,
    node: &AstNode<'_>,
    own_list: &SelectorList<'_>,
) -> bool {
    ctx.nodes().ancestors(node.id()).any(|ancestor| {
        let AstKind::QualifiedRule(rule) = ancestor.kind() else {
            return false;
        };
        if rule.selector.span == own_list.span || !ctx.slice(rule.selector.span).contains("::") {
            return false;
        }
        // The selector precedes the block in pre-order, so stop at the block.
        ctx.nodes()
            .descendants(ancestor.id())
            .take_while(|inner| inner.span().start < rule.selector.span.end)
            .any(|inner| {
                matches!(
                    inner.kind(),
                    AstKind::PseudoElementSelector(pseudo)
                        if is_scrollbar_element(pseudo, ctx.source)
                )
            })
    })
}

/// Whether a pseudo-class of this kind is reported at its position.
fn is_misplaced(
    by_name: ByName,
    ctx: &LintContext<'_>,
    node: &AstNode<'_>,
    own_list: &SelectorList<'_>,
) -> bool {
    match by_name {
        ByName::Known => false,
        ByName::Unknown => true,
        ByName::ScrollbarOnly => {
            let before = preceding(ctx, node);
            let allowed = match before.element_is_scrollbar {
                Some(is_scrollbar) => is_scrollbar,
                None => before.nesting_in_compound && has_scrollbar_ancestor(ctx, node, own_list),
            };
            !allowed
        }
    }
}

impl SelectorPseudoClassNoUnknown {
    fn is_exempt(&self, name: &str) -> bool {
        name.starts_with("--")
            || name.starts_with("extend")
            || in_set_ignore_case(LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, name)
            || options_matches(&self.ignore, name)
    }

    fn check_page_name(&self, name: &str, span: Span, ctx: &mut LintContext<'_>) {
        if self.is_exempt(name) || in_set_ignore_case(AT_RULE_PAGE_PSEUDO_CLASSES, name) {
            return;
        }
        ctx.report(Self::NAME, span, rejected_message(&format!(":{name}")));
    }
}

impl CssRule for SelectorPseudoClassNoUnknown {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then(|| Self {
            ignore: parse_option_matchers(
                secondary.and_then(Value::as_object),
                "ignorePseudoClasses",
            ),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        match node.kind() {
            AstKind::PseudoClassSelector(pseudo) => {
                // Interpolated names (`:#{$x}`) are not standard syntax.
                let InterpolableIdent::Literal(ident) = &pseudo.name else {
                    return;
                };
                let name = ident.span.slice(source);
                if self.is_exempt(name) {
                    return;
                }
                let by_name = classify(name);
                if matches!(by_name, ByName::Known) {
                    return;
                }
                let Some(list) = standard_selector_rule(ctx, node) else {
                    return;
                };
                if is_misplaced(by_name, ctx, node, list) {
                    // The report covers `:` and the name, without arguments.
                    let span = Span {
                        start: pseudo.span.start,
                        end: ident.span.end,
                    };
                    ctx.report(Self::NAME, span, rejected_message(&format!(":{name}")));
                }
            }
            AstKind::AtRule(at_rule) => {
                if at_rule.name.span.slice(source) != "page"
                    || !is_standard_syntax_at_rule(ctx.source, at_rule)
                {
                    return;
                }
                match &at_rule.prelude {
                    Some(AtRulePrelude::Page(page)) => {
                        for selector in page.selectors {
                            for pseudo in selector.pseudo {
                                if let InterpolableIdent::Literal(name) = &pseudo.name
                                    && name.span.start == pseudo.span.start + 1
                                {
                                    let span = Span {
                                        start: pseudo.span.start,
                                        end: name.span.end,
                                    };
                                    self.check_page_name(name.span.slice(source), span, ctx);
                                }
                                if let Some(tokens) = &pseudo.arg
                                    && ctx.slice(tokens.span).contains(':')
                                {
                                    walk_selector_fragment(
                                        ctx.source,
                                        tokens,
                                        |inner, position| {
                                            if let SimpleSelector::PseudoClass(nested) = inner
                                                && let InterpolableIdent::Literal(name) =
                                                    &nested.name
                                            {
                                                let span =
                                                    position.span(nested.span.start, name.span.end);
                                                let raw_span =
                                                    position.span(name.span.start, name.span.end);
                                                let raw = ctx.slice(raw_span);
                                                self.check_page_name(raw, span, ctx);
                                            }
                                        },
                                    );
                                }
                            }
                        }
                    }
                    // No `Page` prelude (e.g. SCSS interpolation): scan the raw prelude.
                    _ => {
                        let start = at_rule.name.span.end;
                        let end = at_rule
                            .block
                            .as_ref()
                            .map_or(at_rule.span.end, |block| block.span.start);
                        if start >= end {
                            return;
                        }
                        let param_span = Span { start, end };
                        let raw = ctx.slice(param_span);
                        if !raw.contains(':') {
                            return;
                        }
                        for (value_start, _value_end, name_start, name_end, is_element) in
                            selector_pseudos(raw)
                        {
                            if is_element {
                                continue;
                            }
                            let span = Span {
                                start: param_span.start + value_start as u32,
                                end: param_span.start + name_end as u32,
                            };
                            self.check_page_name(&raw[name_start..name_end], span, ctx);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

crate::impl_rule_runner!(
    SelectorPseudoClassNoUnknown,
    run = [PseudoClassSelector, AtRule]
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{FailCase, Tester, reject, reject_start, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorPseudoClassNoUnknown::NAME;

    fn rejected(selector: &str) -> String {
        rejected_message(selector)
    }

    #[test]
    fn default_config() {
        let pass = [
            "a:hover { }",
            "a:Hover { }",
            "a:hOvEr { }",
            "a:HOVER { }",
            "a:focus-visible { }",
            "a:before { }",
            "a::before { }",
            ":modal { }",
            ":has-slotted { }",
            "input:not([type='submit']) { }",
            ":matches(section, article, aside, nav) h1 { }",
            "a:has(> img) { }",
            "section:has(h1, h2, h3, h4, h5, h6) { }",
            ":root { }",
            "p:has(img):not(:has(:not(img))) { }",
            "div.sidebar:has(*:nth-child(5)):not(:has(*:nth-child(6))) { }",
            "div :nth-child(2 of .widget) { }",
            "a:hover::before { }",
            "a:-moz-placeholder { }",
            "a,\nb > .foo:hover { }",
            ":--heading { }",
            ":heading, :heading(1, 4), :heading(odd) { }",
            "::-webkit-scrollbar-thumb:window-inactive { }",
            "::selection:window-inactive { }",
            "@page :first {}",
            "@page :blank:left {}",
            "@page foo:left {}",
            "@page bar:verso {}",
            "@page :recto {}",
            "@page :nth(2n) {}",
            "body:not(div):not(span) {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "::-webkit-scrollbar-button:horizontal:decrement {}",
            ".test::-webkit-scrollbar-button:horizontal:decrement {}",
            "::-webkit-scrollbar { &:horizontal {} }",
            "::-webkit-scrollbar { & { &:horizontal {} } }",
            "::-webkit-scrollbar-button { &:horizontal:decrement {} }",
            "::-webkit-scrollbar-button { &:horizontal { &:decrement {} } }",
            "::-webkit-scrollbar { @media all { &:horizontal {} } }",
            "a:defined { }",
            "*:is(*) { }",
            ":popover-open {}",
            ":open {}",
            ":user-error {}",
            ":active-view-transition, :active-view-transition-type() {}",
            ":seeking, :stalled, :buffering, :volume-locked, :muted {}",
            ":checked, :unchecked, :indeterminate {}",
            "meter:low-value, meter:suboptimal-value {}",
            concat!(
                "/* stylelint-disable-next-line selector-pseudo-class-no-unknown */\n",
                ":unknown, /* stylelint-disable-next-line selector-pseudo-class-no-unknown */\n",
                ":unknown,\n",
                "/* stylelint-disable-next-line selector-pseudo-class-no-unknown */\n",
                ":unknown\n",
                "{}"
            ),
        ];
        let fail = [
            reject("a:unknown { }", None, rejected(":unknown"), (1, 2, 1, 10)),
            reject("a:Unknown { }", None, rejected(":Unknown"), (1, 2, 1, 10)),
            reject("a:uNkNoWn { }", None, rejected(":uNkNoWn"), (1, 2, 1, 10)),
            reject("a:UNKNOWN { }", None, rejected(":UNKNOWN"), (1, 2, 1, 10)),
            reject(
                "a:pseudo-class { }",
                None,
                rejected(":pseudo-class"),
                (1, 2, 1, 15),
            ),
            reject(
                "body:not(div):noot(span) {}",
                None,
                rejected(":noot"),
                (1, 14, 1, 19),
            ),
            reject(
                "a:unknown::before { }",
                None,
                rejected(":unknown"),
                (1, 2, 1, 10),
            ),
            reject(
                "a,\nb > .foo:error { }",
                None,
                rejected(":error"),
                (2, 9, 2, 15),
            ),
            reject(
                "::-webkit-scrollbar-button:horizontal:unknown {}",
                None,
                rejected(":unknown"),
                (1, 38, 1, 46),
            ),
            reject(
                ".foo { &:horizontal {} }",
                None,
                rejected(":horizontal"),
                (1, 9, 1, 20),
            ),
            reject(
                "::-webkit-scrollbar { :horizontal {} }",
                None,
                rejected(":horizontal"),
                (1, 23, 1, 34),
            ),
            reject(
                "::-webkit-scrollbar { & :horizontal {} }",
                None,
                rejected(":horizontal"),
                (1, 25, 1, 36),
            ),
            reject(":first { }", None, rejected(":first"), (1, 1, 1, 7)),
            reject(":slotted {}", None, rejected(":slotted"), (1, 1, 1, 9)),
            reject(
                ":placeholder {}",
                None,
                rejected(":placeholder"),
                (1, 1, 1, 13),
            ),
            reject(
                "@page :blank:unknown { }",
                None,
                rejected(":unknown"),
                (1, 13, 1, 21),
            ),
            reject(
                "@page foo:unknown { }",
                None,
                rejected(":unknown"),
                (1, 10, 1, 18),
            ),
            reject_warnings(
                ":horizontal:decrement {}",
                None,
                vec![
                    (rejected(":horizontal"), (1, 1, 1, 12)),
                    (rejected(":decrement"), (1, 12, 1, 22)),
                ],
            ),
            reject_warnings(
                concat!(
                    "/* a comment */\n",
                    ":unknown, /* a comment */\n",
                    ":unknown,\n",
                    "/* a comment */\n",
                    ":unknown\n",
                    "{}"
                ),
                None,
                vec![
                    (rejected(":unknown"), (2, 1, 2, 9)),
                    (rejected(":unknown"), (3, 1, 3, 9)),
                    (rejected(":unknown"), (5, 1, 5, 9)),
                ],
            ),
        ];
        Tester::new(RULE_NAME, json!(true), pass, fail).test();
    }

    #[test]
    fn scss_syntax() {
        Tester::new(
            RULE_NAME,
            json!(true),
            [
                ":#{$variable} {}",
                ":#{$VARIABLE} {}",
                "a:#{$variable} {}",
                "@directive \":foo\";",
            ],
            Vec::<FailCase>::new(),
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn less_syntax() {
        Tester::new(
            RULE_NAME,
            json!(true),
            [
                "a { &:extend(.extended); }",
                "a { &:extend(.extended all); }",
            ],
            Vec::<FailCase>::new(),
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!(true),
            ["a:hover when (@mode = huge) {}"],
            [reject(
                "a:unknown when (@mode = huge) {}",
                None,
                rejected(":unknown"),
                (1, 2, 1, 10),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn ignore_pseudo_classes() {
        let config = json!([
            true,
            { "ignorePseudoClasses": ["unknown", "/^my-/", "/^YOUR-/i"] }
        ]);
        let pass = [
            "a:unknown { }",
            "a:my-pseudo { }",
            "a:YOUR-pseudo { }",
            "a:your-pseudo { }",
            "@page :unknown { }",
        ];
        let fail = [
            reject_start("a:uNkNoWn { }", None, rejected(":uNkNoWn"), (1, 2)),
            reject_start("a:UNKNOWN { }", None, rejected(":UNKNOWN"), (1, 2)),
            reject_start(
                "a:MY-other-pseudo { }",
                None,
                rejected(":MY-other-pseudo"),
                (1, 2),
            ),
            reject_start(
                "a:pseudo-class { }",
                None,
                rejected(":pseudo-class"),
                (1, 2),
            ),
            reject_start(
                "a:not-my-pseudo { }",
                None,
                rejected(":not-my-pseudo"),
                (1, 2),
            ),
            reject_start(
                "@page :not-my-pseudo { }",
                None,
                rejected(":not-my-pseudo"),
                (1, 7),
            ),
        ];
        Tester::new(RULE_NAME, config, pass, fail).test();
    }

    #[test]
    fn scrollbar_and_page_context() {
        Tester::new(
            RULE_NAME,
            json!(true),
            [
                "::-webkit-scrollbar .x:vertical {}",
                "a::selection:window-inactive, a:before, a:--custom, a:-moz-test, :heading(odd) {}",
                "@page foo:blank:left, :Nth(2n) {}",
            ],
            [
                reject(
                    "@page foo:blank:Hover {}",
                    None,
                    rejected(":Hover"),
                    (1, 16, 1, 22),
                ),
                reject(
                    "@page :nth(:Mystery) {}",
                    None,
                    rejected(":Mystery"),
                    (1, 12, 1, 20),
                ),
                reject(
                    "::-webkit-scrollbar { &::before:horizontal {} }",
                    None,
                    rejected(":horizontal"),
                    (1, 32, 1, 43),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn ignore_applies_to_nested_pseudos() {
        Tester::new(
            RULE_NAME,
            json!([true, {"ignorePseudoClasses": ["unknown", "/^custom-/i"]}]),
            ["a:unknown, a:CUSTOM-x, a:contains(':not-a-pseudo') {}"],
            [reject(
                "a:is(.x:Nope) {}",
                None,
                rejected(":Nope"),
                (1, 8, 1, 13),
            )],
        )
        .test();
    }

    // Documents a known difference from stylelint: the arguments of an unknown
    // functional pseudo are a raw token sequence that the semantic builder does
    // not walk, so only the outer pseudo-class is reported.
    #[test]
    fn unknown_functional_pseudo_arguments() {
        Tester::new(
            RULE_NAME,
            json!(true),
            Vec::<&str>::new(),
            [reject(
                "a:custom-fn(:Unknown) {}",
                None,
                rejected(":custom-fn"),
                (1, 2, 1, 12),
            )],
        )
        .test();
    }

    #[test]
    fn multiline_page_at_rules_report_each_pseudo() {
        let comment_case = "/* a comment */\n@page :unknown, /* a comment */\n@page :unknown,\n/* a comment */\n@page :unknown\n{}";
        let disabled_case = "/* stylelint-disable-next-line selector-pseudo-class-no-unknown */\n@page :unknown, /* stylelint-disable-next-line selector-pseudo-class-no-unknown */\n@page :unknown,\n/* stylelint-disable-next-line selector-pseudo-class-no-unknown */\n@page :unknown\n{}";
        Tester::new(
            RULE_NAME,
            json!(true),
            [disabled_case],
            [reject_warnings(
                comment_case,
                None,
                vec![
                    (rejected(":unknown"), (2, 7, 2, 15)),
                    (rejected(":unknown"), (3, 7, 3, 15)),
                    (rejected(":unknown"), (5, 7, 5, 15)),
                ],
            )],
        )
        .test();
    }
}
