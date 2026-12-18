use crate::context::LintContext;
use crate::lint::semantic::{AstKind, AstNode};
use crate::lint::standard::standard_selector_rule;
use crate::rules::CssRule;
use crate::utils::{
    OptionMatcher, for_each_at_page_pseudo_class, for_each_selector_pseudo_class, options_matches,
    parse_primary_option_matchers,
};
use oxc_css_parser::Span;
use oxc_css_parser::ast::InterpolableIdent;
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Disallow pseudo-class selectors matching a configured list.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-pseudo-class-disallowed-list>
    ///
    /// ### What it does
    ///
    /// Reports single-colon pseudo-classes (`:hover`, `:not(...)`, `:-webkit-any(...)`)
    /// and `@page` pseudo-classes whose name matches an entry of the primary option.
    /// Each entry is a literal name or a regex such as `"/^nth-/"`. The comparison is
    /// case-sensitive and pseudo-elements (`::before`) are ignored. Only the colon
    /// and the name are reported, not the arguments.
    ///
    /// ### Why is this bad?
    ///
    /// Some pseudo-classes are unsupported in the targeted browsers or are banned
    /// by a project's conventions.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for the primary option `["hover"]`:
    ///
    /// ```css
    /// a:hover { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for the primary option `["hover"]`:
    ///
    /// ```css
    /// a:focus { color: pink; }
    /// ```
    "selector-pseudo-class-disallowed-list", restriction,
    short_description = "Disallow pseudo-class selectors matching a configured list.";
    #[derive(Debug, Clone)]
    pub struct SelectorPseudoClassDisallowedList {
        disallowed: Vec<OptionMatcher>,
    }
}

pub fn rejected_message(value: &str) -> String {
    format!("Disallowed pseudo-class \"{value}\"")
}

impl CssRule for SelectorPseudoClassDisallowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let primary = primary?;
        matches!(primary, Value::String(_) | Value::Array(_)).then(|| Self {
            disallowed: parse_primary_option_matchers(primary),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        match node.kind() {
            AstKind::PseudoClassSelector(pc) => {
                // Interpolated names (`:#{$x}`) are not checked.
                let InterpolableIdent::Literal(ident) = &pc.name else {
                    return;
                };
                let name = ctx.slice(ident.span);
                if !options_matches(&self.disallowed, name) {
                    return;
                }
                if standard_selector_rule(ctx, node).is_none() {
                    return;
                }
                let message = rejected_message(&format!(":{name}"));
                let span = Span {
                    start: pc.span.start,
                    end: ident.span.end,
                };
                ctx.report(Self::NAME, span, message);
            }
            AstKind::AtRule(at_rule) => {
                for_each_at_page_pseudo_class(ctx.source, at_rule, |span, value, name| {
                    if options_matches(&self.disallowed, name) {
                        ctx.report(Self::NAME, span, rejected_message(value));
                    }
                });
            }
            // The parser gives no selector nodes here, so the text scanner stays.
            AstKind::UnknownQualifiedRule(rule) => {
                let span = rule.prelude.span;
                let raw = &ctx.source[span.start as usize..span.end as usize];
                for_each_selector_pseudo_class(raw, span.start, |span, value, name| {
                    if options_matches(&self.disallowed, name) {
                        ctx.report(Self::NAME, span, rejected_message(value));
                    }
                });
            }
            _ => {}
        }
    }
}

