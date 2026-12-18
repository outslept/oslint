//! Specifies a list of disallowed at-rules (`at-rule-disallowed-list`).
//!
//! # Checked Constructs
//!
//! 1. Standard-syntax CSS and SCSS at-rules at the root level or nested inside style and
//!    at-rule blocks.
//! 2. At-rule names (without the leading `@`) are matched against the configured primary
//!    option list using `matchesStringOrRegExp` (exact case-sensitive string comparison or
//!    regular expression matching).
//! 3. Non-standard preprocessor constructs (such as Less variable definitions (`@var: 10px`),
//!    Less detached rulesets and mixin calls (`@mixin()`), parameterless blockless directives
//!    (`@content;`), and at-rules with interpolated names (`@#{$var}`, `@prefix-#{$var}`))
//!    are ignored via `isStandardSyntaxAtRule`.
//!
//! The rule works on the raw source and never looks at the AST, so it runs once per
//! file, and only when the source contains an `@` and the list is not empty.
use serde_json::Value;

use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{
        OptionMatcher, options_matches, parse_primary_option_matchers,
        scan::for_each_standard_at_rule,
    },
};

/// Formats the diagnostic message for the at-rule `name` (given without the leading `@`).
#[inline]
#[must_use]
fn rejected_message(name: &str) -> String {
    format!("Disallowed at-rule \"@{name}\"")
}

/// A primary option is valid when it is a string or an array of strings
/// (Stylelint: `possible: [isString, isRegExp]`, regular expressions are
/// written as `/…/flags` strings in JSON).
fn is_matcher_list(primary: &Value) -> bool {
    match primary {
        Value::String(_) => true,
        Value::Array(items) => items.iter().all(Value::is_string),
        _ => false,
    }
}

crate::define_oxstyle_rule! {
    /// Specifies a list of disallowed at-rules.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/at-rule-disallowed-list>
    ///
    /// ### What it does
    ///
    /// Reports any standard-syntax at-rule whose name (without the leading `@`) matches one
    /// of the strings or regular expressions configured in the primary option.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, disallow `import` if you use a
    /// bundler; `keyframes` if you use an animation library.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { @extend placeholder; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @import "path/to/file.css";
    /// ```
    "at-rule-disallowed-list", restriction,
    short_description = "Specify a list of disallowed at-rules.";
    #[derive(Debug, Clone)]
    pub struct AtRuleDisallowedList {
        /// Compiled matchers for disallowed at-rule names (without the leading `@`).
        disallowed: Vec<OptionMatcher>,
    }
}

impl CssRule for AtRuleDisallowedList {
    /// An empty list is valid in Stylelint but can never report anything, so it
    /// is treated like a disabled rule.
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let primary = primary.filter(|value| is_matcher_list(value))?;
        let disallowed = parse_primary_option_matchers(primary);
        if disallowed.is_empty() {
            return None;
        }
        Some(Self { disallowed })
    }

    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        memchr::memchr(b'@', ctx.source.as_bytes()).is_some()
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        for_each_standard_at_rule(source, |at_rule| {
            if options_matches(&self.disallowed, at_rule.name) {
                ctx.report(Self::NAME, at_rule.span, rejected_message(at_rule.name));
            }
        });
    }
}

