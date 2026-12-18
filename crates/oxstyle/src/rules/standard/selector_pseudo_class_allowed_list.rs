//! Specify a list of allowed pseudo-class selectors.

use crate::context::LintContext;
use crate::lint::semantic::{AstKind, AstNode};
use crate::lint::standard::standard_selector_rule;
use crate::rules::CssRule;
use crate::utils::{
    OptionMatcher, for_each_at_page_pseudo_class, for_each_selector_pseudo_class,
    is_standard_syntax_selector, options_matches, parse_primary_option_matchers,
};
use oxc_css_parser::Span;
use oxc_css_parser::ast::InterpolableIdent;
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Specify a list of allowed pseudo-class selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-pseudo-class-allowed-list>
    ///
    /// ### What it does
    ///
    /// Reports every pseudo-class selector (`:hover`, `:not(...)`, `@page :first`)
    /// whose name matches none of the configured entries. Each entry is a literal
    /// name without the colon (`"hover"`) or a regex (`"/^nth-/"`). Pseudo-elements
    /// (`::before`) are not checked.
    ///
    /// ### Why is this bad?
    ///
    /// Some pseudo-classes are not supported by every target browser, or a code
    /// base may want to limit itself to a small, well-understood set.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code with `["hover"]`:
    ///
    /// ```css
    /// a:focus { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code with `["hover"]`:
    ///
    /// ```css
    /// a:hover { color: pink; }
    /// ```
    "selector-pseudo-class-allowed-list", restriction,
    short_description = "Specify a list of allowed pseudo-class selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorPseudoClassAllowedList {
        allowed: Vec<OptionMatcher>,
    }
}

pub fn rejected_message(value: &str) -> String {
    format!("Disallowed pseudo-class \"{value}\"")
}

impl CssRule for SelectorPseudoClassAllowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let primary = primary?;
        matches!(primary, Value::String(_) | Value::Array(_)).then(|| Self {
            allowed: parse_primary_option_matchers(primary),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        match node.kind() {
            AstKind::PseudoClassSelector(pc) => {
                // Interpolated names (`:#{$x}`) are not standard syntax.
                let InterpolableIdent::Literal(ident) = &pc.name else {
                    return;
                };
                let name = ctx.slice(ident.span);
                if options_matches(&self.allowed, name) {
                    return;
                }
                if standard_selector_rule(ctx, node).is_none() {
                    return;
                }
                // The report covers `:` and the name, without arguments.
                let span = Span {
                    start: pc.span.start,
                    end: ident.span.end,
                };
                ctx.report(Self::NAME, span, rejected_message(&format!(":{name}")));
            }
            // `@page` pseudo-classes have no `PseudoClassSelector` node.
            AstKind::AtRule(at_rule) => {
                for_each_at_page_pseudo_class(ctx.source, at_rule, |span, value, name| {
                    if !options_matches(&self.allowed, name) {
                        ctx.report(Self::NAME, span, rejected_message(value));
                    }
                });
            }
            // The parser gives such rules no selector nodes, so scan the raw prelude.
            AstKind::UnknownQualifiedRule(rule) => {
                let span = rule.prelude.span;
                let source: &'a str = ctx.source;
                let Some(raw) = source.get(span.start as usize..span.end as usize) else {
                    return;
                };
                if !is_standard_syntax_selector(raw) {
                    return;
                }
                for_each_selector_pseudo_class(raw, span.start, |span, value, name| {
                    if !options_matches(&self.allowed, name) {
                        ctx.report(Self::NAME, span, rejected_message(value));
                    }
                });
            }
            _ => {}
        }
    }
}

