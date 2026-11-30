//! Disallows unknown at-rules (`at-rule-no-unknown`).
//!
//! # Checked Constructs
//!
//! 1. Standard-syntax CSS at-rules at the root level or nested inside style/at-rule blocks.
//! 2. Recognized standard at-rules are matched case-insensitively against Stylelint's
//!    `atKeywords` reference set (plus `@charset`, which PostCSS represents separately).
//! 3. Vendor-prefixed at-rules (such as `@-webkit-keyframes`) are ignored.
//! 4. Non-standard preprocessor constructs—such as Less variable definitions (`@var: 10px`),
//!    Less detached rulesets and mixin calls (`@mixin()`), parameterless blockless directives
//!    (`@content;`), and at-rules with interpolated names (`@#{$var}`, `@unknown-#{$var}`)—are
//!    ignored via `isStandardSyntaxAtRule`.

use oxc_css_parser::ast::Stylesheet;
use serde_json::{Map, Value};

use crate::context::LintContext;
use crate::rules::Rule;
use crate::utils::options::{OptionMatcher, options_matches, parse_option_matchers};
use crate::utils::reference::{AT_KEYWORDS, in_set_ignore_case};
use crate::utils::scan::for_each_standard_at_rule;

crate::define_stx_lint! {
    /// Disallows unknown at-rules.
    ///
    /// Reports any standard-syntax at-rule whose name (without the leading `@`) is not
    /// part of the standard CSS specification, does not have a vendor prefix, and is not
    /// exempted by `ignoreAtRules`.
    "at-rule-no-unknown", correctness, recommended = true,
    short_description = "Disallow unknown at-rules.";
    #[derive(Debug, Default)]
    pub struct AtRuleNoUnknown {
        /// Compiled matchers for the `ignoreAtRules` secondary option.
        ignore_at_rules: Vec<OptionMatcher>,
    }
}

impl AtRuleNoUnknown {
    /// Creates a new [`AtRuleNoUnknown`] rule instance from secondary options.
    #[must_use]
    pub fn new(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore_at_rules: parse_option_matchers(secondary, "ignoreAtRules"),
        }
    }
}

/// Formats the diagnostic message when an unknown at-rule is found.
#[inline]
#[must_use]
fn rejected_message(at_rule: &str) -> String {
    format!("Unknown at-rule \"{at_rule}\"")
}

impl Rule for AtRuleNoUnknown {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        for_each_standard_at_rule(ctx.source, |at_rule| {
            if !options_matches(&self.ignore_at_rules, at_rule.name)
                && !has_vendor_prefix(at_rule.name)
                && !at_rule.name.eq_ignore_ascii_case("charset")
                && !in_set_ignore_case(AT_KEYWORDS, at_rule.name)
            {
                ctx.report(Self::NAME, at_rule.span, rejected_message(at_rule.at_name));
            }
        });
    }
}

/// Returns `true` if `s` starts with a vendor prefix (`-<alphanumeric_or_underscore>-`).
#[inline]
#[must_use]
fn has_vendor_prefix(s: &str) -> bool {
    let bytes = s.as_bytes();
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

    #[test]
    fn default_options() {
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

        Tester::new(AtRuleNoUnknown::NAME, json!(true), &pass, &fail).test();
    }

    #[test]
    fn ignore_at_rules_list() {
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
            AtRuleNoUnknown::NAME,
            json!([true, { "ignoreAtRules": ["unknown", "/^my-/", "/^YOUR-/i"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_at_rules_regex() {
        let pass = vec!["@my-at-rule { }"];

        let fail = vec![reject(
            "@unknown-at-rule { }",
            None,
            rejected_message("@unknown-at-rule"),
            (1, 1, 1, 17),
        )];

        Tester::new(
            AtRuleNoUnknown::NAME,
            json!([true, { "ignoreAtRules": ["/^my-/"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn less_syntax() {
        let pass = vec![
            "\n        .some-mixin() { margin: 0; }\n        span { .some-mixin(); }\n      ",
            "\n        @my-variable: #f7f8f9;\n        span { background-color: @my-variable; }\n      ",
        ];

        Tester::new(AtRuleNoUnknown::NAME, json!(true), &pass, &[])
            .with_custom_syntax("postcss-less")
            .test();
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
            AtRuleNoUnknown::NAME,
            json!([true, { "ignoreAtRules": ["mixin"] }]),
            &pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
