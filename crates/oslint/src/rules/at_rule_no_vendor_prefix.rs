//! Disallows vendor prefixes for at-rules (`at-rule-no-vendor-prefix`).
//!
//! # Checked Constructs
//!
//! Standard CSS at-rules whose names start with `-` are inspected:
//!
//! 1. **Autoprefixable vendor-prefixed at-rules** (case-insensitive):
//!    - `@-webkit-keyframes`, `@-moz-keyframes`, `@-o-keyframes`, `@-ms-keyframes`
//!    - `@-ms-viewport`, `@-o-viewport`
//!    - `@-moz-document`
//!
//! 2. **Ignored constructs**:
//!    - Custom or non-autoprefixable vendor-prefixed at-rules.
//!    - Non-standard preprocessor constructs (`isStandardSyntaxAtRule`): Less
//!      variable definitions (`@-webkit-keyframes: ...`), Less mixin calls
//!      (`@-webkit-keyframes()`), and SCSS/Less interpolated at-rule names
//!      (`@-webkit-keyframes-#{$var}`).

use oxc_css_parser::{Span, ast::Stylesheet};
use serde_json::{Map, Value};

use crate::context::LintContext;
use crate::fix::Fix;
use crate::rules::Rule;
use crate::utils::options::{OptionMatcher, options_matches, parse_option_matchers};
use crate::utils::reference::{PREFIXES, in_set_ignore_case};
use crate::utils::scan::for_each_standard_at_rule;

/// Standard at-rule names that Autoprefixer / Stylelint considers vendor-prefixable
/// (`isAutoprefixable.atRuleName` in Stylelint).
const AUTOPREFIXABLE_AT_KEYWORDS: &[&str] = &["keyframes", "viewport", "document"];

crate::define_stx_lint! {
    /// Disallow vendor prefixes for at-rules.
    ///
    /// Flags recognized vendor prefixes on autoprefixable at-rules
    /// (`@keyframes`, `@viewport`, and `@document`) and removes the vendor
    /// prefix when autofixing.
    "at-rule-no-vendor-prefix", restriction, fix = fix,
    short_description = "Disallow vendor prefixes for at-rules.";
    #[derive(Debug, Default)]
    pub struct AtRuleNoVendorPrefix {
        /// Compiled matchers from `{ "ignoreAtRules": [...] }`.
        ignore_at_rules: Vec<OptionMatcher>,
    }
}

#[inline]
#[must_use]
fn rejected(at_rule: &str) -> String {
    format!("Vendor-prefixed at-rule \"{at_rule}\"")
}

impl AtRuleNoVendorPrefix {
    /// Constructs a configured [`AtRuleNoVendorPrefix`] rule instance from raw
    /// Stylelint secondary options.
    #[must_use]
    pub fn new(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore_at_rules: parse_option_matchers(secondary, "ignoreAtRules"),
        }
    }
}

impl Rule for AtRuleNoVendorPrefix {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        for_each_standard_at_rule(ctx.source, |at_rule| {
            if at_rule.name.starts_with('-')
                && !options_matches(&self.ignore_at_rules, at_rule.name)
                && let Some(prefix_len) = autoprefixable_vendor_prefix_len(at_rule.name)
            {
                let name_start = at_rule.span.start + 1;
                let fix = Some(Fix::single(
                    Span {
                        start: name_start,
                        end: name_start + prefix_len,
                    },
                    String::new(),
                ));
                ctx.report_with_fix(Self::NAME, at_rule.span, rejected(at_rule.at_name), fix);
            }
        });
    }
}