crate::impl_rule_runner!(
    SelectorPseudoClassAllowedList,
    run = [PseudoClassSelector, AtRule, UnknownQualifiedRule]
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{FailCase, Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorPseudoClassAllowedList::NAME;

    #[test]
    fn list_config() {
        let pass = [
            "a {}",
            "a:hover {}",
            "a:nth-child(5) {}",
            ":root {}",
            "a:has(#id) {}",
            "a:hover, a:nth-child(5) {}",
            "a::before {}",
            "a:nth-child(5)::before {}",
            "a:-moz-placeholder {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            concat!(
                "/* stylelint-disable-next-line selector-pseudo-class-allowed-list */\n",
                ":focus, /* stylelint-disable-next-line selector-pseudo-class-allowed-list */\n",
                ":focus,\n",
                "/* stylelint-disable-next-line selector-pseudo-class-allowed-list */\n",
                ":focus\n",
                "{}"
            ),
        ];
        let fail = [
            reject("a:HOVER {}", None, rejected_message(":HOVER"), (1, 2, 1, 8)),
            reject(
                "a:-MOZ-PLACEholder {}",
                None,
                rejected_message(":-MOZ-PLACEholder"),
                (1, 2, 1, 19),
            ),
            reject("a:focus {}", None, rejected_message(":focus"), (1, 2, 1, 8)),
            reject(
                "div:nth-LAST-child {}",
                None,
                rejected_message(":nth-LAST-child"),
                (1, 4, 1, 19),
            ),
            reject(
                "a,\n:global {}",
                None,
                rejected_message(":global"),
                (2, 1, 2, 8),
            ),
            reject(
                "input:-ms-input-placeholder {}",
                None,
                rejected_message(":-ms-input-placeholder"),
                (1, 6, 1, 28),
            ),
            reject(
                "input:-Ms-INPUT-placeholder {}",
                None,
                rejected_message(":-Ms-INPUT-placeholder"),
                (1, 6, 1, 28),
            ),
            reject(
                "a:not(::selection) {}",
                None,
                rejected_message(":not"),
                (1, 2, 1, 6),
            ),
            reject_warnings(
                concat!(
                    "/* a comment */\n",
                    ":focus, /* a comment */\n",
                    ":focus,\n",
                    "/* a comment */\n",
                    ":focus\n",
                    "{}"
                ),
                None,
                vec![
                    (rejected_message(":focus"), (2, 1, 2, 7)),
                    (rejected_message(":focus"), (3, 1, 3, 7)),
                    (rejected_message(":focus"), (5, 1, 5, 7)),
                ],
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([
                "hover",
                "nth-child",
                "root",
                "/^(-moz-)?placeholder$/",
                "has"
            ]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn regex_string_config() {
        Tester::new(
            RULE_NAME,
            json!("/^nth/"),
            ["a {}", "a:nth-child(5) {}", "a:nth-LAST-child {}"],
            [reject(
                "a:hover {}",
                None,
                rejected_message(":hover"),
                (1, 2, 1, 8),
            )],
        )
        .test();
    }

    #[test]
    fn single_element_array_config() {
        Tester::new(
            RULE_NAME,
            json!(["-moz-first-node"]),
            ["a:-moz-first-node {}"],
            [reject(
                "a:first-node {}",
                None,
                rejected_message(":first-node"),
                (1, 2, 1, 13),
            )],
        )
        .test();
    }

    // `@page:blank:first {}` is `skip: true` in the stylelint suite and is not ported.
    #[test]
    fn page_at_rule() {
        Tester::new(
            RULE_NAME,
            json!("/^nth/"),
            ["a {}", "@page foo {}", "@page :nth(1) {}"],
            [
                reject("a:hover {}", None, rejected_message(":hover"), (1, 2, 1, 8)),
                reject(
                    "@page :first {}",
                    None,
                    rejected_message(":first"),
                    (1, 7, 1, 13),
                ),
                reject(
                    "@page\n:first {}",
                    None,
                    rejected_message(":first"),
                    (2, 1, 2, 7),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn scss_interpolation() {
        Tester::new(
            RULE_NAME,
            json!(["hover"]),
            [":#{$variable} {}", ":#{$VARIABLE} {}", "a:#{$variable} {}"],
            Vec::<FailCase>::new(),
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!(["hover"]),
            ["a:hover when (@mode = huge) {}"],
            [reject(
                "a:focus when (@mode = huge) {}",
                None,
                rejected_message(":focus"),
                (1, 2, 1, 8),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
