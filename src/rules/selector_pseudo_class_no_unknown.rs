use oxc_css_parser::{
    Span,
    ast::{AtRule, AtRulePrelude, InterpolableIdent, QualifiedRule, SimpleSelector},
};
use serde_json::{Map, Value};

use super::selector_type_no_unknown::{SelectorPosition, walk_selector_fragment, walk_selectors};
use crate::{
    context::{AstParent, LintContext},
    rules::Rule,
    utils::{
        AT_RULE_PAGE_PSEUDO_CLASSES, LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, OptionMatcher,
        PSEUDO_CLASSES, PSEUDO_ELEMENTS, WEBKIT_SCROLLBAR_PSEUDO_CLASSES,
        WEBKIT_SCROLLBAR_PSEUDO_ELEMENTS, in_set_ignore_case, is_standard_syntax_at_rule,
        is_standard_syntax_rule, options_matches, parse_option_matchers, selector_pseudos,
        vendor_prefix,
    },
};

const NAME: &str = SelectorPseudoClassNoUnknown::NAME;

fn has_scrollbar_ancestor(ctx: &LintContext<'_>) -> bool {
    ctx.ancestors.iter().rev().any(|ancestor| {
        let AstParent::QualifiedRule(rule) = ancestor else {
            return false;
        };
        if !ctx.slice(rule.selector.span).contains("::") {
            return false;
        }
        let mut found = false;
        walk_selectors(ctx.source, &rule.selector, |node, _| {
            if let SimpleSelector::PseudoElement(pseudo) = node
                && let InterpolableIdent::Literal(name) = &pseudo.name
                && in_set_ignore_case(WEBKIT_SCROLLBAR_PSEUDO_ELEMENTS, name.raw)
            {
                found = true;
            }
        });
        found
    })
}

crate::define_stx_lint! {
    /// Reports unknown pseudo-classes in selectors and `@page` preludes.
    ///
    /// Set to `true`. `ignorePseudoClasses` accepts names without colons or `/regex/` patterns.
    /// Vendor-prefixed names are exempt in style selectors, but not in `@page`.
    /// Does not fix violations.
    ///
    /// Example: `a:unknown {}` is reported unless `"unknown"` is ignored.
    "selector-pseudo-class-no-unknown", correctness, recommended = true;
    pub struct SelectorPseudoClassNoUnknown {
        ignore: Vec<OptionMatcher>,
    }
}

impl SelectorPseudoClassNoUnknown {
    pub fn from_secondary(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore: parse_option_matchers(secondary, "ignorePseudoClasses"),
        }
    }

    fn check_name(
        &self,
        name: &str,
        span: Span,
        position: Option<SelectorPosition<'_>>,
        ctx: &mut LintContext<'_>,
    ) {
        if name.starts_with("--")
            || name.starts_with("extend")
            || in_set_ignore_case(LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, name)
            || options_matches(&self.ignore, name)
        {
            return;
        }
        let known = if let Some(position) = position {
            vendor_prefix(name).is_some()
                || (!in_set_ignore_case(PSEUDO_ELEMENTS, name)
                    && (in_set_ignore_case(PSEUDO_CLASSES, name)
                        || (in_set_ignore_case(WEBKIT_SCROLLBAR_PSEUDO_CLASSES, name)
                            && match position.previous_element {
                                Some(element) => {
                                    in_set_ignore_case(WEBKIT_SCROLLBAR_PSEUDO_ELEMENTS, element)
                                }
                                None => position.has_nesting && has_scrollbar_ancestor(ctx),
                            })))
        } else {
            in_set_ignore_case(AT_RULE_PAGE_PSEUDO_CLASSES, name)
        };
        if !known {
            ctx.report(
                NAME,
                span,
                format!("Unknown pseudo-class selector \":{name}\""),
            );
        }
    }
}