crate::impl_rule_runner!(AtRuleDisallowedList, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{AtRuleDisallowedList, rejected_message};
    use crate::rules::CssRule;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = AtRuleDisallowedList::NAME;

    #[test]
    fn stylelint_array_config() {
        let pass = &["a { color: pink; }", "@mixin name ($p) {}"];
        let fail = &[
            reject(
                "a { @extend %placeholder; }",
                None,
                rejected_message("extend"),
                (1, 5, 1, 12),
            ),
            reject(
                "\n      a {\n        @extend\n        %placeholder;\n      }\n    ",
                None,
                rejected_message("extend"),
                (3, 9, 3, 16),
            ),
            reject(
                "\n      @keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
                None,
                rejected_message("keyframes"),
                (2, 7, 2, 17),
            ),
            reject(
                "\n      @Keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
                None,
                rejected_message("Keyframes"),
                (2, 7, 2, 17),
            ),
            reject(
                "\n      @-moz-keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
                None,
                rejected_message("-moz-keyframes"),
                (2, 7, 2, 22),
            ),
            reject(
                "\n      @-WEBKIT-KEYFRAMES name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
                None,
                rejected_message("-WEBKIT-KEYFRAMES"),
                (2, 7, 2, 25),
            ),
        ];
        Tester::new(
            NAME,
            json!(["extend", "supports", "/^(-webkit-|-moz-)?keyframes$/i"]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_string_regex_config() {
        let pass = &["a { color: pink; }", "@mixin name ($p) {}"];
        let fail = &[
            reject(
                "\n      @keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
                None,
                rejected_message("keyframes"),
                (2, 7, 2, 17),
            ),
            reject(
                "\n      @Keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
                None,
                rejected_message("Keyframes"),
                (2, 7, 2, 17),
            ),
            reject(
                "\n      @-moz-keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
                None,
                rejected_message("-moz-keyframes"),
                (2, 7, 2, 22),
            ),
            reject(
                "\n      @-WEBKIT-KEYFRAMES name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
                None,
                rejected_message("-WEBKIT-KEYFRAMES"),
                (2, 7, 2, 25),
            ),
        ];
        Tester::new(NAME, json!("/^(-webkit-|-moz-)?keyframes$/i"), pass, fail).test();
    }

    #[test]
    fn stylelint_less_mixins_are_ignored() {
        let pass =
            &["\n        .keyframes() { margin: 0; }\n        span { .keyframes(); }\n      "];
        Tester::new(NAME, json!(["keyframes"]), pass, &[])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn a_plain_string_is_matched_exactly_and_case_sensitively() {
        let pass = &[
            "@media (min-width: 700px) { a { color: red; } }",
            "@IMPORT \"foo.css\";",
        ];
        let fail = &[reject(
            "@import \"foo.css\";",
            None,
            rejected_message("import"),
            (1, 1, 1, 8),
        )];
        Tester::new(NAME, json!("import"), pass, fail).test();
    }

    #[test]
    fn less_variables_and_interpolated_names_are_not_checked() {
        let pass = &[
            "@keyframes: 10px;\n.box { margin: @keyframes; }",
            "@{keyframes} { .box { margin: 0; } }",
        ];
        Tester::new(NAME, json!(["keyframes"]), pass, &[])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn a_standard_at_rule_is_still_checked_in_less() {
        let fail = &[reject(
            "@keyframes fade { from { opacity: 0; } to { opacity: 1; } }",
            None,
            rejected_message("keyframes"),
            (1, 1, 1, 11),
        )];
        Tester::new(NAME, json!(["keyframes"]), [], fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn scss_interpolated_names_and_content_are_not_checked() {
        let pass = &[
            "@#{$keyframes} { a { color: red; } }",
            "@prefix-#{$keyframes} { a { color: red; } }",
            "@mixin box { @content; }",
            "// @extend %placeholder;\na { color: red; }",
        ];
        Tester::new(
            NAME,
            json!(["extend", "media", "content", "keyframes", "prefix-"]),
            pass,
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn scss_interpolation_in_the_prelude_does_not_hide_the_at_rule() {
        let fail = &[
            reject(
                "a { @extend %#{$placeholder}; }",
                None,
                rejected_message("extend"),
                (1, 5, 1, 12),
            ),
            reject(
                "@media #{$query} { a { color: red; } }",
                None,
                rejected_message("media"),
                (1, 1, 1, 7),
            ),
        ];
        Tester::new(NAME, json!(["extend", "media"]), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn at_rules_in_comments_and_strings_are_not_checked() {
        let pass = &["/* @extend %foo; */ a { content: \"@supports (display: grid)\"; }"];
        Tester::new(NAME, json!(["extend", "supports"]), pass, &[]).test();
    }

    #[test]
    fn positions_after_multibyte_text_and_an_immediate_parenthesis_are_exact() {
        let fail = &[reject_warnings(
            "/* Привет мир 🎨 */ @supports(display: grid) { a { content: \"✓\"; @extend %foo; } }",
            None,
            vec![
                (rejected_message("supports"), (1, 20, 1, 29)),
                (rejected_message("extend"), (1, 65, 1, 72)),
            ],
        )];
        Tester::new(NAME, json!(["extend", "supports"]), [], fail).test();
    }

    #[test]
    fn an_empty_list_reports_nothing() {
        let pass = &["@media screen {}", "a { color: red; }"];
        Tester::new(NAME, json!([]), pass, &[]).test();
    }

    #[test]
    fn only_a_string_or_an_array_of_strings_enables_the_rule() {
        for primary in [
            json!(null),
            json!(true),
            json!(5),
            json!({ "a": 1 }),
            json!(["a", 1]),
            json!([["a"]]),
            json!([]),
        ] {
            assert!(
                AtRuleDisallowedList::from_configuration(Some(&primary), None).is_none(),
                "{primary} must not enable the rule"
            );
        }
        assert!(AtRuleDisallowedList::from_configuration(None, None).is_none());
        assert!(AtRuleDisallowedList::from_configuration(Some(&json!("media")), None).is_some());
        assert!(
            AtRuleDisallowedList::from_configuration(Some(&json!(["a", "/b/i"])), None).is_some()
        );
    }
}
