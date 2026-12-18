//! Disallows unknown at-rules (`at-rule-no-unknown`).
//!
//! # Checked Constructs
//!
//! 1. Standard-syntax at-rules at the root level or nested inside style/at-rule blocks.
//! 2. Names missing from Stylelint's `atKeywords` reference set (matched
//!    case-insensitively) and without a vendor prefix (`@-webkit-keyframes`).
//! 3. Non-standard preprocessor constructs (Less variables such as `@var: 10px`, mixin
//!    calls such as `@mixin()`, parameterless blockless directives such as `@content;`,
//!    interpolated names such as `@#{$var}`) are skipped by the standard-at-rule scanner.
//!
//! Names configured in `languageOptions.syntax.atRules` are known as well.
//!
//! The `ignoreAtRules` secondary option is matched against the name as written
//! (case-sensitively), exactly like Stylelint's `optionsMatches`.

use memchr::memchr;
use serde_json::Value;

use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{
        options::{OptionMatcher, options_matches, parse_option_matchers},
        reference::{AT_KEYWORDS, in_set_ignore_case},
        scan::for_each_standard_at_rule,
    },
};

crate::define_oxstyle_rule! {
    /// Disallows unknown at-rules.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/at-rule-no-unknown>
    ///
    /// ### What it does
    ///
    /// Reports any standard-syntax at-rule whose name is not a known CSS at-keyword,
    /// has no vendor prefix, and is not exempted by `ignoreAtRules`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid mistyped at-rules, e.g. `@keyframe`. Browsers
    /// [ignore unknown at-rules along with everything inside](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Syntax/Error_handling#at-rule_errors).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @unknown {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @media (max-width: 960px) {}
    /// ```
    "at-rule-no-unknown", correctness, recommended = true,
    short_description = "Disallow unknown at-rules.";
    #[derive(Debug, Clone)]
    pub struct AtRuleNoUnknown {
        /// Compiled matchers of the `ignoreAtRules` secondary option.
        ignore_at_rules: Vec<OptionMatcher>,
    }
}

/// Formats the diagnostic message; `at_rule` includes the leading `@`.
#[inline]
#[must_use]
fn rejected_message(at_rule: &str) -> String {
    format!("Unknown at-rule \"{at_rule}\"")
}

impl CssRule for AtRuleNoUnknown {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        // Stylelint declares no `possible` values for the primary option, so only `true` is valid.
        if !matches!(primary, Some(Value::Bool(true))) {
            return None;
        }
        Some(Self {
            ignore_at_rules: parse_option_matchers(
                secondary.and_then(Value::as_object),
                "ignoreAtRules",
            ),
        })
    }

    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        memchr(b'@', ctx.source.as_bytes()).is_some()
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        for_each_standard_at_rule(ctx.source, |at_rule| {
            let name = at_rule.name;
            // Names configured in `languageOptions.syntax.atRules` (Stylelint's `configuredAtRuleNames`).
            if ctx.language().is_custom_at_rule(name) {
                return;
            }
            // Cheapest checks first; `ignoreAtRules` may run a regex.
            if has_vendor_prefix(name)
                || in_set_ignore_case(AT_KEYWORDS, name)
                || name.eq_ignore_ascii_case("charset")
                || options_matches(&self.ignore_at_rules, name)
            {
                return;
            }
            ctx.report(Self::NAME, at_rule.span, rejected_message(at_rule.at_name));
        });
    }
}

crate::impl_rule_runner!(AtRuleNoUnknown, run_once);

