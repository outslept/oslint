use crate::lint::standard::standard_pseudo_element;
use crate::{
    context::LintContext,
    lint::semantic::AstNode,
    rules::CssRule,
    utils::{OptionMatcher, options_matches, parse_primary_option_matchers},
};
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Specify a list of allowed pseudo-element selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-pseudo-element-allowed-list>
    ///
    /// ### What it does
    ///
    /// Reports `::name` pseudo-elements whose name matches none of the strings
    /// or `/regex/` entries in the primary option. Names are matched without
    /// the leading `::`. Single-colon pseudo-classes and interpolated names
    /// (`::#{$variable}`) are ignored.
    ///
    /// ### Why is this bad?
    ///
    /// Pseudo-elements outside the list are unsupported in the target
    /// browsers or banned by a project's style guide.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code with `["before"]`:
    ///
    /// ```css
    /// a::after {}
    /// ```
    ///
    /// Examples of **correct** code with the same configuration:
    ///
    /// ```css
    /// a::before {}
    /// a:hover {}
    /// ```
    "selector-pseudo-element-allowed-list", restriction,
    short_description = "Specify a list of allowed pseudo-element selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorPseudoElementAllowedList {
        allowed: Vec<OptionMatcher>,
    }
}

pub fn reject_msg(value: &str) -> String {
    format!("Disallowed pseudo-element \"{value}\"")
}

impl CssRule for SelectorPseudoElementAllowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let primary = primary?;
        // An empty allow list is valid: it rejects every pseudo-element.
        matches!(primary, Value::String(_) | Value::Array(_)).then(|| Self {
            allowed: parse_primary_option_matchers(primary),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let Some(pseudo) = standard_pseudo_element(ctx, node) else {
            return;
        };
        if !options_matches(&self.allowed, pseudo.name) {
            ctx.report(Self::NAME, pseudo.span, reject_msg(pseudo.value));
        }
    }
}

crate::impl_rule_runner!(
    SelectorPseudoElementAllowedList,
    run = [PseudoElementSelector]
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_start, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorPseudoElementAllowedList::NAME;

    #[test]
    fn default_config() {
        let pass = [
            "a {}",
            "a:hover {}",
            "a::before {}",
            "::selection {}",
            "::-webkit-selection {}",
            "a:not(::selection) {}",
            "a::my-pseudo-element {}",
            "a::MY-other-pseudo-element {}",
            concat!(
                "/* stylelint-disable-next-line selector-pseudo-element-allowed-list */\n",
                "a::after, /* stylelint-disable-next-line selector-pseudo-element-allowed-list */\n",
                "a::after,\n",
                "/* stylelint-disable-next-line selector-pseudo-element-allowed-list */\n",
                "a::after\n",
                "{}"
            ),
        ];
        let fail = [
            reject("a::BEFORE {}", None, reject_msg("::BEFORE"), (1, 2, 1, 10)),
            reject("a::after {}", None, reject_msg("::after"), (1, 2, 1, 9)),
            reject("a::AFTER {}", None, reject_msg("::AFTER"), (1, 2, 1, 9)),
            reject("a,\nb::after {}", None, reject_msg("::after"), (2, 2, 2, 9)),
            reject(
                "a::not-my-pseudo-element {}",
                None,
                reject_msg("::not-my-pseudo-element"),
                (1, 2, 1, 25),
            ),
            reject_warnings(
                concat!(
                    "/* a comment */\n",
                    "a::after, /* a comment */\n",
                    "a::after,\n",
                    "/* a comment */\n",
                    "a::after\n",
                    "{}"
                ),
                None,
                vec![
                    (reject_msg("::after"), (2, 2, 2, 9)),
                    (reject_msg("::after"), (3, 2, 3, 9)),
                    (reject_msg("::after"), (5, 2, 5, 9)),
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
    fn regex_config() {
        let pass = ["::before {}", "::before-custom {}"];
        let fail = [
            reject_start("a::after {}", None, reject_msg("::after"), (1, 2)),
            reject_start("a::not-before {}", None, reject_msg("::not-before"), (1, 2)),
        ];
        Tester::new(RULE_NAME, json!("/^before/"), pass, fail).test();
    }

    #[test]
    fn vendor_prefix_scss() {
        let pass = ["::-moz-focus-inner {}"];
        let fail = [reject_start(
            "a::focus-inner {}",
            None,
            reject_msg("::focus-inner"),
            (1, 2),
        )];
        Tester::new(RULE_NAME, json!(["-moz-focus-inner"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn scss_interpolation() {
        let pass = [
            "::#{$variable} {}",
            "::#{$VARIABLE} {}",
            "a::#{$variable} {}",
        ];
        let fail = [reject_start(
            "a::after {}",
            None,
            reject_msg("::after"),
            (1, 2),
        )];
        Tester::new(RULE_NAME, json!(["before"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
