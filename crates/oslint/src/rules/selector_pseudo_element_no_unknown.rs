use oxc_css_parser::ast::{InterpolableIdent, QualifiedRule, SimpleSelector};
use serde_json::{Map, Value};

use super::selector_type_no_unknown::walk_selectors;
use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, PSEUDO_ELEMENTS, in_set_ignore_case, is_standard_syntax_rule,
        options_matches, parse_option_matchers, vendor_prefix,
    },
};

const NAME: &str = SelectorPseudoElementNoUnknown::NAME;

crate::define_stx_lint! {
    /// Reports unknown pseudo-elements in standard CSS style rules.
    ///
    /// Set to `true`. `ignorePseudoElements` accepts names without colons or `/regex/`
    /// patterns. Vendor-prefixed names are exempt. Does not fix violations.
    ///
    /// Example: `a:not(::Mystery) {}` is reported for `::Mystery`.
    "selector-pseudo-element-no-unknown", correctness, recommended = true;
    pub struct SelectorPseudoElementNoUnknown {
        ignore: Vec<OptionMatcher>,
    }
}

impl SelectorPseudoElementNoUnknown {
    pub fn from_secondary(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore: parse_option_matchers(secondary, "ignorePseudoElements"),
        }
    }
}

impl Rule for SelectorPseudoElementNoUnknown {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if !ctx.slice(rule.selector.span).contains("::")
            || !is_standard_syntax_rule(ctx.source, rule)
        {
            return;
        }
        walk_selectors(ctx.source, &rule.selector, |node, position| {
            if let SimpleSelector::PseudoElement(pseudo) = node
                && let InterpolableIdent::Literal(name) = &pseudo.name
                && vendor_prefix(name.raw).is_none()
                && !in_set_ignore_case(PSEUDO_ELEMENTS, name.raw)
                && !options_matches(&self.ignore, name.raw)
            {
                ctx.report(
                    NAME,
                    position.span(pseudo.span.start, name.span.end),
                    format!("Unknown pseudo-element selector \"::{}\"", name.raw),
                );
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::NAME;
    use crate::tester::{Tester, reject, reject_start, reject_warnings};
    use serde_json::json;

    fn rejected(selector: &str) -> String {
        format!("Unknown pseudo-element selector \"{selector}\"")
    }

    #[test]
    fn default_config() {
        let pass = [
            "a:before { }",
            "a:Before { }",
            "a:bEfOrE { }",
            "a:BEFORE { }",
            "a:after { }",
            "a:first-letter { }",
            "a:first-line { }",
            "a::before { }",
            "a::Before { }",
            "a::bEfOrE { }",
            "a::BEFORE { }",
            "a::after { }",
            "a::first-letter { }",
            "a::first-line { }",
            "::selection { }",
            "a::spelling-error { }",
            "a::grammar-error { }",
            "::search-text { }",
            "li::marker { }",
            "div::shadow { }",
            "div::content { }",
            "input::-moz-placeholder { }",
            "input::-moz-test { }",
            "a:hover { }",
            "a:focus { }",
            "a:hover::before { }",
            "a:hover::-moz-placeholder { }",
            "a,\nb > .foo::before { }",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "a::part(shadow-part) { }",
            "::scroll-marker, ::scroll-marker-group, ::scroll-button(inline-end) { }",
            "::picker(select) {}",
            concat!(
                "/* stylelint-disable-next-line selector-pseudo-element-no-unknown */\n",
                "a::pseudo, /* stylelint-disable-next-line selector-pseudo-element-no-unknown */\n",
                "a::pseudo,\n",
                "/* stylelint-disable-next-line selector-pseudo-element-no-unknown */\n",
                "a::pseudo\n",
                "{ }"
            ),
        ];

        let fail = [
            reject("a::pseudo { }", None, rejected("::pseudo"), (1, 2, 1, 10)),
            reject("a::Pseudo { }", None, rejected("::Pseudo"), (1, 2, 1, 10)),
            reject("a::pSeUdO { }", None, rejected("::pSeUdO"), (1, 2, 1, 10)),
            reject("a::PSEUDO { }", None, rejected("::PSEUDO"), (1, 2, 1, 10)),
            reject("a::element { }", None, rejected("::element"), (1, 2, 1, 11)),
            reject(
                "a:hover::element { }",
                None,
                rejected("::element"),
                (1, 8, 1, 17),
            ),
            reject(
                "a,\nb > .foo::error { }",
                None,
                rejected("::error"),
                (2, 9, 2, 16),
            ),
            reject_warnings(
                concat!(
                    "/* a comment */\n",
                    "a::pseudo, /* a comment */\n",
                    "a::pseudo,\n",
                    "/* a comment */\n",
                    "a::pseudo\n",
                    "{ }"
                ),
                None,
                vec![
                    (rejected("::pseudo"), (2, 2, 2, 10)),
                    (rejected("::pseudo"), (3, 2, 3, 10)),
                    (rejected("::pseudo"), (5, 2, 5, 10)),
                ],
            ),
        ];

        Tester::new(NAME, json!(true), pass, fail).test();
    }

    #[test]
    fn scss_interpolation() {
        let pass = [
            "::#{$variable} {}",
            "::#{$VARIABLE} {}",
            "a::#{$variable} {}",
        ];
        let fail = [];

        Tester::new(NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn ignore_pseudo_elements() {
        let config = json!([
            true,
            {
                "ignorePseudoElements": ["pseudo", "/^my-/", "/foo/i"]
            }
        ]);

        let pass = [
            "a:before { }",
            "a::before { }",
            "a::pseudo { }",
            "a::my-pseudo { }",
            "a::FOO-pseudo { }",
        ];

        let fail = [
            reject_start("a::element { }", None, rejected("::element"), (1, 2)),
            reject_start("a::pSeUdO { }", None, rejected("::pSeUdO"), (1, 2)),
            reject_start("a::PSEUDO { }", None, rejected("::PSEUDO"), (1, 2)),
            reject_start(
                "a::MY-other-pseudo { }",
                None,
                rejected("::MY-other-pseudo"),
                (1, 2),
            ),
            reject_start(
                "a::not-my-pseudo { }",
                None,
                rejected("::not-my-pseudo"),
                (1, 2),
            ),
        ];

        Tester::new(NAME, config, pass, fail).test();
    }

    #[test]
    fn known_and_nested_elements() {
        Tester::new(
            NAME,
            json!(true),
            [
                "::picker(select), ::search-text, ::SCROLL-marker, a::shadow, a:before, a::-moz-test {}",
                r".foo\:\:fake, a:contains('::fake'), [title='::fake'] {}",
            ],
            [
                reject(
                    "a:not(::Mystery) {}",
                    None,
                    "Unknown pseudo-element selector \"::Mystery\"",
                    (1, 7, 1, 16),
                ),
                reject(
                    "a::slotted(.x::bad) {}",
                    None,
                    "Unknown pseudo-element selector \"::bad\"",
                    (1, 14, 1, 19),
                ),
                reject(
                    "a:custom(::bad)::before {}",
                    None,
                    "Unknown pseudo-element selector \"::bad\"",
                    (1, 10, 1, 15),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn configured_names() {
        Tester::new(
            NAME,
            json!([true, {"ignorePseudoElements": ["pseudo", "/^my-/i"]}]),
            ["a::pseudo, a::MY-name {}"],
            [reject(
                "a::Pseudo() {}",
                None,
                "Unknown pseudo-element selector \"::Pseudo\"",
                (1, 2, 1, 10),
            )],
        )
        .test();
    }
}
