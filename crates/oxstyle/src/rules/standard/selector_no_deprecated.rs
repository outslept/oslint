use crate::lint::standard::standard_selector_rule;
use crate::{
    context::LintContext,
    diagnostic::Fix,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        DEPRECATED_HTML_TYPE_SELECTORS, DEPRECATED_PSEUDO_CLASSES, DEPRECATED_PSEUDO_ELEMENTS,
        DEPRECATED_SVG_TYPE_SELECTORS, OptionMatcher, in_set_ignore_case,
        is_standard_syntax_selector, options_matches, parse_option_matchers, selector_pseudos,
    },
};
use oxc_css_parser::{
    Allocator, ParserBuilder, Span,
    ast::{
        ComplexSelector, ComplexSelectorChild, CompoundSelector, InterpolableIdent,
        PseudoClassSelector, PseudoClassSelectorArgKind, PseudoElementSelector,
        PseudoElementSelectorArgKind, SelectorList, SimpleSelector, TypeSelector,
    },
};
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Disallow deprecated selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-no-deprecated>
    ///
    /// ### What it does
    ///
    /// Reports deprecated pseudo-classes, pseudo-elements and HTML/SVG type
    /// selectors. HTML type selectors are matched case-insensitively, SVG ones
    /// case-sensitively. Pseudos that have a modern replacement are fixed
    /// (`:focus-ring` to `:focus-visible`, `:matches` / `:-webkit-any` /
    /// `:-moz-any` to `:is`, `:top-layer` / `:popup-open` to `:open`,
    /// `:user-error` to `:user-invalid`, `::content` to `::slotted`); the rest
    /// are reported without a fix. The `ignoreSelectors` option takes names
    /// without leading colons, or `/regex/` patterns.
    ///
    /// ### Why is this bad?
    ///
    /// Deprecated selectors may stop working in browsers, and several of them
    /// already have standard replacements.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    ///
    /// ```css
    /// a:focus-ring {}
    /// a::content {}
    /// acronym {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    ///
    /// ```css
    /// a:focus-visible {}
    /// a::slotted {}
    /// abbr {}
    /// ```
    ///
    /// ### Known differences from stylelint
    ///
    /// Preludes the parser could not read as a selector are not inspected.
    "selector-no-deprecated", restriction, fix = conditional,
    short_description = "Disallow deprecated selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorNoDeprecated {
        ignore: Vec<OptionMatcher>,
    }
}

#[must_use]
pub fn expected_message(unfixed: &str, fixed: &str) -> String {
    format!("Expected \"{unfixed}\" to be \"{fixed}\"")
}

#[must_use]
pub fn rejected_message(selector: &str) -> String {
    format!("Deprecated selector \"{selector}\"")
}

fn class_remap(name: &str) -> Option<&'static str> {
    match name {
        "focus-ring" => Some("focus-visible"),
        "matches" | "-webkit-any" | "-moz-any" => Some("is"),
        "top-layer" | "popup-open" => Some("open"),
        "user-error" => Some("user-invalid"),
        _ => None,
    }
}

fn element_remap(name: &str) -> Option<&'static str> {
    match name {
        "content" => Some("slotted"),
        _ => None,
    }
}