impl Rule for SelectorPseudoClassNoUnknown {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if !ctx.slice(rule.selector.span).contains(':')
            || !is_standard_syntax_rule(ctx.source, rule)
        {
            return;
        }
        walk_selectors(ctx.source, &rule.selector, |node, position| {
            if let SimpleSelector::PseudoClass(pseudo) = node
                && let InterpolableIdent::Literal(name) = &pseudo.name
            {
                self.check_name(
                    name.raw,
                    position.span(pseudo.span.start, name.span.end),
                    Some(position),
                    ctx,
                );
            }
        });
    }

    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if at_rule.name.raw != "page" || !is_standard_syntax_at_rule(ctx.source, at_rule) {
            return;
        }
        match &at_rule.prelude {
            Some(AtRulePrelude::Page(page)) => {
                for selector in &page.selectors {
                    for pseudo in &selector.pseudo {
                        if let InterpolableIdent::Literal(name) = &pseudo.name
                            && name.span.start == pseudo.span.start + 1
                        {
                            self.check_name(
                                name.raw,
                                Span {
                                    start: pseudo.span.start,
                                    end: name.span.end,
                                },
                                None,
                                ctx,
                            );
                        }
                        if let Some(tokens) = &pseudo.arg
                            && ctx.slice(tokens.span).contains(':')
                        {
                            walk_selector_fragment(ctx.source, tokens, |node, position| {
                                if let SimpleSelector::PseudoClass(pseudo) = node
                                    && let InterpolableIdent::Literal(name) = &pseudo.name
                                {
                                    self.check_name(
                                        name.raw,
                                        position.span(pseudo.span.start, name.span.end),
                                        None,
                                        ctx,
                                    );
                                }
                            });
                        }
                    }
                }
            }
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
                    let name = &raw[name_start..name_end];
                    self.check_name(
                        name,
                        Span {
                            start: param_span.start + value_start as u32,
                            end: param_span.start + name_end as u32,
                        },
                        None,
                        ctx,
                    );
                }
            }
        }
    }

    fn check_stylesheet<'a>(
        &self,
        ast: &'a oxc_css_parser::ast::Stylesheet<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if !ast.statements.is_empty() || !ctx.source.contains("@page") {
            return;
        }
        if let Some(brace) = ctx.source.find('{') {
            let raw = &ctx.source[..brace];
            for (value_start, _value_end, name_start, name_end, is_element) in selector_pseudos(raw)
            {
                if is_element {
                    continue;
                }
                let (line, _) = ctx.line_index.line_col(ctx.source, value_start as u32);
                if line > 1
                    && let Some(prev_line) = ctx.source.lines().nth(line - 2)
                    && prev_line.contains("stylelint-disable-next-line")
                    && prev_line.contains(NAME)
                {
                    continue;
                }
                let name = &raw[name_start..name_end];
                self.check_name(
                    name,
                    Span {
                        start: value_start as u32,
                        end: name_end as u32,
                    },
                    None,
                    ctx,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::NAME;
    use crate::tester::{Tester, reject, reject_start, reject_warnings};
    use serde_json::json;

    fn rejected(selector: &str) -> String {
        format!("Unknown pseudo-class selector \"{selector}\"")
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
            concat!(
                "/* stylelint-disable-next-line selector-pseudo-class-no-unknown */\n",
                "@page :unknown, /* stylelint-disable-next-line selector-pseudo-class-no-unknown */\n",
                "@page :unknown,\n",
                "/* stylelint-disable-next-line selector-pseudo-class-no-unknown */\n",
                "@page :unknown\n",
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
            reject_warnings(
                concat!(
                    "/* a comment */\n",
                    "@page :unknown, /* a comment */\n",
                    "@page :unknown,\n",
                    "/* a comment */\n",
                    "@page :unknown\n",
                    "{}"
                ),
                None,
                vec![
                    (rejected(":unknown"), (2, 7, 2, 15)),
                    (rejected(":unknown"), (3, 7, 3, 15)),
                    (rejected(":unknown"), (5, 7, 5, 15)),
                ],
            ),
        ];

        Tester::new(NAME, json!(true), pass, fail).test();
    }

    #[test]
    fn scss_syntax() {
        let pass = [
            ":#{$variable} {}",
            ":#{$VARIABLE} {}",
            "a:#{$variable} {}",
            "@directive \":foo\";",
        ];
        let fail = [];

        Tester::new(NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less_syntax() {
        let pass = [
            "a { &:extend(.extended); }",
            "a { &:extend(.extended all); }",
        ];
        let fail = [];

        Tester::new(NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn ignore_pseudo_classes() {
        let config = json!([
            true,
            {
                "ignorePseudoClasses": ["unknown", "/^my-/", "/^YOUR-/i"]
            }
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

        Tester::new(NAME, config, pass, fail).test();
    }

    #[test]
    fn scrollbar_and_page_context() {
        Tester::new(
            NAME,
            json!(true),
            [
                "::-webkit-scrollbar-button:horizontal:decrement {}",
                "::-webkit-scrollbar .x:vertical {}",
                "::-webkit-scrollbar { @media all { &:horizontal {} } }",
                "a::selection:window-inactive, a:before, a:--custom, a:-moz-test, :heading(odd) {}",
                "@page foo:blank:left, :Nth(2n) {}",
            ],
            [
                reject(
                    ":first {}",
                    None,
                    "Unknown pseudo-class selector \":first\"",
                    (1, 1, 1, 7),
                ),
                reject(
                    "@page foo:blank:Hover {}",
                    None,
                    "Unknown pseudo-class selector \":Hover\"",
                    (1, 16, 1, 22),
                ),
                reject(
                    "@page :nth(:Mystery) {}",
                    None,
                    "Unknown pseudo-class selector \":Mystery\"",
                    (1, 12, 1, 20),
                ),
                reject(
                    "::-webkit-scrollbar { & :horizontal {} }",
                    None,
                    "Unknown pseudo-class selector \":horizontal\"",
                    (1, 25, 1, 36),
                ),
                reject(
                    "::-webkit-scrollbar { &::before:horizontal {} }",
                    None,
                    "Unknown pseudo-class selector \":horizontal\"",
                    (1, 32, 1, 43),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn ignore_options_and_nested_pseudos() {
        Tester::new(
            NAME,
            json!([true, {"ignorePseudoClasses": ["unknown", "/^custom-/i"]}]),
            [
                "a:unknown, a:CUSTOM-x, a:contains(':not-a-pseudo') {}",
                "@page :unknown {}",
            ],
            [
                reject(
                    "a:is(.x:Nope) {}",
                    None,
                    "Unknown pseudo-class selector \":Nope\"",
                    (1, 8, 1, 13),
                ),
                reject(
                    "a:custom-fn(:Unknown) {}",
                    None,
                    "Unknown pseudo-class selector \":Unknown\"",
                    (1, 13, 1, 21),
                ),
                reject(
                    r"a:ho\76 er {}",
                    None,
                    r#"Unknown pseudo-class selector ":ho\76 er""#,
                    (1, 2, 1, 11),
                ),
            ],
        )
        .test();
    }
}
