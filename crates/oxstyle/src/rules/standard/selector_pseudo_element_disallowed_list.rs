use crate::lint::standard::standard_selector_rule;
use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{OptionMatcher, options_matches, parse_primary_option_matchers},
};
use oxc_css_parser::{Span, ast::InterpolableIdent};
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Disallow specified pseudo-element selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-pseudo-element-disallowed-list>
    ///
    /// ### What it does
    ///
    /// Reports `::name` pseudo-elements whose name matches a string or a
    /// `/regex/` from the primary option. Names are matched case-sensitively
    /// and without the leading `::`.
    ///
    /// ### Why is this bad?
    ///
    /// Some pseudo-elements are unsupported in the target browsers or are
    /// banned by a project's style guide.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code with `["before", "/^(-webkit-)?selection$/"]`:
    ///
    /// ```css
    /// a::before {}
    /// ::selection {}
    /// ```
    ///
    /// Examples of **correct** code with the same configuration:
    ///
    /// ```css
    /// a::after {}
    /// a:hover {}
    /// ```
    "selector-pseudo-element-disallowed-list", restriction,
    short_description = "Disallow specified pseudo-element selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorPseudoElementDisallowedList {
        disallowed: Vec<OptionMatcher>,
    }
}

pub fn reject_msg(value: &str) -> String {
    format!("Disallowed pseudo-element \"{value}\"")
}

impl CssRule for SelectorPseudoElementDisallowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let disallowed = parse_primary_option_matchers(primary?);
        (!disallowed.is_empty()).then_some(Self { disallowed })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::PseudoElementSelector(pseudo) = node.kind() else {
            return;
        };
        // Interpolated names (`::#{$x}`) are not standard syntax.
        let InterpolableIdent::Literal(ident) = &pseudo.name else {
            return;
        };
        if standard_selector_rule(ctx, node).is_none() {
            return;
        }
        // Stop at the end of the name: arguments such as `::slotted(.a)` are
        // not part of the reported value.
        let span = Span {
            start: pseudo.span.start,
            end: ident.span.end,
        };
        let Some(value) = ctx.source.get(span.start as usize..span.end as usize) else {
            return;
        };
        let Some(name) = value.strip_prefix("::") else {
            return;
        };
        if options_matches(&self.disallowed, name) {
            ctx.report(Self::NAME, span, reject_msg(value));
        }
    }
}

crate::impl_rule_runner!(
    SelectorPseudoElementDisallowedList,
    run = [PseudoElementSelector]
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorPseudoElementDisallowedList::NAME;

    #[test]
    fn stylelint_array_config() {
        let pass = [
            "a {}",
            "a:hover {}",
            "a::BEFORE {}",
            "a::after {}",
            "::first-line {}",
            "::-webkit-first-line {}",
            "a:not(::first-line) {}",
            "a::their-pseudo-element {}",
            "a::THEIR-other-pseudo-element {}",
            concat!(
                "/* stylelint-disable-next-line selector-pseudo-element-disallowed-list */\n",
                "a::before, /* stylelint-disable-next-line selector-pseudo-element-disallowed-list */\n",
                "a::before,\n",
                "/* stylelint-disable-next-line selector-pseudo-element-disallowed-list */\n",
                "a::before\n",
                "{}"
            ),
        ];
        let fail = [
            reject("a::before {}", None, reject_msg("::before"), (1, 2, 1, 10)),
            reject(
                "a,\nb::before {}",
                None,
                reject_msg("::before"),
                (2, 2, 2, 10),
            ),
            reject(
                "::selection {}",
                None,
                reject_msg("::selection"),
                (1, 1, 1, 12),
            ),
            reject(
                "::-webkit-selection {}",
                None,
                reject_msg("::-webkit-selection"),
                (1, 1, 1, 20),
            ),
            reject(
                "a:not(::selection) {}",
                None,
                reject_msg("::selection"),
                (1, 7, 1, 18),
            ),
            reject(
                "a::my-pseudo-element {}",
                None,
                reject_msg("::my-pseudo-element"),
                (1, 2, 1, 21),
            ),
            reject(
                "a::MY-OTHER-pseudo-element {}",
                None,
                reject_msg("::MY-OTHER-pseudo-element"),
                (1, 2, 1, 27),
            ),
            reject_warnings(
                concat!(
                    "/* a comment */\n",
                    "a::before, /* a comment */\n",
                    "a::before,\n",
                    "/* a comment */\n",
                    "a::before\n",
                    "{}"
                ),
                None,
                vec![
                    (reject_msg("::before"), (2, 2, 2, 10)),
                    (reject_msg("::before"), (3, 2, 3, 10)),
                    (reject_msg("::before"), (5, 2, 5, 10)),
                ],
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!(["before", "/^(-webkit-)?selection$/", "/^my/i"]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn scss_interpolation() {
        let pass = [
            "::#{$variable} {}",
            "::#{$VARIABLE} {}",
            "a::#{$variable} {}",
        ];
        let fail = [];
        Tester::new(RULE_NAME, json!("before"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn escaped_colon_is_not_a_pseudo_element() {
        let pass = [".a\\::b {}"];
        let fail = [];
        Tester::new(RULE_NAME, json!("b"), pass, fail).test();
    }
}