impl SelectorNoDeprecated {
    fn check_pseudo<'a>(
        &self,
        pseudo_span: Span,
        name: &InterpolableIdent<'a>,
        is_element: bool,
        ctx: &mut LintContext<'a>,
    ) {
        // Interpolated names (`:#{$x}`) are not standard syntax.
        let InterpolableIdent::Literal(ident) = name else {
            return;
        };
        let span = Span {
            start: pseudo_span.start,
            end: ident.span.end,
        };
        self.check_pseudo_name(ident.name, span, is_element, ctx);
    }

    fn check_pseudo_name(
        &self,
        text: &str,
        span: Span,
        is_element: bool,
        ctx: &mut LintContext<'_>,
    ) {
        let lower = text.to_ascii_lowercase();
        let (deprecated, remap, colons) = if is_element {
            (
                DEPRECATED_PSEUDO_ELEMENTS.contains(&lower.as_str()),
                element_remap(&lower),
                "::",
            )
        } else {
            (
                DEPRECATED_PSEUDO_CLASSES.contains(&lower.as_str()),
                class_remap(&lower),
                ":",
            )
        };
        if !deprecated || options_matches(&self.ignore, text) {
            return;
        }
        // The reported range is the colon(s) and the name; arguments are excluded.
        let value = ctx.slice(span).to_owned();
        match remap {
            Some(remap) => {
                let mapped = format!("{colons}{remap}");
                let message = expected_message(&value, &mapped);
                ctx.report_with_fix(Self::NAME, span, message, Some(Fix::single(span, mapped)));
            }
            None => ctx.report(Self::NAME, span, rejected_message(&value)),
        }
    }

    fn check_raw_pseudos(
        &self,
        raw: &str,
        base: u32,
        ast_pseudo_starts: &[u32],
        ctx: &mut LintContext<'_>,
    ) {
        for (value_start, _value_end, name_start, name_end, is_element) in selector_pseudos(raw) {
            let start = base + value_start as u32;
            if ast_pseudo_starts.contains(&start) {
                continue;
            }
            let span = Span {
                start,
                end: base + name_end as u32,
            };
            self.check_pseudo_name(&raw[name_start..name_end], span, is_element, ctx);
        }
    }

    fn check_type_name(&self, text: &str, span: Span, ctx: &mut LintContext<'_>) {
        let deprecated = in_set_ignore_case(DEPRECATED_HTML_TYPE_SELECTORS, text)
            || DEPRECATED_SVG_TYPE_SELECTORS.contains(&text);
        if !deprecated || options_matches(&self.ignore, text) {
            return;
        }
        ctx.report(Self::NAME, span, rejected_message(ctx.slice(span)));
    }
}

fn collect_fragment_tags(raw: &str, offset: u32, out: &mut Vec<(Span, String)>) {
    let allocator = Allocator::default();
    let mut parser = ParserBuilder::new(&allocator, raw).build();
    let Ok(list) = parser.parse::<SelectorList>() else {
        return;
    };
    collect_list_tags(&list, offset, out);
}

fn collect_list_tags(list: &SelectorList<'_>, offset: u32, out: &mut Vec<(Span, String)>) {
    for selector in list.selectors {
        collect_complex_tags(selector, offset, out);
    }
}

fn collect_complex_tags(
    selector: &ComplexSelector<'_>,
    offset: u32,
    out: &mut Vec<(Span, String)>,
) {
    for child in selector.children {
        if let ComplexSelectorChild::CompoundSelector(compound) = child {
            collect_compound_tags(compound, offset, out);
        }
    }
}

fn collect_compound_tags(
    compound: &CompoundSelector<'_>,
    offset: u32,
    out: &mut Vec<(Span, String)>,
) {
    for selector in compound.children {
        match selector {
            SimpleSelector::Type(TypeSelector::TagName(tag)) => {
                if let InterpolableIdent::Literal(ident) = &tag.name.name {
                    let span = Span {
                        start: offset + ident.span.start,
                        end: offset + ident.span.end,
                    };
                    out.push((span, ident.name.to_string()));
                }
            }
            SimpleSelector::PseudoClass(pseudo) => {
                collect_pseudo_arg_tags(pseudo, offset, out);
            }
            SimpleSelector::PseudoElement(pseudo) => {
                collect_element_arg_tags(pseudo, offset, out);
            }
            _ => {}
        }
    }
}

fn collect_pseudo_arg_tags(
    pseudo: &PseudoClassSelector<'_>,
    offset: u32,
    out: &mut Vec<(Span, String)>,
) {
    let Some(arg) = &pseudo.arg else {
        return;
    };
    match &arg.kind {
        PseudoClassSelectorArgKind::SelectorList(list) => {
            for selector in list.selectors {
                collect_complex_tags(selector, offset, out);
            }
        }
        PseudoClassSelectorArgKind::RelativeSelectorList(list) => {
            for relative in list.selectors {
                collect_complex_tags(&relative.complex_selector, offset, out);
            }
        }
        PseudoClassSelectorArgKind::CompoundSelectorList(list) => {
            for compound in list.selectors {
                collect_compound_tags(compound, offset, out);
            }
        }
        _ => {}
    }
}

fn collect_element_arg_tags(
    pseudo: &PseudoElementSelector<'_>,
    offset: u32,
    out: &mut Vec<(Span, String)>,
) {
    let Some(arg) = &pseudo.arg else {
        return;
    };
    match &arg.kind {
        PseudoElementSelectorArgKind::CompoundSelector(compound) => {
            collect_compound_tags(compound, offset, out);
        }
        PseudoElementSelectorArgKind::CompoundSelectorList(list) => {
            for compound in list.selectors {
                collect_compound_tags(compound, offset, out);
            }
        }
        _ => {}
    }
}

