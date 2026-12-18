//! Specifies a list of allowed at-rules (`at-rule-allowed-list`).
//!
//! # Checked Constructs
//!
//! 1. **Standard syntax at-rules**: Every standard at-rule in the stylesheet is
//!    checked against the configured allowlist of literal strings and `/regex/`
//!    patterns, matched against the at-rule name **without** the leading `@`
//!    symbol. Literal strings are compared exactly (case-sensitive, vendor
//!    prefixes are not stripped).
//! 2. **Ignored non-standard constructs**: Non-standard preprocessor constructs
//!    that PostCSS represents as at-rules are ignored in accordance with
//!    Stylelint's `isStandardSyntaxAtRule`:
//!    - Blockless at-rules with empty parameters (`@content;`).
//!    - Less variable declarations (`@var: 10px;`) and detached ruleset
//!      definitions (`@detached-ruleset: { background: red; };`).
//!    - Less mixin and detached ruleset calls (`@detached-ruleset();`).
//!    - At-rules with SCSS, Less, or PostCSS interpolation in their name
//!      (`@#{$var}`, `@{var}`, `@$(var)`).
//!
//! The rule works on the raw source and never looks at the AST, so it runs once
//! per file and only when the source contains an `@` at all.
use serde_json::Value;

use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{
        OptionMatcher, options_matches, parse_primary_option_matchers,
        scan::for_each_standard_at_rule,
    },
};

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
    /// Specify a list of allowed at-rules.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/at-rule-allowed-list>
    ///
    /// ### What it does
    ///
    /// Restricts at-rules in a stylesheet to those matching the configured string or `/regex/`
    /// patterns (matched without the leading `@`), ignoring non-standard preprocessor constructs
    /// such as `@content;`, Less variables, detached ruleset calls, and interpolated at-rule names.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a subset of at-rules as a convention. For example, allow only
    /// `media`, `supports`, `font-face` and `keyframes`.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @import "path/to/file.css";
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { @extend placeholder; }
    /// ```
    "at-rule-allowed-list", restriction,
    short_description = "Specify a list of allowed at-rules.";
    #[derive(Debug, Clone)]
    pub struct AtRuleAllowedList {
        /// Compiled matchers from the rule's primary configuration option.
        allowed: Vec<OptionMatcher>,
    }
}

impl CssRule for AtRuleAllowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let primary = primary.filter(|value| is_matcher_list(value))?;
        Some(Self {
            allowed: parse_primary_option_matchers(primary),
        })
    }

    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        memchr::memchr(b'@', ctx.source.as_bytes()).is_some()
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        for_each_standard_at_rule(source, |at_rule| {
            if !options_matches(&self.allowed, at_rule.name) {
                ctx.report(Self::NAME, at_rule.span, rejected_message(at_rule.name));
            }
        });
    }
}