crate::impl_rule_runner!(
    SelectorPseudoClassDisallowedList,
    run = [PseudoClassSelector, AtRule, UnknownQualifiedRule]
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorPseudoClassDisallowedList::NAME;

    #[test]
    fn list_config() {
        Tester::new(
            RULE_NAME,
            json!([
                "focus",
                "global",
                "/^(-ms-)?input-placeholder$/",
                "not",
                "nth-last-child",
                "has"
            ]),
            [
                "a {}",
                "a:hover {}",
                "a:nth-child(5) {}",
                "div:nth-LAST-child {}",
                "input:-Ms-INPUT-placeholder {}",
                ":root {}",
                "a:HOVER {}",
                "a:hover, a:nth-child(5) {}",
                "a::before {}",
                "a:nth-child(5)::before {}",
                "a:-moz-placeholder {}",
                "a:-MOZ-PLACEholder {}",
                "/* stylelint-disable-next-line selector-pseudo-class-disallowed-list */\n:focus, /* stylelint-disable-next-line selector-pseudo-class-disallowed-list */\n:focus,\n/* stylelint-disable-next-line selector-pseudo-class-disallowed-list */\n:focus\n{}",
            ],
            vec![
                reject("a:focus {}", None, rejected_message(":focus"), (1, 2, 1, 8)),
                reject("a,\n:global {}", None, rejected_message(":global"), (2, 1, 2, 8)),
                reject(
                    "input:-ms-input-placeholder {}",
                    None,
                    rejected_message(":-ms-input-placeholder"),
                    (1, 6, 1, 28),
                ),
                reject("a:not(::selection) {}", None, rejected_message(":not"), (1, 2, 1, 6)),
                reject("a:has(> img) {}", None, rejected_message(":has"), (1, 2, 1, 6)),
                reject_warnings(
                    "/* a comment */\n:focus, /* a comment */\n:focus,\n/* a comment */\n:focus\n{}",
                    None,
                    vec![
                        (rejected_message(":focus"), (2, 1, 2, 7)),
                        (rejected_message(":focus"), (3, 1, 3, 7)),
                        (rejected_message(":focus"), (5, 1, 5, 7)),
                    ],
                ),
            ],
        )
        .test();
    }

    #[test]
    fn regex_string_config() {
        Tester::new(
            RULE_NAME,
            json!("/^last/"),
            ["a {}", "a:first-child() {}", "a:nth-LAST-child(5) {}"],
            vec![
                reject(
                    "a:last-child {}",
                    None,
                    rejected_message(":last-child"),
                    (1, 2, 1, 13),
                ),
                reject(
                    "a:last-of-child {}",
                    None,
                    rejected_message(":last-of-child"),
                    (1, 2, 1, 16),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn page_at_rule() {
        Tester::new(
            RULE_NAME,
            json!(["first"]),
            ["@media all {}", "@page {}", "@page :blank {}"],
            vec![
                reject(
                    "@page :first {}",
                    None,
                    rejected_message(":first"),
                    (1, 7, 1, 13),
                ),
                reject(
                    "@page  qux:first {}",
                    None,
                    rejected_message(":first"),
                    (1, 11, 1, 17),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn page_at_rule_scss_interpolation() {
        Tester::new(
            RULE_NAME,
            json!(["first"]),
            ["@page #{$foo} {}"],
            Vec::<crate::tester::FailCase>::new(),
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn functional_pseudo_classes_regex() {
        Tester::new(
            RULE_NAME,
            json!(["/(not|matches|has)/"]),
            ["a:focus {}"],
            vec![
                reject("a:not() {}", None, rejected_message(":not"), (1, 2, 1, 6)),
                reject_warnings(
                    "body:not(div):has(span) {}",
                    None,
                    vec![
                        (rejected_message(":not"), (1, 5, 1, 9)),
                        (rejected_message(":has"), (1, 14, 1, 18)),
                    ],
                ),
                reject(
                    "body:nt(div):not(span) {}",
                    None,
                    rejected_message(":not"),
                    (1, 13, 1, 17),
                ),
                reject("a:has() {}", None, rejected_message(":has"), (1, 2, 1, 6)),
                reject(
                    "a:matches() {}",
                    None,
                    rejected_message(":matches"),
                    (1, 2, 1, 10),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn scss_interpolation() {
        Tester::new(
            RULE_NAME,
            json!(["variable"]),
            [":#{$variable} {}", ":#{$VARIABLE} {}", "a:#{$variable} {}"],
            Vec::<crate::tester::FailCase>::new(),
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!(["hover"]),
            ["a:focus when (@mode = huge) {}"],
            [reject(
                "a:hover when (@mode = huge) {}",
                None,
                rejected_message(":hover"),
                (1, 2, 1, 8),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
