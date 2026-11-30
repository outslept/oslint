//! Specify a list of allowed pseudo-element selectors (`selector-pseudo-element-allowed-list`).
//!
//! # Checked Constructs
//!
//! - Standard qualified rule selectors containing double-colon (`::`)
//!   pseudo-elements.
//! - Reports `::` pseudo-element selectors (`::before`, `::selection`,
//!   `::-webkit-selection`, etc.) whose name does not match any entry in the
//!   configured allowed list. Single-colon pseudo-classes and non-standard
//!   interpolated selectors (`::#{$variable}`) are ignored.

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, for_each_rule_pseudo_element, options_matches, parse_primary_option_matchers,
    },
};
use oxc_css_parser::ast::QualifiedRule;

crate::define_stx_lint! {
    /// Restricts pseudo-element selectors to a configured allow list.
    ///
    /// Configure the primary option with a string or array of strings; each
    /// entry may be a literal name without colons (such as `"before"`) or a
    /// regex (such as `"/^-(moz|webkit)-/"`). Single-colon pseudo-classes are
    /// ignored.
    ///
    /// With `["before"]`, `::after` is disallowed:
    ///
    /// ```css
    /// a::after { content: ""; }
    /// ```
    "selector-pseudo-element-allowed-list", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorPseudoElementAllowedList {
        /// Allowed pseudo-element name or regex matchers.
        allowed: Vec<OptionMatcher>,
    }
}

impl SelectorPseudoElementAllowedList {
    /// Constructs the rule from the primary configuration value.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            allowed: parse_primary_option_matchers(primary),
        }
    }
}

/// Formats the diagnostic message for a disallowed pseudo-element selector.
#[inline]
#[must_use]
pub fn reject_msg(value: &str) -> String {
    format!("Disallowed pseudo-element \"{value}\"")
}

impl Rule for SelectorPseudoElementAllowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        for_each_rule_pseudo_element(ctx.source, rule, |span, value, name| {
            if !options_matches(&self.allowed, name) {
                ctx.report(self.name(), span, reject_msg(value));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_start, reject_warnings};
    use serde_json::json;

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
            "selector-pseudo-element-allowed-list",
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

        Tester::new(
            "selector-pseudo-element-allowed-list",
            json!("/^before/"),
            pass,
            fail,
        )
        .test();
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

        Tester::new(
            "selector-pseudo-element-allowed-list",
            json!(["-moz-focus-inner"]),
            pass,
            fail,
        )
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

        Tester::new(
            "selector-pseudo-element-allowed-list",
            json!(["before"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