impl CssRule for SelectorNoDeprecated {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then(|| Self {
            ignore: parse_option_matchers(secondary.and_then(Value::as_object), "ignoreSelectors"),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        if let AstKind::UnknownQualifiedRule(rule) = node.kind() {
            if node.flags().in_keyframes() {
                return;
            }
            let raw = ctx.slice(rule.prelude.span);
            if is_standard_syntax_selector(raw) {
                self.check_raw_pseudos(raw, rule.prelude.span.start, &[], ctx);
            }
            return;
        }
        let AstKind::SelectorList(list) = node.kind() else {
            return;
        };
        let Some(own) = standard_selector_rule(ctx, node) else {
            return;
        };
        if list.span != own.span {
            return;
        }
        let mut fragment_tags: Vec<(Span, String)> = Vec::new();
        let mut ast_pseudo_starts: Vec<u32> = Vec::new();
        for descendant in ctx.nodes().descendants(node.id()) {
            match descendant.kind() {
                AstKind::PseudoClassSelector(pseudo) => {
                    ast_pseudo_starts.push(pseudo.span.start);
                    self.check_pseudo(pseudo.span, &pseudo.name, false, ctx);
                    if let Some(arg) = &pseudo.arg
                        && let PseudoClassSelectorArgKind::TokenSeq(tokens) = &arg.kind
                    {
                        let raw = ctx.slice(tokens.span);
                        collect_fragment_tags(raw, tokens.span.start, &mut fragment_tags);
                    }
                }
                AstKind::PseudoElementSelector(pseudo) => {
                    ast_pseudo_starts.push(pseudo.span.start);
                    self.check_pseudo(pseudo.span, &pseudo.name, true, ctx);
                    if let Some(arg) = &pseudo.arg
                        && let PseudoElementSelectorArgKind::TokenSeq(tokens) = &arg.kind
                    {
                        let raw = ctx.slice(tokens.span);
                        collect_fragment_tags(raw, tokens.span.start, &mut fragment_tags);
                    }
                }
                _ => {}
            }
        }
        // The parser can drop selectors after an empty pseudo-class argument or
        // reject the whole selector; scan the original selector text for deprecated
        // pseudos the AST did not expose.
        self.check_raw_pseudos(
            ctx.slice(list.span),
            list.span.start,
            &ast_pseudo_starts,
            ctx,
        );
        let mut tags: Vec<(Span, String)> = Vec::new();
        for descendant in ctx.nodes().descendants(node.id()) {
            if let AstKind::TagNameSelector(tag) = descendant.kind()
                && let InterpolableIdent::Literal(ident) = &tag.name.name
            {
                tags.push((ident.span, ident.name.to_string()));
            }
        }
        tags.append(&mut fragment_tags);
        tags.sort_by_key(|(span, _)| span.start);
        for (span, text) in tags {
            self.check_type_name(&text, span, ctx);
        }
    }
}

crate::impl_rule_runner!(
    SelectorNoDeprecated,
    run = [SelectorList, UnknownQualifiedRule]
);

#[cfg(test)]
mod tests {
    use super::*;
    use super::{expected_message as expected, rejected_message as rejected};
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorNoDeprecated::NAME;

