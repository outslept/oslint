//! Disallows vendor prefixes for at-rules (`at-rule-no-vendor-prefix`).
//!
//! # Checked Constructs
//!
//! 1. Standard-syntax at-rules whose name starts with `-` and consists of a known vendor
//!    prefix followed by an autoprefixable keyword (`keyframes`, `viewport`, `document`),
//!    matched case-insensitively: `@-webkit-keyframes`, `@-moz-document`, `@-ms-viewport`.
//! 2. Custom or non-autoprefixable prefixed names (`@-custom-at-rule`) are accepted.
//! 3. Non-standard preprocessor constructs (Less variables such as `@-webkit-keyframes: 1`,
//!    mixin calls, interpolated names such as `@-webkit-keyframes-#{$var}`) are skipped by
//!    the standard-at-rule scanner.
//!
//! The autofix removes the vendor prefix from the name. The `ignoreAtRules` secondary
//! option is matched against the name as written (case-sensitively), like Stylelint's
//! `optionsMatches`.

use memchr::memchr_iter;
use oxc_css_parser::Span;
use serde_json::Value;

use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::CssRule,
    utils::{
        options::{OptionMatcher, options_matches, parse_option_matchers},
        reference::{PREFIXES, in_set_ignore_case},
        scan::for_each_standard_at_rule,
    },
};

/// Unprefixed at-rule names that Stylelint treats as autoprefixable.
const AUTOPREFIXABLE_AT_KEYWORDS: &[&str] = &["keyframes", "viewport", "document"];

crate::define_oxstyle_rule! {
    /// Disallow vendor prefixes for at-rules.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/at-rule-no-vendor-prefix>
    ///
    /// ### What it does
    ///
    /// Flags a recognized vendor prefix on `@keyframes`, `@viewport` and `@document`
    /// and removes it when autofixing.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, leave prefixing to a tool such as
    /// Autoprefixer, so that your styles only have the prefixes your browsers need.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @-webkit-keyframes { 0% { top: 0; } }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @keyframes { 0% { top: 0; } }
    /// ```
    "at-rule-no-vendor-prefix", restriction, fix = fix,
    short_description = "Disallow vendor prefixes for at-rules.";
    #[derive(Debug, Clone)]
    pub struct AtRuleNoVendorPrefix {
        /// Compiled matchers of the `ignoreAtRules` secondary option.
        ignore_at_rules: Vec<OptionMatcher>,
    }
}

/// Formats the diagnostic message; `at_rule` includes the leading `@`.
#[inline]
#[must_use]
fn rejected_message(at_rule: &str) -> String {
    format!("Vendor-prefixed at-rule \"{at_rule}\"")
}

impl CssRule for AtRuleNoVendorPrefix {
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
        // A prefixed at-rule name always starts with `@-`.
        let bytes = ctx.source.as_bytes();
        memchr_iter(b'@', bytes).any(|at| bytes.get(at + 1) == Some(&b'-'))
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        for_each_standard_at_rule(ctx.source, |at_rule| {
            let name = at_rule.name;
            if !name.starts_with('-') {
                return;
            }
            // Cheap structural check first; `ignoreAtRules` may run a regex.
            let Some(prefix_len) = autoprefixable_prefix_len(name) else {
                return;
            };
            if options_matches(&self.ignore_at_rules, name) {
                return;
            }
            let prefix_start = at_rule.span.start + 1;
            let fix = Fix::single(
                Span {
                    start: prefix_start,
                    end: prefix_start + prefix_len,
                },
                String::new(),
            );
            ctx.report_with_fix(
                Self::NAME,
                at_rule.span,
                rejected_message(at_rule.at_name),
                Some(fix),
            );
        });
    }
}

crate::impl_rule_runner!(AtRuleNoVendorPrefix, run_once);

