//! Specifies a list of disallowed property and value pairs within declarations
//! (`declaration-property-value-disallowed-list`).
//!
//! # Checked Constructs
//!
//! 1. **Declaration property and value pairs**: Finds all configured property
//!    keys (literal strings or `/regex/` patterns) that match a declaration's
//!    property name.
//! 2. **Union of matching property entries**: Reports the declaration value
//!    (excluding `!important`) if it matches any disallowed value string or
//!    `/regex/` pattern under any matching property entry.

use serde_json::Value;

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{OptionMatcher, check_declaration_property_value, parse_property_matcher_entries},
};

crate::define_oxstyle_rule! {
    /// Disallows specified declaration values for configured properties.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/declaration-property-value-disallowed-list>
    ///
    /// ### What it does
    ///
    /// The primary option maps property names or `/regex/` patterns to a
    /// value matcher or an array of matchers. Use literal strings or
    /// `/regex/` patterns. A literal matches the whole value, not individual
    /// tokens. The rule reports a value that matches any applicable entry.
    ///
    /// With `{"color": "red"}`:
    ///
    /// ```css
    /// a { color: pink; } /* passes */
    /// a { color: red; } /* reported */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, disallow `none` and `0` for
    /// `outline`, which
    /// [remove the focus indicator](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Properties/outline#accessibility);
    /// `0` for `border` in favor of `none`; `justify` for `text-align`, which
    /// [spaces words unevenly](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Properties/text-align#accessibility);
    /// `/all/` for `/^transition/` to avoid transitioning everything.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { position: fixed; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { position: relative; }
    /// ```
    "declaration-property-value-disallowed-list", restriction,
    short_description = "Specify a list of disallowed property and value pairs within declarations";

    #[derive(Debug, Default, Clone)]
    pub struct DeclarationPropertyValueDisallowedList {
        /// Configured property matchers paired with their disallowed value matchers.
        entries: Vec<(OptionMatcher, Vec<OptionMatcher>)>,
    }
}

impl DeclarationPropertyValueDisallowedList {
    /// Creates a rule instance from the primary configuration option.
    #[must_use]
    pub fn from_config(primary: &Value) -> Option<Self> {
        Some(Self {
            entries: parse_property_matcher_entries(primary)?,
        })
    }
}

/// Formats the diagnostic message when a declaration value is in the disallowed list.
#[must_use]
pub fn rejected_message(property: &str, value: &str) -> String {
    format!("Disallowed value \"{value}\" for property \"{property}\"")
}

impl CssRule for DeclarationPropertyValueDisallowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        Self::from_config(primary?)
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        if let Some((prop, value, value_span)) = check_declaration_property_value(
            ctx.source,
            decl,
            &self.entries,
            /* is_allowed_list */ false,
        ) {
            ctx.report(Self::NAME, value_span, rejected_message(prop, value));
        }
    }
}

crate::impl_rule_runner!(DeclarationPropertyValueDisallowedList, run = [Declaration]);

#[cfg(test)]
mod tests {
    use super::rejected_message;
    use crate::tester::{Tester, reject, reject_message, reject_messages};
    use serde_json::json;

    const RULE_NAME: &str = "declaration-property-value-disallowed-list";