    #[test]
    fn default_config() {
        let pass = [
            "abbr {}",
            "circle {}",
            "a:hover {}",
            "a::first-line {}",
            "::backdrop {}",
            "a:nth-child(1) .user-error {}",
            ":fullscreen {}",
            "@font-face {}",
            "svg hatchpath {}",
            "::part(acronym) {}",
        ];
        let fail = [
            reject("a:drop {}", None, rejected(":drop"), (1, 2, 1, 7)),
            reject(
                "a:focus-ring {}",
                "a:focus-visible {}",
                expected(":focus-ring", ":focus-visible"),
                (1, 2, 1, 13),
            )
            .with_edit_info(0, (8, 12, "visible")),
            reject(
                "a:focus-ring, /* foo */ b {}",
                "a:focus-visible, /* foo */ b {}",
                expected(":focus-ring", ":focus-visible"),
                (1, 2, 1, 13),
            )
            .with_edit_info(0, (8, 12, "visible")),
            reject("a:DROP {}", None, rejected(":DROP"), (1, 2, 1, 7)),
            reject("a::shadow {}", None, rejected("::shadow"), (1, 2, 1, 10)),
            reject("a::SHAdOW {}", None, rejected("::SHAdOW"), (1, 2, 1, 10)),
            reject(
                "a::content {}",
                "a::slotted {}",
                expected("::content", "::slotted"),
                (1, 2, 1, 11),
            )
            .with_edit_info(0, (3, 10, "slotted")),
            reject_warnings(
                ":matches(a) {}\n:top-layer::backdrop {}\n:drop(valid) {}",
                ":is(a) {}\n:open::backdrop {}\n:drop(valid) {}",
                vec![
                    (expected(":matches", ":is"), (1, 1, 1, 9)),
                    (expected(":top-layer", ":open"), (2, 1, 2, 11)),
                    (rejected(":drop"), (3, 1, 3, 6)),
                ],
            )
            .with_edit_info(0, (1, 7, "i"))
            .with_edit_info(1, (16, 25, "open")),
            reject("popup {}", None, rejected("popup"), (1, 1, 1, 6)),
            reject("POPUP {}", None, rejected("POPUP"), (1, 1, 1, 6)),
            reject("abbr, popup {}", None, rejected("popup"), (1, 7, 1, 12)),
            reject_warnings(
                ":contains(popup) {}",
                None,
                vec![
                    (rejected(":contains"), (1, 1, 1, 10)),
                    (rejected("popup"), (1, 11, 1, 16)),
                ],
            ),
            reject_warnings(
                "shadow:fullscreen-ancestor {}",
                None,
                vec![
                    (rejected(":fullscreen-ancestor"), (1, 7, 1, 27)),
                    (rejected("shadow"), (1, 1, 1, 7)),
                ],
            ),
            reject(
                "svg hatchPath {}",
                None,
                rejected("hatchPath"),
                (1, 5, 1, 14),
            ),
            reject(
                "svg animateColor {}",
                None,
                rejected("animateColor"),
                (1, 5, 1, 17),
            ),
            reject(
                "svg color-profile {}",
                None,
                rejected("color-profile"),
                (1, 5, 1, 18),
            ),
            reject("acronym {}", None, rejected("acronym"), (1, 1, 1, 8)),
        ];
        Tester::new(RULE_NAME, json!(true), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn empty_pseudo_class_arguments_do_not_hide_deprecated_pseudos() {
        // The parser drops selectors after an empty pseudo-class argument or rejects
        // the selector; the raw selector scan still reports deprecated pseudos.
        let fail = [
            reject(
                ":is(), :matches() {}",
                ":is(), :is() {}",
                expected(":matches", ":is"),
                (1, 8, 1, 16),
            )
            .with_edit_info(0, (8, 14, "i")),
            reject(
                "a:matches() {}",
                "a:is() {}",
                expected(":matches", ":is"),
                (1, 2, 1, 10),
            )
            .with_edit_info(0, (2, 8, "i")),
            reject_warnings(
                ":-webkit-any() {}\n:-moz-any() {}",
                ":is() {}\n:is() {}",
                vec![
                    (expected(":-webkit-any", ":is"), (1, 1, 1, 13)),
                    (expected(":-moz-any", ":is"), (2, 1, 2, 10)),
                ],
            )
            .with_edit_info(0, (1, 12, "is"))
            .with_edit_info(1, (19, 27, "is")),
        ];
        Tester::new(RULE_NAME, json!(true), [], fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn ignore_selectors_option() {
        let pass = [":contains(a) {}", "svg hkern, vkern {}"];
        let fail = [reject(
            "noframes {}",
            None,
            rejected("noframes"),
            (1, 1, 1, 9),
        )];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreSelectors": ["contains", "/ern/"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn deprecated_type_selectors_in_functional_pseudo_classes() {
        let pass = [
            "svg hatchpath {}",
            "::part(acronym) {}",
            ".popup, [popup] {}",
            "svg hkern {}",
        ];
        let fail = [
            reject("abbr, POPUP {}", None, rejected("POPUP"), (1, 7, 1, 12)),
            reject(
                "svg hatchPath {}",
                None,
                rejected("hatchPath"),
                (1, 5, 1, 14),
            ),
            reject("a:is(acronym) {}", None, rejected("acronym"), (1, 6, 1, 13)),
        ];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreSelectors": ["/kern$/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn less_conditional_rule() {
        let pass = ["a:hover when (@mode = huge) {}"];
        let fail = [
            reject(
                "a:drop when (@mode = huge) {}",
                None,
                rejected(":drop"),
                (1, 2, 1, 7),
            ),
            reject(
                "popup when (@mode = huge) {}",
                None,
                rejected("popup"),
                (1, 1, 1, 6),
            ),
        ];
        Tester::new(RULE_NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-less")
            .test();
    }
}