/// Returns the byte length of the vendor prefix (including both hyphens) when `name` is a
/// known vendor prefix followed by an autoprefixable at-rule keyword.
#[inline]
#[must_use]
fn autoprefixable_prefix_len(name: &str) -> Option<u32> {
    let bytes = name.as_bytes();
    for &prefix in PREFIXES {
        let len = prefix.len();
        // Compare bytes: slicing the `str` could split a multi-byte character.
        if bytes.len() > len && bytes[..len].eq_ignore_ascii_case(prefix.as_bytes()) {
            // The prefix is ASCII and matched, so `len` is a character boundary.
            if in_set_ignore_case(AUTOPREFIXABLE_AT_KEYWORDS, &name[len..]) {
                return u32::try_from(len).ok();
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_edit, reject_edit_warnings, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = AtRuleNoVendorPrefix::NAME;

    #[test]
    fn stylelint_default_options() {
        let pass = vec![
            "@keyframes { 0% { top: 0; } }",
            "@viewport { orientation: landscape; }",
        ];
        let fail = vec![
            reject(
                "@-webkit-keyframes { 0% { top: 0; } }",
                "@keyframes { 0% { top: 0; } }",
                rejected_message("@-webkit-keyframes"),
                (1, 1, 1, 19),
            ),
            reject(
                "@-wEbKiT-kEyFrAmEs { 0% { top: 0; } }",
                "@kEyFrAmEs { 0% { top: 0; } }",
                rejected_message("@-wEbKiT-kEyFrAmEs"),
                (1, 1, 1, 19),
            ),
            reject(
                "@-WEBKIT-KEYFRAMES { 0% { top: 0; } }",
                "@KEYFRAMES { 0% { top: 0; } }",
                rejected_message("@-WEBKIT-KEYFRAMES"),
                (1, 1, 1, 19),
            ),
            reject(
                "@-moz-keyframes { 0% { top: 0; } }",
                "@keyframes { 0% { top: 0; } }",
                rejected_message("@-moz-keyframes"),
                (1, 1, 1, 16),
            ),
            reject(
                "@-ms-viewport { orientation: landscape; }",
                "@viewport { orientation: landscape; }",
                rejected_message("@-ms-viewport"),
                (1, 1, 1, 14),
            ),
        ];
        Tester::new(RULE_NAME, json!(true), &pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_default_options_edit_info() {
        let fail = vec![
            reject_edit(
                "@-webkit-keyframes { 0% { top: 0; } }",
                rejected_message("@-webkit-keyframes"),
                (1, 1, 1, 19),
                (1, 9, ""),
            ),
            reject_edit(
                "@-wEbKiT-kEyFrAmEs { 0% { top: 0; } }",
                rejected_message("@-wEbKiT-kEyFrAmEs"),
                (1, 1, 1, 19),
                (1, 9, ""),
            ),
            reject_edit(
                "@-WEBKIT-KEYFRAMES { 0% { top: 0; } }",
                rejected_message("@-WEBKIT-KEYFRAMES"),
                (1, 1, 1, 19),
                (1, 9, ""),
            ),
            reject_edit(
                "@-moz-keyframes { 0% { top: 0; } }",
                rejected_message("@-moz-keyframes"),
                (1, 1, 1, 16),
                (1, 6, ""),
            ),
            reject_edit(
                "@-ms-viewport { orientation: landscape; }",
                rejected_message("@-ms-viewport"),
                (1, 1, 1, 14),
                (1, 5, ""),
            ),
        ];
        Tester::new(RULE_NAME, json!(true), [], &fail)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn stylelint_ignore_at_rules() {
        let pass = vec![
            "@keyframes {}",
            "@-webkit-keyframes {}",
            "@viewport {}",
            "@-MS-VIEWPORT {}",
        ];
        let config = json!([true, { "ignoreAtRules": ["-webkit-keyframes", "/-viewport/i"] }]);
        let fail = vec![reject(
            "@-MOZ-DOCUMENT url(\"https://example.com/\") {}",
            "@DOCUMENT url(\"https://example.com/\") {}",
            rejected_message("@-MOZ-DOCUMENT"),
            (1, 1, 1, 15),
        )];
        Tester::new(RULE_NAME, config, &pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_ignore_at_rules_edit_info() {
        let config = json!([true, { "ignoreAtRules": ["-webkit-keyframes", "/-viewport/i"] }]);
        let fail = vec![reject_edit(
            "@-MOZ-DOCUMENT url(\"https://example.com/\") {}",
            rejected_message("@-MOZ-DOCUMENT"),
            (1, 1, 1, 15),
            (1, 6, ""),
        )];
        Tester::new(RULE_NAME, config, [], &fail)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn only_true_enables_the_rule() {
        assert!(AtRuleNoVendorPrefix::from_configuration(Some(&json!(true)), None).is_some());
        assert!(AtRuleNoVendorPrefix::from_configuration(None, None).is_none());
        for primary in [
            json!(false),
            json!(null),
            json!("true"),
            json!(1),
            json!([true]),
            json!({}),
        ] {
            assert!(
                AtRuleNoVendorPrefix::from_configuration(Some(&primary), None).is_none(),
                "primary {primary} must not enable the rule"
            );
        }
    }

    #[test]
    fn prefix_length_needs_a_known_prefix_and_an_autoprefixable_keyword() {
        assert_eq!(autoprefixable_prefix_len("-webkit-keyframes"), Some(8));
        assert_eq!(autoprefixable_prefix_len("-WEBKIT-KEYFRAMES"), Some(8));
        assert_eq!(autoprefixable_prefix_len("-moz-document"), Some(5));
        assert_eq!(autoprefixable_prefix_len("-ms-viewport"), Some(4));
        assert_eq!(autoprefixable_prefix_len("-o-keyframes"), Some(3));
        for name in [
            "",
            "-",
            "keyframes",
            "-webkit-",
            "-webkit-foo",
            "-custom-keyframes",
            "-webkit-keyframes-x",
        ] {
            assert_eq!(autoprefixable_prefix_len(name), None, "{name:?}");
        }
    }

    #[test]
    fn a_multibyte_name_that_is_longer_than_a_prefix_does_not_panic() {
        // `-éééé` is 9 bytes and byte 8 is inside a character.
        assert_eq!(autoprefixable_prefix_len("-éééé"), None);
        let pass = vec!["@-éééé {}", "@-webkit-ééé {}"];
        Tester::new(RULE_NAME, json!(true), &pass, []).test();
    }

    #[test]
    fn custom_and_non_autoprefixable_prefixed_names_are_accepted() {
        let pass = vec![
            "@-custom-at-rule { color: red; }",
            "@-webkit-foo {}",
            "@-webkit-keyframes-extra {}",
        ];
        Tester::new(RULE_NAME, json!(true), &pass, []).test();
    }

    #[test]
    fn nested_and_repeated_prefixed_at_rules_are_all_fixed() {
        let fail = vec![
            reject(
                "a { @-webkit-keyframes x { 0% { top: 0; } } }",
                "a { @keyframes x { 0% { top: 0; } } }",
                rejected_message("@-webkit-keyframes"),
                (1, 5, 1, 23),
            ),
            reject_warnings(
                "@-webkit-keyframes a {}\n@-moz-keyframes b {}",
                "@keyframes a {}\n@keyframes b {}",
                vec![
                    (rejected_message("@-webkit-keyframes"), (1, 1, 1, 19)),
                    (rejected_message("@-moz-keyframes"), (2, 1, 2, 16)),
                ],
            ),
        ];
        Tester::new(RULE_NAME, json!(true), [], &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn every_fixable_warning_carries_an_edit_in_original_offsets() {
        let fail = vec![reject_edit_warnings(
            "@-webkit-keyframes a {}\n@-moz-keyframes b {}",
            vec![
                (
                    rejected_message("@-webkit-keyframes"),
                    (1, 1, 1, 19),
                    Some((1, 9, "")),
                ),
                (
                    rejected_message("@-moz-keyframes"),
                    (2, 1, 2, 16),
                    Some((25, 30, "")),
                ),
            ],
        )];
        Tester::new(RULE_NAME, json!(true), [], &fail)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn files_without_a_prefixed_at_rule_are_skipped_by_should_run() {
        // `@` without a following `-`, and `-` without a preceding `@`.
        let pass = vec![
            "@keyframes a {}",
            "a { margin: -webkit-calc(1px); }",
            "a { content: \"@\"; }",
        ];
        Tester::new(RULE_NAME, json!(true), &pass, []).test();
    }

    #[test]
    fn columns_count_characters_after_non_ascii_text() {
        let fail = vec![reject(
            "/* é */ @-webkit-keyframes fade { 0% { top: 0; } }",
            "/* é */ @keyframes fade { 0% { top: 0; } }",
            rejected_message("@-webkit-keyframes"),
            (1, 9, 1, 27),
        )];
        Tester::new(RULE_NAME, json!(true), [], &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_comments_strings_and_interpolated_names_are_ignored() {
        let pass = vec![
            "/* Привет мир 🎨 @-webkit-keyframes {} */ a { content: \"@-webkit-keyframes\"; }",
            "// @-webkit-keyframes {}\na { color: red; }",
            "@-webkit-keyframes-#{$suffix} { 0% { top: 0; } }",
        ];
        let fail = vec![reject(
            "/* Привет 🎨 */ @-webkit-keyframes fade { 0% { top: 0; } }",
            "/* Привет 🎨 */ @keyframes fade { 0% { top: 0; } }",
            rejected_message("@-webkit-keyframes"),
            (1, 16, 1, 34),
        )];
        Tester::new(RULE_NAME, json!(true), &pass, &fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_variables_and_mixin_calls_are_ignored() {
        let pass = vec![
            "@-webkit-keyframes: 10px;\n.box { width: @-webkit-keyframes; }",
            "@-webkit-keyframes();",
        ];
        Tester::new(RULE_NAME, json!(true), &pass, [])
            .with_custom_syntax("postcss-less")
            .test();
    }
}