    #[test]
    fn default_config() {
        let pass = [
            "a { color: pink; }",
            "a { color: lightgreen; }",
            "a { text-transform: lowercase; }",
            "a { transform: matrix(1.0, 2.0, 3.0, 4.0, 5.0, 6.0) translate(12px, 50%); }",
            "a { -webkit-transform: matrix(1.0, 2.0, 3.0, 4.0, 5.0, 6.0) translate(12px, 50%); }",
            "a { color: /* red */ pink; }",
            "a::before { color: \"red\"}",
            "a { color: $red; }",
            "a { color: --some-red; }",
            "a { color: darkseagreen }",
        ];
        let fail = [
            reject(
                "a { color: red; }",
                None,
                rejected_message("color", "red"),
                (1, 12, 1, 15),
            ),
            reject(
                "a { color: green }",
                None,
                rejected_message("color", "green"),
                (1, 12, 1, 17),
            ),
            reject(
                "a { text-transform: uppercase; }",
                None,
                rejected_message("text-transform", "uppercase"),
                (1, 21, 1, 30),
            ),
            reject(
                "a { transform: scale3d(1, 2, 3) }",
                None,
                rejected_message("transform", "scale3d(1, 2, 3)"),
                (1, 16, 1, 32),
            ),
            reject(
                "a { -webkit-transform: scale3d(1, 2, 3) }",
                None,
                rejected_message("-webkit-transform", "scale3d(1, 2, 3)"),
                (1, 24, 1, 40),
            ),
            reject(
                "a { color: seagreen }",
                None,
                rejected_message("color", "seagreen"),
                (1, 12, 1, 20),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([{
                "text-transform": "uppercase",
                "/^(-webkit-)?transform$/": ["/scale3d/", "/rotate3d/", "/translate3d/"],
                "color": ["red", "green", "blue", "/^sea/"],
            }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn animation_units() {
        let pass = [
            "a { animation: foo 1s linear; }",
            "a { -webkit-animation: foo 1s linear; }",
            "a { animation-timing-function: linear; }",
            "a { -webkit-animation-timing-function: linear; }",
        ];
        let fail = [
            reject_message(
                "a { animation: foo 1s ease-in-out; }",
                None,
                rejected_message("animation", "foo 1s ease-in-out"),
            ),
            reject_message(
                "a { -webkit-animation: foo 1s ease-in-out; }",
                None,
                rejected_message("-webkit-animation", "foo 1s ease-in-out"),
            ),
            reject_message(
                "a { animation-timing-function: ease-in-out; }",
                None,
                rejected_message("animation-timing-function", "ease-in-out"),
            ),
            reject_message(
                "a { -webkit-animation-timing-function: ease-in-out; }",
                None,
                rejected_message("-webkit-animation-timing-function", "ease-in-out"),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([{
                "/^(-webkit-)?animation/": ["/ease/"],
            }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn animation_units_regex() {
        let pass = ["a { animation: foo 1s linear; }"];
        let fail = [
            reject_message(
                "a { animation: foo 1s ease-in-out; }",
                None,
                rejected_message("animation", "foo 1s ease-in-out"),
            ),
            reject_message(
                "a { -webkit-animation: foo 1s ease-in-out; }",
                None,
                rejected_message("-webkit-animation", "foo 1s ease-in-out"),
            ),
            reject_message(
                "a { animation-timing-function: ease-in-out; }",
                None,
                rejected_message("animation-timing-function", "ease-in-out"),
            ),
            reject_message(
                "a { -webkit-animation-timing-function: ease-in-out; }",
                None,
                rejected_message("-webkit-animation-timing-function", "ease-in-out"),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([{
                "/^(-webkit-)?animation/": ["/ease/"],
            }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn irrelevant_css() {
        Tester::new(
            RULE_NAME,
            json!({"position": ["fixed"]}),
            ["a { font-size: 1em; }"],
            [],
        )
        .test();
    }

    #[test]
    fn wildcard_property() {
        let fail = [reject_messages(
            "a { color: rebeccapurple; background-color: none; }",
            None,
            vec![
                rejected_message("color", "rebeccapurple"),
                rejected_message("background-color", "none"),
            ],
        )];
        Tester::new(
            RULE_NAME,
            json!({"/.*/": ["rebeccapurple"], "background-color": ["none"]}),
            [],
            fail,
        )
        .test();
    }

    #[test]
    fn overlapping_patterns_important_and_regex_flags() {
        let pass = ["a { color: pink !important; }", "a { display: block; }"];
        let fail = [
            reject(
                "a { background-color: rebeccapurple; }",
                None,
                rejected_message("background-color", "rebeccapurple"),
                (1, 23, 1, 36),
            ),
            reject(
                "a { color: RED !important; }",
                None,
                rejected_message("color", "RED"),
                (1, 12, 1, 15),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([{
                "/.*/": ["rebeccapurple", "/^red$/i"],
                "background-color": ["none"],
                "display": [],
            }]),
            pass,
            fail,
        )
        .test();
    }
}
