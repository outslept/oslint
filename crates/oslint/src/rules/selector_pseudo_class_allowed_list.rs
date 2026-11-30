//! Specify a list of allowed pseudo-class selectors (`selector-pseudo-class-allowed-list`).
//!
//! # Checked Constructs
//!
//! - Standard qualified rule selectors and `@page` at-rule preludes.
//! - Reports single-colon pseudo-class selectors (`:hover`, `:not(...)`,
//!   `:-webkit-any(...)`, etc.) whose name does not match any entry in the
//!   configured allowed list. Double-colon pseudo-elements (`::before`) and
//!   non-standard/interpolated selectors are ignored.

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, for_each_at_page_pseudo_class, for_each_selector_pseudo_class,
        is_standard_syntax_rule, options_matches, parse_primary_option_matchers,
    },
};
use oxc_css_parser::ast::{AtRule, QualifiedRule};

crate::define_stx_lint! {
    /// Restricts pseudo-class selectors to a configured allow list.
    ///
    /// Configure the primary option with a string or array of strings; each
    /// entry may be a literal name (such as `"hover"`) or a regex (such as
    /// `"/^nth-/"`). Pseudo-elements (`::before`) are ignored, and `@page`
    /// pseudo-classes are checked.
    ///
    /// With `["hover"]`, `:focus` is disallowed:
    ///
    /// ```css
    /// a:focus { color: pink; }
    /// ```
    "selector-pseudo-class-allowed-list", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorPseudoClassAllowedList {
        /// Allowed pseudo-class name or regex matchers.
        allowed: Vec<OptionMatcher>,
    }
}

impl SelectorPseudoClassAllowedList {
    /// Constructs the rule from the primary configuration value.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            allowed: parse_primary_option_matchers(primary),
        }
    }

    fn check<'a>(&self, raw: &'a str, base: u32, ctx: &mut LintContext<'a>) {
        for_each_selector_pseudo_class(raw, base, |span, value, name| {
            if !options_matches(&self.allowed, name) {
                ctx.report(self.name(), span, reject_msg(value));
            }
        });
    }
}

/// Formats the diagnostic message for a disallowed pseudo-class selector.
#[inline]
#[must_use]
pub fn reject_msg(value: &str) -> String {
    format!("Disallowed pseudo-class \"{value}\"")
}

impl Rule for SelectorPseudoClassAllowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if !is_standard_syntax_rule(ctx.source, rule) {
            return;
        }
        let span = rule.selector.span;
        let raw = &ctx.source[span.start as usize..span.end as usize];
        self.check(raw, span.start, ctx);
    }

    fn check_at_rule<'a>(&self, at_rule: &AtRule<'a>, ctx: &mut LintContext<'a>) {
        for_each_at_page_pseudo_class(ctx.source, at_rule, |span, value, name| {
            if !options_matches(&self.allowed, name) {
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
            reject("a:HOVER {}", None, reject_msg(":HOVER"), (1, 2, 1, 8)),
            reject(
                "a:-MOZ-PLACEholder {}",
                None,
                reject_msg(":-MOZ-PLACEholder"),
                (1, 2, 1, 19),
            ),
            reject("a:focus {}", None, reject_msg(":focus"), (1, 2, 1, 8)),
            reject(
                "div:nth-LAST-child {}",
                None,
                reject_msg(":nth-LAST-child"),
                (1, 4, 1, 19),
            ),
            reject("a,\n:global {}", None, reject_msg(":global"), (2, 1, 2, 8)),
            reject(
                "input:-ms-input-placeholder {}",
                None,
                reject_msg(":-ms-input-placeholder"),
                (1, 6, 1, 28),
            ),
            reject(
                "input:-Ms-INPUT-placeholder {}",
                None,
                reject_msg(":-Ms-INPUT-placeholder"),
                (1, 6, 1, 28),
            ),
            reject(
                "a:not(::selection) {}",
                None,
                reject_msg(":not"),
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
                    (reject_msg(":focus"), (2, 1, 2, 7)),
                    (reject_msg(":focus"), (3, 1, 3, 7)),
                    (reject_msg(":focus"), (5, 1, 5, 7)),
                ],
            ),
        ];

        Tester::new(
            "selector-pseudo-class-allowed-list",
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
        let pass = ["a {}", "a:nth-child(5) {}", "a:nth-LAST-child {}"];
        let fail = [reject(
            "a:hover {}",
            None,
            reject_msg(":hover"),
            (1, 2, 1, 8),
        )];

        Tester::new(
            "selector-pseudo-class-allowed-list",
            json!("/^nth/"),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn single_element_array_config() {
        let pass = ["a:-moz-first-node {}"];
        let fail = [reject(
            "a:first-node {}",
            None,
            reject_msg(":first-node"),
            (1, 2, 1, 13),
        )];

        Tester::new(
            "selector-pseudo-class-allowed-list",
            json!(["-moz-first-node"]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn page_at_rule_and_regex_config() {
        let pass = ["a {}", "@page foo {}", "@page :nth(1) {}"];
        // Note: `@page:blank:first {}` is marked `skip: true` in Stylelint's test suite.
        let fail = [
            reject("a:hover {}", None, reject_msg(":hover"), (1, 2, 1, 8)),
            reject("@page :first {}", None, reject_msg(":first"), (1, 7, 1, 13)),
            reject("@page\n:first {}", None, reject_msg(":first"), (2, 1, 2, 7)),
        ];

        Tester::new(
            "selector-pseudo-class-allowed-list",
            json!("/^nth/"),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn scss_interpolation() {
        let pass = [":#{$variable} {}", ":#{$VARIABLE} {}", "a:#{$variable} {}"];
        let fail = [];

        Tester::new(
            "selector-pseudo-class-allowed-list",
            json!(["hover"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
