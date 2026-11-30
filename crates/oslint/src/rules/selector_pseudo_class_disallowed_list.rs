//! Specify a list of disallowed pseudo-class selectors (`selector-pseudo-class-disallowed-list`).
//!
//! # Checked Constructs
//!
//! - Standard qualified rule selectors, unknown qualified rules, and `@page`
//!   at-rule preludes.
//! - Reports single-colon pseudo-class selectors (`:hover`, `:not(...)`,
//!   `:-webkit-any(...)`, etc.) whose name matches any entry in the configured
//!   disallowed list. Double-colon pseudo-elements (`::before`) and
//!   non-standard/interpolated selectors are ignored.

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, for_each_at_page_pseudo_class, for_each_selector_pseudo_class,
        is_standard_syntax_rule, options_matches, parse_primary_option_matchers,
    },
};
use oxc_css_parser::ast::{AtRule, QualifiedRule, Stylesheet, UnknownQualifiedRule};

crate::define_stx_lint! {
    /// Disallows pseudo-class selectors matching a configured list.
    ///
    /// Configure the primary option with a string or array of strings; each
    /// entry may be a literal name (such as `"hover"`) or a regex (such as
    /// `"/^nth-/"`). Pseudo-elements (`::before`) are ignored, and `@page`
    /// pseudo-classes are checked.
    ///
    /// With `["hover"]`, `:hover` is reported:
    ///
    /// ```css
    /// a:hover { color: pink; }
    /// ```
    "selector-pseudo-class-disallowed-list", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorPseudoClassDisallowedList {
        /// Disallowed pseudo-class name or regex matchers.
        disallowed: Vec<OptionMatcher>,
    }
}

impl SelectorPseudoClassDisallowedList {
    /// Constructs the rule from the primary configuration value.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            disallowed: parse_primary_option_matchers(primary),
        }
    }

    fn check<'a>(&self, raw: &'a str, base: u32, ctx: &mut LintContext<'a>) {
        for_each_selector_pseudo_class(raw, base, |span, value, name| {
            if options_matches(&self.disallowed, name) {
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

impl Rule for SelectorPseudoClassDisallowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(&self, ast: &Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        if ast.statements.is_empty()
            && let Some(brace) = ctx.source.find('{')
        {
            self.check(&ctx.source[..brace], 0, ctx);
        }
    }

    fn check_qualified_rule<'a>(&self, rule: &QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if !is_standard_syntax_rule(ctx.source, rule) {
            return;
        }
        let span = rule.selector.span;
        let raw = &ctx.source[span.start as usize..span.end as usize];
        self.check(raw, span.start, ctx);
    }

    fn check_unknown_qualified_rule<'a>(
        &self,
        rule: &UnknownQualifiedRule<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        let span = rule.prelude.span;
        let raw = &ctx.source[span.start as usize..span.end as usize];
        self.check(raw, span.start, ctx);
    }

    fn check_at_rule<'a>(&self, at_rule: &AtRule<'a>, ctx: &mut LintContext<'a>) {
        for_each_at_page_pseudo_class(ctx.source, at_rule, |span, value, name| {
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
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            concat!(
                "/* stylelint-disable-next-line selector-pseudo-class-disallowed-list */\n",
                ":focus, /* stylelint-disable-next-line selector-pseudo-class-disallowed-list */\n",
                ":focus,\n",
                "/* stylelint-disable-next-line selector-pseudo-class-disallowed-list */\n",
                ":focus\n",
                "{}"
            ),
        ];

        let fail = [
            reject("a:focus {}", None, reject_msg(":focus"), (1, 2, 1, 8)),
            reject("a,\n:global {}", None, reject_msg(":global"), (2, 1, 2, 8)),
            reject(
                "input:-ms-input-placeholder {}",
                None,
                reject_msg(":-ms-input-placeholder"),
                (1, 6, 1, 28),
            ),
            reject(
                "a:not(::selection) {}",
                None,
                reject_msg(":not"),
                (1, 2, 1, 6),
            ),
            reject("a:has(> img) {}", None, reject_msg(":has"), (1, 2, 1, 6)),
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
            "selector-pseudo-class-disallowed-list",
            json!([
                "focus",
                "global",
                "/^(-ms-)?input-placeholder$/",
                "not",
                "nth-last-child",
                "has"
            ]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn regex_string_config() {
        let pass = ["a {}", "a:first-child() {}", "a:nth-LAST-child(5) {}"];
        let fail = [
            reject(
                "a:last-child {}",
                None,
                reject_msg(":last-child"),
                (1, 2, 1, 13),
            ),
            reject(
                "a:last-of-child {}",
                None,
                reject_msg(":last-of-child"),
                (1, 2, 1, 16),
            ),
        ];

        Tester::new(
            "selector-pseudo-class-disallowed-list",
            json!("/^last/"),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn regex_config() {
        let pass = ["a {}"];
        let fail = [reject(
            "a:last-child {}",
            None,
            reject_msg(":last-child"),
            (1, 2, 1, 13),
        )];

        Tester::new(
            "selector-pseudo-class-disallowed-list",
            json!("/^last/"),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn page_at_rule_config() {
        let pass = ["@media all {}", "@page {}", "@page :blank {}"];
        let fail = [
            reject("@page :first {}", None, reject_msg(":first"), (1, 7, 1, 13)),
            reject(
                "@page  qux:first {}",
                None,
                reject_msg(":first"),
                (1, 11, 1, 17),
            ),
        ];

        Tester::new(
            "selector-pseudo-class-disallowed-list",
            json!(["first"]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn page_at_rule_scss() {
        let pass = ["@page #{$foo} {}"];
        let fail = [];

        Tester::new(
            "selector-pseudo-class-disallowed-list",
            json!(["first"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn functional_pseudo_classes_regex() {
        let pass = ["a:focus {}"];
        let fail = [
            reject("a:not() {}", None, reject_msg(":not"), (1, 2, 1, 6)),
            reject_warnings(
                "body:not(div):has(span) {}",
                None,
                vec![
                    (reject_msg(":not"), (1, 5, 1, 9)),
                    (reject_msg(":has"), (1, 14, 1, 18)),
                ],
            ),
            reject(
                "body:nt(div):not(span) {}",
                None,
                reject_msg(":not"),
                (1, 13, 1, 17),
            ),
            reject("a:has() {}", None, reject_msg(":has"), (1, 2, 1, 6)),
            reject(
                "a:matches() {}",
                None,
                reject_msg(":matches"),
                (1, 2, 1, 10),
            ),
        ];

        Tester::new(
            "selector-pseudo-class-disallowed-list",
            json!(["/(not|matches|has)/"]),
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
            "selector-pseudo-class-disallowed-list",
            json!(["variable"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
