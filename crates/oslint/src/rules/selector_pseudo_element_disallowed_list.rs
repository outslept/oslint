//! Specify a list of disallowed pseudo-element selectors (`selector-pseudo-element-disallowed-list`).
//!
//! # Checked Constructs
//!
//! - Standard qualified rule selectors containing double-colon (`::`)
//!   pseudo-elements.
//! - Reports `::` pseudo-element selectors (`::before`, `::selection`,
//!   `::-webkit-selection`, etc.) whose name matches any entry in the
//!   configured disallowed list. Single-colon pseudo-classes and non-standard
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
    /// Disallows pseudo-element selectors matching a configured list.
    ///
    /// Configure the primary option with a string or array of strings; each
    /// entry may be a literal name without colons (such as `"before"`) or a
    /// regex (such as `"/^-(moz|webkit)-/"`). Single-colon pseudo-classes are
    /// ignored.
    ///
    /// With `["before"]`, `::before` is reported:
    ///
    /// ```css
    /// a::before { content: ""; }
    /// ```
    "selector-pseudo-element-disallowed-list", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorPseudoElementDisallowedList {
        /// Disallowed pseudo-element name or regex matchers.
        disallowed: Vec<OptionMatcher>,
    }
}

impl SelectorPseudoElementDisallowedList {
    /// Constructs the rule from the primary configuration value.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            disallowed: parse_primary_option_matchers(primary),
        }
    }
}

/// Formats the diagnostic message for a disallowed pseudo-element selector.
#[inline]
#[must_use]
pub fn reject_msg(value: &str) -> String {
    format!("Disallowed pseudo-element \"{value}\"")
}

impl Rule for SelectorPseudoElementDisallowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        for_each_rule_pseudo_element(ctx.source, rule, |span, value, name| {
            if options_matches(&self.disallowed, name) {
                ctx.report(self.name(), span, reject_msg(value));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn default_config() {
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
            "selector-pseudo-element-disallowed-list",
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

        Tester::new(
            "selector-pseudo-element-disallowed-list",
            json!("before"),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