crate::impl_rule_runner!(AtRuleAllowedList, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{AtRuleAllowedList, rejected_message};
    use crate::rules::CssRule;
    use crate::tester::{Tester, reject, reject_warnings};

    #[test]
    fn stylelint_array_config() {
        let pass = &[
            "a { color: pink; }",
            "a { @extend %placeholder; }",
            "\n      a {\n        @extend\n        %placeholder;\n      }\n    ",
            "\n      @keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
            "\n      @Keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
            "\n      @-moz-keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
            "\n\t@-WEBKIT-KEYFRAMES name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
        ];
        let fail = &[reject(
            "\n      @mixin name () {}\n    ",
            None,
            rejected_message("mixin"),
            (2, 7, 2, 13),
        )];
        Tester::new(
            AtRuleAllowedList::NAME,
            json!(["extend", "import", "/^(-webkit-|-moz-)?keyframes$/i"]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_string_regex_config() {
        let pass = &[
            "\n      @keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
            "\n      @Keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
            "\n      @-moz-keyframes name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
            "\n\t@-WEBKIT-KEYFRAMES name {\n        from { top: 10px; }\n        to { top: 20px; }\n      }\n    ",
        ];
        let fail = &[
            reject(
                "\n      @mixin name ($p) {}\n    ",
                None,
                rejected_message("mixin"),
                (2, 7, 2, 13),
            ),
            reject(
                "@import 'path/to/file.css';",
                None,
                rejected_message("import"),
                (1, 1, 1, 8),
            ),
            reject(
                "@media screen and (max-witdh: 1000px) {}",
                None,
                rejected_message("media"),
                (1, 1, 1, 7),
            ),
        ];
        Tester::new(
            AtRuleAllowedList::NAME,
            json!("/^(-webkit-|-moz-)?keyframes$/i"),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_less_mixins_are_ignored() {
        let pass = &["\n        .mixin() { margin: 0; }\n        span { .mixin(); }\n      "];
        Tester::new(AtRuleAllowedList::NAME, json!(["keyframes"]), pass, &[])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn plain_strings_match_the_whole_name_case_sensitively() {
        Tester::new(
            AtRuleAllowedList::NAME,
            json!(["keyframes"]),
            ["@keyframes fade {}"],
            &[
                reject(
                    "@Keyframes fade {}",
                    None,
                    rejected_message("Keyframes"),
                    (1, 1, 1, 11),
                ),
                reject(
                    "@-moz-keyframes fade {}",
                    None,
                    rejected_message("-moz-keyframes"),
                    (1, 1, 1, 16),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn the_name_is_reported_as_written_in_the_source() {
        let fail = &[reject(
            "@MEDIA screen {}",
            None,
            rejected_message("MEDIA"),
            (1, 1, 1, 7),
        )];
        Tester::new(AtRuleAllowedList::NAME, json!(["keyframes"]), [], fail).test();
    }

    #[test]
    fn a_nested_at_rule_is_reported_at_its_own_position() {
        let fail = &[reject(
            "a { @extend %p; }",
            None,
            rejected_message("extend"),
            (1, 5, 1, 12),
        )];
        Tester::new(AtRuleAllowedList::NAME, json!(["keyframes"]), [], fail).test();
    }

    #[test]
    fn every_rejected_at_rule_is_reported_in_source_order() {
        let fail = &[reject_warnings(
            "@media a {}\n@import 'x';",
            None,
            vec![
                (rejected_message("media"), (1, 1, 1, 7)),
                (rejected_message("import"), (2, 1, 2, 8)),
            ],
        )];
        Tester::new(AtRuleAllowedList::NAME, json!(["keyframes"]), [], fail).test();
    }

    #[test]
    fn at_rules_in_comments_and_strings_are_not_checked() {
        let pass = &[
            "/* @media screen {} */",
            "a { content: \"@media screen {}\"; }",
            "/* 日本語コメント */ @keyframes fade { from { opacity: 0; } to { opacity: 1; } }",
        ];
        Tester::new(
            AtRuleAllowedList::NAME,
            json!(["keyframes", "import"]),
            pass,
            &[],
        )
        .test();
    }

    #[test]
    fn at_rules_followed_by_a_parenthesis_or_placed_after_a_url_are_found() {
        let fail = &[
            reject(
                "@media(min-width: 700px) {}",
                None,
                rejected_message("media"),
                (1, 1, 1, 7),
            ),
            reject(
                "@supports(display: grid) {}",
                None,
                rejected_message("supports"),
                (1, 1, 1, 10),
            ),
            reject(
                "@import url(http://example.com/a.css); @media screen {}",
                None,
                rejected_message("media"),
                (1, 40, 1, 46),
            ),
        ];
        Tester::new(
            AtRuleAllowedList::NAME,
            json!(["keyframes", "import"]),
            [],
            fail,
        )
        .test();
    }

    #[test]
    fn scss_interpolated_names_and_blockless_content_are_not_checked() {
        let pass = &[
            "@#{$var} {}",
            "@prefix-#{$var} {}",
            "@#{$var}-suffix {}",
            "// @import 'foo.css';\n@keyframes fade {}",
            "@keyframes fade { @content; }",
        ];
        Tester::new(AtRuleAllowedList::NAME, json!(["keyframes"]), pass, &[])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn scss_mixins_and_nested_imports_are_checked() {
        let fail = &[
            reject_warnings(
                "@mixin foo { @content; }",
                None,
                vec![(rejected_message("mixin"), (1, 1, 1, 7))],
            ),
            reject(
                "#{$selector} { @import 'foo.css'; }",
                None,
                rejected_message("import"),
                (1, 16, 1, 23),
            ),
        ];
        Tester::new(AtRuleAllowedList::NAME, json!(["keyframes"]), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less_variables_and_detached_rulesets_are_not_checked() {
        let pass = &[
            "@var: 10px;\na { width: @var; }",
            "@detached-ruleset: { background: red; };\n.top { @detached-ruleset(); }",
            "@{var} {}",
        ];
        Tester::new(AtRuleAllowedList::NAME, json!(["keyframes"]), pass, &[])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn an_empty_list_rejects_every_standard_at_rule() {
        let fail = &[reject(
            "@media screen {}",
            None,
            rejected_message("media"),
            (1, 1, 1, 7),
        )];
        Tester::new(
            AtRuleAllowedList::NAME,
            json!([]),
            ["a { color: red; }"],
            fail,
        )
        .test();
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
        ] {
            assert!(
                AtRuleAllowedList::from_configuration(Some(&primary), None).is_none(),
                "{primary} must not enable the rule"
            );
        }
        assert!(AtRuleAllowedList::from_configuration(None, None).is_none());
        assert!(AtRuleAllowedList::from_configuration(Some(&json!("media")), None).is_some());
        assert!(AtRuleAllowedList::from_configuration(Some(&json!(["a", "/b/i"])), None).is_some());
    }
}
