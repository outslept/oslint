//! Specifies a list of disallowed at-rules (`at-rule-disallowed-list`).
//!
//! # Checked Constructs
//!
//! 1. Standard-syntax CSS and SCSS at-rules at the root level or nested inside style and
//!    at-rule blocks.
//! 2. At-rule names (without the leading `@`) are matched against the configured primary
//!    option list using `matchesStringOrRegExp` (exact case-sensitive string comparison or
//!    regular expression matching).
//! 3. Non-standard preprocessor constructs—such as Less variable definitions (`@var: 10px`),
//!    Less detached rulesets and mixin calls (`@mixin()`), parameterless blockless directives
//!    (`@content;`), and at-rules with interpolated names (`@#{$var}`, `@prefix-#{$var}`)—are
//!    ignored via `isStandardSyntaxAtRule`.

use oxc_css_parser::ast::Stylesheet;

use crate::config::RuleSetting;
use crate::context::LintContext;
use crate::rules::Rule;
use crate::utils::scan::for_each_standard_at_rule;
use crate::utils::{OptionMatcher, options_matches, parse_primary_option_matchers};

crate::define_stx_lint! {
    /// Specifies a list of disallowed at-rules.
    ///
    /// Reports any standard-syntax at-rule whose name (without the leading `@`) matches one
    /// of the strings or regular expressions configured in the primary option.
    "at-rule-disallowed-list", restriction,
    short_description = "Specify a list of disallowed at-rules.";
    #[derive(Debug, Default)]
    pub struct AtRuleDisallowedList {
        /// Compiled matchers for disallowed at-rule names (without the leading `@`).
        disallowed: Vec<OptionMatcher>,
    }
}

impl AtRuleDisallowedList {
    /// Creates a new [`AtRuleDisallowedList`] rule instance from the given
    /// [`RuleSetting`].
    ///
    /// Returns `None` if no valid disallowed matchers are configured.
    #[must_use]
    pub fn from_setting(setting: &RuleSetting) -> Option<Self> {
        let disallowed = parse_primary_option_matchers(&setting.primary);
        if disallowed.is_empty() {
            return None;
        }
        Some(Self { disallowed })
    }
}

/// Formats the diagnostic message when an `at_rule` (including the leading
/// `@`) matches the disallowed list.
#[inline]
#[must_use]
fn rejected_message(at_rule: &str) -> String {
    format!("Disallowed at-rule \"{at_rule}\"")
}

impl Rule for AtRuleDisallowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        for_each_standard_at_rule(ctx.source, |at_rule| {
            if options_matches(&self.disallowed, at_rule.name) {
                ctx.report(Self::NAME, at_rule.span, rejected_message(at_rule.at_name));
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
    fn array_config() {
        let pass = vec!["a { color: pink; }", "@mixin name ($p) {}"];
        let fail = vec![
            reject(
                "a { @extend %placeholder; }",
                None,
                rejected_message("@extend"),
                (1, 5, 1, 12),
            ),
            reject(
                "\n      a {\n        @extend\n        %placeholder;\n      }\n    ",
                None,
                rejected_message("@extend"),
                (3, 9, 3, 16),
            ),
            reject(
                "\n      @keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
                None,
                rejected_message("@keyframes"),
                (2, 7, 2, 17),
            ),
            reject(
                "\n      @Keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
                None,
                rejected_message("@Keyframes"),
                (2, 7, 2, 17),
            ),
            reject(
                "\n      @-moz-keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
                None,
                rejected_message("@-moz-keyframes"),
                (2, 7, 2, 22),
            ),
            reject(
                "\n      @-WEBKIT-KEYFRAMES name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
                None,
                rejected_message("@-WEBKIT-KEYFRAMES"),
                (2, 7, 2, 25),
            ),
        ];

        Tester::new(
            AtRuleDisallowedList::NAME,
            json!(["extend", "supports", "/^(-webkit-|-moz-)?keyframes$/i"]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn string_regex_config() {
        let pass = vec!["a { color: pink; }", "@mixin name ($p) {}"];
        let fail = vec![
            reject(
                "\n      @keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
                None,
                rejected_message("@keyframes"),
                (2, 7, 2, 17),
            ),
            reject(
                "\n      @Keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
                None,
                rejected_message("@Keyframes"),
                (2, 7, 2, 17),
            ),
            reject(
                "\n      @-moz-keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
                None,
                rejected_message("@-moz-keyframes"),
                (2, 7, 2, 22),
            ),
            reject(
                "\n      @-WEBKIT-KEYFRAMES name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
                None,
                rejected_message("@-WEBKIT-KEYFRAMES"),
                (2, 7, 2, 25),
            ),
        ];

        Tester::new(
            AtRuleDisallowedList::NAME,
            json!("/^(-webkit-|-moz-)?keyframes$/i"),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn less_syntax() {
        let pass =
            vec!["\n        .keyframes() { margin: 0; }\n        span { .keyframes(); }\n      "];
        let fail = vec![];

        Tester::new(
            AtRuleDisallowedList::NAME,
            json!(["keyframes"]),
            &pass,
            &fail,
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn single_string_option_and_case_sensitivity() {
        let pass = vec![
            "@media (min-width: 700px) { a { color: red; } }",
            "@IMPORT \"foo.css\";",
        ];
        let fail = vec![reject(
            "@import \"foo.css\";",
            None,
            rejected_message("@import"),
            (1, 1, 1, 8),
        )];

        Tester::new(AtRuleDisallowedList::NAME, json!("import"), &pass, &fail).test();
    }

    #[test]
    fn less_variables_and_interpolated_at_rules() {
        let pass = vec![
            "@keyframes: 10px;\n.box { margin: @keyframes; }",
            "@{keyframes} { .box { margin: 0; } }",
        ];
        let fail = vec![reject(
            "@keyframes fade { from { opacity: 0; } to { opacity: 1; } }",
            None,
            rejected_message("@keyframes"),
            (1, 1, 1, 11),
        )];

        Tester::new(
            AtRuleDisallowedList::NAME,
            json!(["keyframes"]),
            &pass,
            &fail,
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn scss_interpolation_and_content_directive() {
        let pass = vec![
            "@#{$keyframes} { a { color: red; } }",
            "@prefix-#{$keyframes} { a { color: red; } }",
            "@mixin box { @content; }",
            "// @extend %placeholder;\na { color: red; }",
        ];
        let fail = vec![
            reject(
                "a { @extend %#{$placeholder}; }",
                None,
                rejected_message("@extend"),
                (1, 5, 1, 12),
            ),
            reject(
                "@media #{$query} { a { color: red; } }",
                None,
                rejected_message("@media"),
                (1, 1, 1, 7),
            ),
        ];

        Tester::new(
            AtRuleDisallowedList::NAME,
            json!(["extend", "media", "content", "keyframes", "prefix-"]),
            &pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn utf8_comments_strings_and_immediate_parens() {
        let pass = vec!["/* @extend %foo; */ a { content: \"@supports (display: grid)\"; }"];
        let fail = vec![reject_warnings(
            "/* Привет мир 🎨 */ @supports(display: grid) { a { content: \"✓\"; @extend %foo; } }",
            None,
            vec![
                (rejected_message("@supports"), (1, 20, 1, 29)),
                (rejected_message("@extend"), (1, 65, 1, 72)),
            ],
        )];

        Tester::new(
            AtRuleDisallowedList::NAME,
            json!(["extend", "supports"]),
            &pass,
            &fail,
        )
        .test();
    }
}