/// Returns the length in bytes of the vendor prefix if `name` is an autoprefixable
/// vendor-prefixed at-rule name (`isAutoprefixable.atRuleName(name)` in Stylelint).
#[inline]
#[must_use]
fn autoprefixable_vendor_prefix_len(name: &str) -> Option<u32> {
    for &prefix in PREFIXES {
        if name.len() > prefix.len() && name[..prefix.len()].eq_ignore_ascii_case(prefix) {
            let unprefixed = &name[prefix.len()..];
            if in_set_ignore_case(AUTOPREFIXABLE_AT_KEYWORDS, unprefixed) {
                return u32::try_from(prefix.len()).ok();
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_edit};
    use serde_json::json;

    #[test]
    fn default_options() {
        let pass = vec![
            "@keyframes { 0% { top: 0; } }",
            "@viewport { orientation: landscape; }",
        ];

        let fail = vec![
            reject(
                "@-webkit-keyframes { 0% { top: 0; } }",
                "@keyframes { 0% { top: 0; } }",
                rejected("@-webkit-keyframes"),
                (1, 1, 1, 19),
            ),
            reject(
                "@-wEbKiT-kEyFrAmEs { 0% { top: 0; } }",
                "@kEyFrAmEs { 0% { top: 0; } }",
                rejected("@-wEbKiT-kEyFrAmEs"),
                (1, 1, 1, 19),
            ),
            reject(
                "@-WEBKIT-KEYFRAMES { 0% { top: 0; } }",
                "@KEYFRAMES { 0% { top: 0; } }",
                rejected("@-WEBKIT-KEYFRAMES"),
                (1, 1, 1, 19),
            ),
            reject(
                "@-moz-keyframes { 0% { top: 0; } }",
                "@keyframes { 0% { top: 0; } }",
                rejected("@-moz-keyframes"),
                (1, 1, 1, 16),
            ),
            reject(
                "@-ms-viewport { orientation: landscape; }",
                "@viewport { orientation: landscape; }",
                rejected("@-ms-viewport"),
                (1, 1, 1, 14),
            ),
        ];

        Tester::new(AtRuleNoVendorPrefix::NAME, json!(true), &pass, &fail)
            .with_fix(true)
            .test();

        let fail_edits = vec![
            reject_edit(
                "@-webkit-keyframes { 0% { top: 0; } }",
                rejected("@-webkit-keyframes"),
                (1, 1, 1, 19),
                (1, 9, ""),
            ),
            reject_edit(
                "@-wEbKiT-kEyFrAmEs { 0% { top: 0; } }",
                rejected("@-wEbKiT-kEyFrAmEs"),
                (1, 1, 1, 19),
                (1, 9, ""),
            ),
            reject_edit(
                "@-WEBKIT-KEYFRAMES { 0% { top: 0; } }",
                rejected("@-WEBKIT-KEYFRAMES"),
                (1, 1, 1, 19),
                (1, 9, ""),
            ),
            reject_edit(
                "@-moz-keyframes { 0% { top: 0; } }",
                rejected("@-moz-keyframes"),
                (1, 1, 1, 16),
                (1, 6, ""),
            ),
            reject_edit(
                "@-ms-viewport { orientation: landscape; }",
                rejected("@-ms-viewport"),
                (1, 1, 1, 14),
                (1, 5, ""),
            ),
        ];

        Tester::new(AtRuleNoVendorPrefix::NAME, json!(true), [], &fail_edits)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn ignore_at_rules() {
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
            rejected("@-MOZ-DOCUMENT"),
            (1, 1, 1, 15),
        )];

        Tester::new(AtRuleNoVendorPrefix::NAME, config.clone(), &pass, &fail)
            .with_fix(true)
            .test();

        let fail_edits = vec![reject_edit(
            "@-MOZ-DOCUMENT url(\"https://example.com/\") {}",
            rejected("@-MOZ-DOCUMENT"),
            (1, 1, 1, 15),
            (1, 6, ""),
        )];

        Tester::new(AtRuleNoVendorPrefix::NAME, config, [], &fail_edits)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn utf8_comments_strings_and_non_standard_at_rules() {
        let pass = vec![
            "/* Привет мир 🎨 @-webkit-keyframes {} */ a { content: \"@-webkit-keyframes\"; }",
            "@-custom-at-rule { color: red; }",
            "@-webkit-keyframes-#{$suffix} { 0% { top: 0; } }",
        ];
        let fail = vec![reject(
            "/* Привет 🎨 */ @-webkit-keyframes fade { 0% { top: 0; } }",
            "/* Привет 🎨 */ @keyframes fade { 0% { top: 0; } }",
            rejected("@-webkit-keyframes"),
            (1, 16, 1, 34),
        )];

        Tester::new(AtRuleNoVendorPrefix::NAME, json!(true), &pass, &fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();

        let less_pass = vec![
            "@-webkit-keyframes: 10px;\n.box { width: @-webkit-keyframes; }",
            "@-webkit-keyframes();",
        ];
        Tester::new(AtRuleNoVendorPrefix::NAME, json!(true), &less_pass, &[])
            .with_custom_syntax("postcss-less")
            .test();
    }
}
