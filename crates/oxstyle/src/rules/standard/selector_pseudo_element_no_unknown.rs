//! Disallow unknown pseudo-element selectors.
use crate::context::LintContext;
use crate::lint::semantic::{AstKind, AstNode};
use crate::lint::standard::standard_selector_rule;
use crate::rules::CssRule;
use crate::utils::{
    OptionMatcher, PSEUDO_ELEMENTS, in_set_ignore_case, options_matches, parse_option_matchers,
    vendor_prefix,
};
use oxc_css_parser::{Span, ast::InterpolableIdent};
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Disallow unknown pseudo-element selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-pseudo-element-no-unknown>
    ///
    /// ### What it does
    ///
    /// Reports pseudo-elements written with `::` that are not part of the CSS
    /// specifications, in style rule selectors, including selectors nested in
    /// `:not()` and the like. Vendor-prefixed names are accepted. The
    /// `ignorePseudoElements` secondary option takes names without the colons or
    /// `/regex/` patterns.
    ///
    /// ### Why is this bad?
    ///
    /// A misspelled or unsupported pseudo-element makes the whole selector
    /// match nothing, and the browser drops the rule silently.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code:
    ///
    /// ```css
    /// a::unknown { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code:
    ///
    /// ```css
    /// a::before { color: pink; }
    /// ```
    ///
    /// ### Known differences from stylelint
    ///
    /// Pseudo-elements inside the arguments of functional pseudo-classes that the
    /// parser keeps as a raw token sequence (for example `:custom(::bad)`) are not
    /// checked, because they are not part of the AST.
    "selector-pseudo-element-no-unknown", correctness, recommended = true,
    short_description = "Disallow unknown pseudo-element selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorPseudoElementNoUnknown {
        ignore: Vec<OptionMatcher>,
    }
}

pub fn rejected_message(selector: &str) -> String {
    format!("Unknown pseudo-element selector \"{selector}\"")
}

impl CssRule for SelectorPseudoElementNoUnknown {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then(|| Self {
            ignore: parse_option_matchers(
                secondary.and_then(Value::as_object),
                "ignorePseudoElements",
            ),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::PseudoElementSelector(pseudo) = node.kind() else {
            return;
        };
        // Interpolated names (`::#{$x}`) are not standard syntax.
        let InterpolableIdent::Literal(name) = &pseudo.name else {
            return;
        };
        let raw = name.span.slice(ctx.source);
        if vendor_prefix(raw).is_some()
            || in_set_ignore_case(PSEUDO_ELEMENTS, raw)
            || options_matches(&self.ignore, raw)
        {
            return;
        }
        if standard_selector_rule(ctx, node).is_none() {
            return;
        }
        // The report covers `::` and the name, without arguments.
        let span = Span {
            start: pseudo.span.start,
            end: name.span.end,
        };
        ctx.report(Self::NAME, span, rejected_message(&format!("::{raw}")));
    }
}

crate::impl_rule_runner!(
    SelectorPseudoElementNoUnknown,
    run = [PseudoElementSelector]
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{FailCase, Tester, reject, reject_start, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorPseudoElementNoUnknown::NAME;

    fn rejected(selector: &str) -> String {
        rejected_message(selector)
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
            "a::part(shadow-part) { }",
            "::scroll-marker, ::scroll-marker-group, ::scroll-button(inline-end) { }",
            "::SCROLL-marker { }",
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
        Tester::new(RULE_NAME, json!(true), pass, fail).test();
    }

    #[test]
    fn scss_interpolation() {
        Tester::new(
            RULE_NAME,
            json!(true),
            [
                "::#{$variable} {}",
                "::#{$VARIABLE} {}",
                "a::#{$variable} {}",
            ],
            Vec::<FailCase>::new(),
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn ignore_pseudo_elements() {
        let config = json!([
            true,
            { "ignorePseudoElements": ["pseudo", "/^my-/", "/foo/i"] }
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
        Tester::new(RULE_NAME, config, pass, fail).test();
    }

    #[test]
    fn nested_selector_is_checked() {
        Tester::new(
            RULE_NAME,
            json!(true),
            ["a:not(::before) {}"],
            [reject(
                "a:not(::Mystery) {}",
                None,
                rejected("::Mystery"),
                (1, 7, 1, 16),
            )],
        )
        .test();
    }

    #[test]
    fn ignore_applies_to_nested_selector() {
        Tester::new(
            RULE_NAME,
            json!([true, { "ignorePseudoElements": ["Mystery"] }]),
            ["a:not(::Mystery) {}"],
            Vec::<FailCase>::new(),
        )
        .test();
    }

    #[test]
    fn slotted_argument() {
        Tester::new(
            RULE_NAME,
            json!(true),
            ["a::slotted(.x::before) {}"],
            [reject(
                "a::slotted(.x::bad) {}",
                None,
                rejected("::bad"),
                (1, 14, 1, 19),
            )],
        )
        .test();
    }

    // Documents a known difference from stylelint: the arguments of an unknown
    // functional pseudo-class are a raw token sequence that the semantic builder
    // does not walk.
    #[test]
    fn token_sequence_arguments_are_not_checked() {
        Tester::new(
            RULE_NAME,
            json!(true),
            ["a:custom(::bad)::before {}"],
            Vec::<FailCase>::new(),
        )
        .test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!(true),
            ["a::before when (@mode = huge) {}"],
            [reject(
                "a::pseudo when (@mode = huge) {}",
                None,
                rejected("::pseudo"),
                (1, 2, 1, 10),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