/// Returns `true` if `name` matches `/^-\w+-/` with an ASCII `\w` (Stylelint's `vendor.prefix`).
#[inline]
#[must_use]
fn has_vendor_prefix(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.len() < 3 || bytes[0] != b'-' {
        return false;
    }
    let mut idx = 1;
    while idx < bytes.len() && (bytes[idx].is_ascii_alphanumeric() || bytes[idx] == b'_') {
        idx += 1;
    }
    idx > 1 && idx < bytes.len() && bytes[idx] == b'-'
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = AtRuleNoUnknown::NAME;

    #[test]
    fn stylelint_default_options() {
        let pass = vec![
            "@charset 'UTF-8';",
            "@CHARSET 'UTF-8';",
            "@position-try --foo {}",
            "@starting-style { opacity: 0; }",
            "@container (min-width: 700px)",
            "@CONTAINER (min-width: 500px)",
            "@import url(\"fineprint.css\") print;",
            "@import 'custom.css'",
            "@import url('landscape.css') screen and (orientation:landscape);",
            "@namespace url(http://www.w3.org/1999/xhtml);",
            "@namespace prefix url(XML-namespace-URL);",
            "@media print { body { font-size: 10pt } }",
            "@media (max-width: 960px) { body { font-size: 13px } }",
            "@media screen, print { body { line-height: 1.2 } }",
            "@supports (--foo: green) { body { color: green; } }",
            "@supports ( (perspective: 10px) or (-webkit-perspective: 10px) ) { font-size: 10pt }",
            "@counter-style win-list { system: fixed; symbols: url(gold-medal.svg); suffix: ' ';}",
            "@document url(http://www.w3.org/), url-prefix(http://www.w3.org/Style/), domain(mozilla.org), regexp('https:.*')",
            "@page :left { margin-left: 4cm; }",
            "@page { @top-center { content: none } }",
            "@font-face { font-family: MyHelvetica; src: local(\"Helvetica\"), url(MgOpenModern.ttf); }",
            "@keyframes identifier { 0% { top: 0; left: 0; } 30% { top: 50px; } 68%, 100% { top: 100px; left: 100%; } }",
            "@-webkit-keyframes identifier { 0% { top: 0; left: 0; } 30% { top: 50px; } 68%, 100% { top: 100px; left: 100%; } }",
            "@viewport { min-width: 640px; max-width: 800px; }",
            "@viewport { orientation: landscape; }",
            "@counter-style winners-list { system: fixed; symbols: url(gold-medal.svg); suffix: \" \"; }",
            "@font-feature-values Font One { @styleset { nice-style: 12; } }",
            ".foo { color: red; @nest .parent & { color: blue; } }",
            "@layer framework { h1 { background: white; } }",
            "@scroll-timeline foo {}",
            "@function --foo {}",
        ];
        let fail = vec![reject(
            "@unknown-at-rule { }",
            None,
            rejected_message("@unknown-at-rule"),
            (1, 1, 1, 17),
        )];
        Tester::new(RULE_NAME, json!(true), &pass, &fail).test();
    }

    #[test]
    fn stylelint_ignore_at_rules_list() {
        let pass = vec![
            "@unknown { }",
            "@my-at-rule { }",
            "@your-at-rule { }",
            "@YOUR-at-rule { }",
        ];
        let fail = vec![
            reject(
                "@uNkNoWn { }",
                None,
                rejected_message("@uNkNoWn"),
                (1, 1, 1, 9),
            ),
            reject(
                "@UNKNOWN { }",
                None,
                rejected_message("@UNKNOWN"),
                (1, 1, 1, 9),
            ),
            reject(
                "@unknown-at-rule { }",
                None,
                rejected_message("@unknown-at-rule"),
                (1, 1, 1, 17),
            ),
            reject(
                "@unknown { @unknown-at-rule { font-size: 14px; } }",
                None,
                rejected_message("@unknown-at-rule"),
                (1, 12, 1, 28),
            ),
            reject(
                "@MY-other-at-rule { }",
                None,
                rejected_message("@MY-other-at-rule"),
                (1, 1, 1, 18),
            ),
            reject(
                "@not-my-at-rule {}",
                None,
                rejected_message("@not-my-at-rule"),
                (1, 1, 1, 16),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreAtRules": ["unknown", "/^my-/", "/^YOUR-/i"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn stylelint_ignore_at_rules_regex() {
        // Stylelint passes a RegExp object here; JSON can only carry the `"/re/"` string form (D1).
        let pass = vec!["@my-at-rule { }"];
        let fail = vec![reject(
            "@unknown-at-rule { }",
            None,
            rejected_message("@unknown-at-rule"),
            (1, 1, 1, 17),
        )];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreAtRules": ["/^my-/"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn stylelint_less_syntax() {
        let pass = vec![
            "\n        .some-mixin() { margin: 0; }\n        span { .some-mixin(); }\n      ",
            "\n        @my-variable: #f7f8f9;\n        span { background-color: @my-variable; }\n      ",
        ];
        Tester::new(RULE_NAME, json!(true), &pass, &[])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn at_rules_from_language_options_are_known() {
        // At-rules configured through `languageOptions` count as known.
        let pass = vec!["@foo-bar {}", "@foo-bar 1px;"];
        let fail = vec![reject(
            "@baz {}",
            None,
            rejected_message("@baz"),
            (1, 1, 1, 5),
        )];
        Tester::new(RULE_NAME, json!(true), &pass, &fail)
            .with_language_options(json!({
                "syntax": { "atRules": { "foo-bar": { "prelude": "<length>" } } }
            }))
            .test();
    }

    #[test]
    fn only_true_enables_the_rule() {
        assert!(AtRuleNoUnknown::from_configuration(Some(&json!(true)), None).is_some());
        assert!(AtRuleNoUnknown::from_configuration(None, None).is_none());
        for primary in [
            json!(false),
            json!(null),
            json!("true"),
            json!(1),
            json!([true]),
            json!({}),
        ] {
            assert!(
                AtRuleNoUnknown::from_configuration(Some(&primary), None).is_none(),
                "primary {primary} must not enable the rule"
            );
        }
    }

    #[test]
    fn vendor_prefix_needs_ascii_word_characters_between_two_hyphens() {
        for name in ["-webkit-keyframes", "-moz-foo", "-a-b", "-_-x", "-a-"] {
            assert!(has_vendor_prefix(name), "{name} has a vendor prefix");
        }
        for name in [
            "", "-", "--", "-a", "--foo", "-foo", "foo-bar-", "-é-x", "--a-",
        ] {
            assert!(!has_vendor_prefix(name), "{name} has no vendor prefix");
        }
    }

    #[test]
    fn vendor_prefixed_names_are_accepted_but_a_lone_leading_hyphen_is_not() {
        let pass = vec![
            "@-webkit-unknown {}",
            "@-moz-whatever { a { color: red; } }",
        ];
        let fail = vec![reject(
            "@-foo {}",
            None,
            rejected_message("@-foo"),
            (1, 1, 1, 6),
        )];
        Tester::new(RULE_NAME, json!(true), &pass, &fail).test();
    }

    #[test]
    fn known_names_are_matched_case_insensitively() {
        let pass = vec!["@MEDIA print {}", "@KEYFRAMES foo { from { top: 0; } }"];
        Tester::new(RULE_NAME, json!(true), &pass, &[]).test();
    }

    #[test]
    fn nested_and_blockless_unknown_at_rules_are_reported() {
        let fail = vec![
            reject(
                "a { @unknown-thing { color: red; } }",
                None,
                rejected_message("@unknown-thing"),
                (1, 5, 1, 19),
            ),
            reject(
                "@unknown bar;",
                None,
                rejected_message("@unknown"),
                (1, 1, 1, 9),
            ),
            reject_warnings(
                "@unknown-a {}\n@unknown-b {}",
                None,
                vec![
                    (rejected_message("@unknown-a"), (1, 1, 1, 11)),
                    (rejected_message("@unknown-b"), (2, 1, 2, 11)),
                ],
            ),
        ];
        Tester::new(RULE_NAME, json!(true), [], &fail).test();
    }

    #[test]
    fn a_parameterless_blockless_at_rule_is_not_standard_syntax() {
        // Stylelint's `isStandardSyntaxAtRule` skips an at-rule with neither a block nor params.
        let pass = vec!["@unknown;", "a { @unknown; }"];
        Tester::new(RULE_NAME, json!(true), &pass, &[]).test();
    }

    #[test]
    fn unknown_names_inside_comments_and_strings_are_ignored() {
        let pass = vec!["/* @unknown {} */ a { content: \"@unknown {}\"; }"];
        Tester::new(RULE_NAME, json!(true), &pass, &[]).test();
    }

    #[test]
    fn columns_count_characters_after_non_ascii_text() {
        let fail = vec![reject(
            "a { content: \"é\"; } @unknown {}",
            None,
            rejected_message("@unknown"),
            (1, 21, 1, 29),
        )];
        Tester::new(RULE_NAME, json!(true), [], &fail).test();
    }

    #[test]
    fn utf8_comments_strings_and_preprocessor_edge_cases() {
        let pass = vec![
            "/* Привет мир 🎨 @unknown {} */ a { content: \"@unknown\"; }",
            "@mixin box { @content; }",
            "@#{$unknown} { color: red; }",
            "@unknown-#{$suffix} { color: red; }",
            "#{$selector} { @media print { color: red; } }",
        ];
        let fail = vec![reject_warnings(
            "/* Привет 🎨 */ @unknown(foo) { a { content: \"✓\"; @another-unknown bar; } }",
            None,
            vec![
                (rejected_message("@unknown"), (1, 16, 1, 24)),
                (rejected_message("@another-unknown"), (1, 50, 1, 66)),
            ],
        )];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreAtRules": ["mixin"] }]),
            &pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
