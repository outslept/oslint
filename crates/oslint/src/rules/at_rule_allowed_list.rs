//! Specifies a list of allowed at-rules (`at-rule-allowed-list`).
//!
//! # Checked Constructs
//!
//! 1. **Standard syntax at-rules**: Every standard at-rule in the stylesheet is
//!    checked against the configured allowlist of literal strings and `/regex/`
//!    patterns, matched against the at-rule name **without** the leading `@`
//!    symbol.
//! 2. **Ignored non-standard constructs**: Non-standard preprocessor constructs
//!    that PostCSS represents as at-rules are ignored in accordance with
//!    Stylelint's `isStandardSyntaxAtRule`:
//!    - Blockless at-rules with empty parameters (`@content;`).
//!    - Less variable declarations (`@var: 10px;`) and detached ruleset
//!      definitions (`@detached-ruleset: { background: red; };`).
//!    - Less mixin and detached ruleset calls (`@detached-ruleset();`).
//!    - At-rules with SCSS, Less, or PostCSS interpolation in their name
//!      (`@#{$var}`, `@{var}`, `@$(var)`).

use oxc_css_parser::ast::Stylesheet;
use serde_json::Value;

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, options_matches, parse_primary_option_matchers,
        scan::for_each_standard_at_rule,
    },
};

#[must_use]
fn disallowed_at_rule_diagnostic(name: &str) -> String {
    format!("Disallowed at-rule \"@{name}\"")
}

crate::define_stx_lint! {
    /// Specify a list of allowed at-rules.
    ///
    /// Restricts at-rules in a stylesheet to those matching the configured string or `/regex/`
    /// patterns (matched without the leading `@`), ignoring non-standard preprocessor constructs
    /// such as `@content;`, Less variables, detached ruleset calls, and interpolated at-rule names.
    "at-rule-allowed-list", restriction,
    short_description = "Specify a list of allowed at-rules.";
    #[derive(Debug, Default, Clone)]
    pub struct AtRuleAllowedList {
        /// Compiled matchers from the rule's primary configuration option.
        allowed: Vec<OptionMatcher>,
    }
}

impl AtRuleAllowedList {
    /// Constructs [`AtRuleAllowedList`] from the rule's primary option value.
    #[must_use]
    pub fn from_primary(primary: &Value) -> Self {
        Self {
            allowed: parse_primary_option_matchers(primary),
        }
    }
}

impl Rule for AtRuleAllowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(&self, _stylesheet: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        for_each_standard_at_rule(ctx.source, |at_rule| {
            if !options_matches(&self.allowed, at_rule.name) {
                ctx.report(
                    Self::NAME,
                    at_rule.span,
                    disallowed_at_rule_diagnostic(at_rule.name),
                );
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{AtRuleAllowedList, disallowed_at_rule_diagnostic};
    use crate::tester::{Tester, reject, reject_warnings};

    fn rejected(at_rule: &str) -> String {
        disallowed_at_rule_diagnostic(at_rule.strip_prefix('@').unwrap_or(at_rule))
    }

    #[test]
    fn array_config() {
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
            rejected("@mixin"),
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
    fn string_regex_config() {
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
                rejected("@mixin"),
                (2, 7, 2, 13),
            ),
            reject(
                "@import 'path/to/file.css';",
                None,
                rejected("@import"),
                (1, 1, 1, 8),
            ),
            reject(
                "@media screen and (max-witdh: 1000px) {}",
                None,
                rejected("@media"),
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
    fn less_syntax() {
        let pass = &["\n        .mixin() { margin: 0; }\n        span { .mixin(); }\n      "];

        Tester::new(AtRuleAllowedList::NAME, json!(["keyframes"]), pass, &[])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn edge_cases_and_preprocessors() {
        Tester::new(
            AtRuleAllowedList::NAME,
            json!(["keyframes", "import"]),
            [
                "/* @media screen {} */",
                "a { content: \"@media screen {}\"; }",
                "/* 日本語コメント */ @keyframes fade { from { opacity: 0; } to { opacity: 1; } }",
            ],
            &[
                reject(
                    "@media(min-width: 700px) {}",
                    None,
                    rejected("@media"),
                    (1, 1, 1, 7),
                ),
                reject(
                    "@supports(display: grid) {}",
                    None,
                    rejected("@supports"),
                    (1, 1, 1, 10),
                ),
                reject(
                    "@import url(http://example.com/a.css); @media screen {}",
                    None,
                    rejected("@media"),
                    (1, 40, 1, 46),
                ),
            ],
        )
        .test();

        Tester::new(
            AtRuleAllowedList::NAME,
            json!(["keyframes"]),
            [
                "@#{$var} {}",
                "@prefix-#{$var} {}",
                "@#{$var}-suffix {}",
                "// @import 'foo.css';\n@keyframes fade {}",
                "@keyframes fade { @content; }",
            ],
            &[
                reject_warnings(
                    "@mixin foo { @content; }",
                    None,
                    vec![(rejected("@mixin"), (1, 1, 1, 7))],
                ),
                reject(
                    "#{$selector} { @import 'foo.css'; }",
                    None,
                    rejected("@import"),
                    (1, 16, 1, 23),
                ),
            ],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            AtRuleAllowedList::NAME,
            json!(["keyframes"]),
            [
                "@var: 10px;\na { width: @var; }",
                "@detached-ruleset: { background: red; };\n.top { @detached-ruleset(); }",
                "@{var} {}",
            ],
            &[],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
