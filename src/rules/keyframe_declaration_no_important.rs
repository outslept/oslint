//! Disallows `!important` within keyframe declarations (`keyframe-declaration-no-important`).
//!

//!
//! # Checked Constructs
//! 1. **Keyframe declarations**: Inspects all CSS declarations nested inside
//!    `@keyframes` at-rules, including case variations (`@KEYFRAMES`,
//!    `@kEyFrAmEs`) and vendor-prefixed variants (`@-webkit-keyframes`,
//!    `@-moz-keyframes`, `@-o-keyframes`, matching Stylelint's
//!    `atRuleRegexes.keyframesName`).
//! 2. **`!important` annotations**: Reports the exact span from `!` through the
//!    end of `important` (including intervening whitespace such as `! important`
//!    and case variations such as `!IMPORTANT`, matching `getImportantPosition`).
//! 3. **Ignored constructs**: Declarations outside `@keyframes` rules,
//!    lookalike at-rules (`@non-keyframes`, `@keyframes-non`), and `!important`
//!    substrings inside string literals or comments.

use crate::{context::LintContext, rules::Rule};
use oxc_css_parser::ast::Declaration;

crate::define_stx_lint! {
    /// Reports `!important` in keyframes, where it causes declarations to be ignored.
    ///
    /// Set the primary option to `true`. This also checks vendor-prefixed
    /// keyframes and leaves declarations outside keyframes alone.
    ///
    /// ```css
    /// @keyframes slide { from { margin: 1px !important; } } /* reported */
    /// ```
    "keyframe-declaration-no-important", correctness, recommended = true, short_description = "Disallow !important within keyframe declarations";
    pub struct KeyframeDeclarationNoImportant;
}

/// Diagnostic message reported when `!important` is used inside a `@keyframes` declaration.
const REJECTED_MESSAGE: &str = "Disallowed !important";

impl Rule for KeyframeDeclarationNoImportant {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        if let Some(important) = &decl.important
            && ctx.in_keyframes()
        {
            ctx.report(Self::NAME, important.span, REJECTED_MESSAGE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::REJECTED_MESSAGE;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_default_config() {
        let pass = [
            "a { color: pink !important; }",
            "@keyframes important { from { margin: 1px; } }",
            "@-webkit-keyframes important { from { margin: 1px; } }",
            "@-WEBKIT-KEYFRAMES important { from { margin: 1px; } }",
            "@non-keyframes important { from { margin: 1px !important; } }",
            "@keyframes-non important { from { margin: 1px !important; } }",
        ];

        let fail = [
            reject(
                "@keyframes important { from { margin: 1px !important; } }",
                None,
                REJECTED_MESSAGE,
                (1, 43, 1, 53),
            ),
            reject(
                "@-webkit-keyframes important { from { margin: 1px !important; } }",
                None,
                REJECTED_MESSAGE,
                (1, 51, 1, 61),
            ),
            reject(
                "@-WEBKIT-KEYFRAMES important { from { margin: 1px !important; } }",
                None,
                REJECTED_MESSAGE,
                (1, 51, 1, 61),
            ),
            reject(
                "@keyframes important { from { margin: 1px!important; } }",
                None,
                REJECTED_MESSAGE,
                (1, 42, 1, 52),
            ),
            reject(
                "@keyframes important { from { margin: 1px ! important; } }",
                None,
                REJECTED_MESSAGE,
                (1, 43, 1, 54),
            ),
            reject(
                "@kEyFrAmEs important { from { margin: 1px !important; } }",
                None,
                REJECTED_MESSAGE,
                (1, 43, 1, 53),
            ),
            reject(
                "@KEYFRAMES important { from { margin: 1px !important; } }",
                None,
                REJECTED_MESSAGE,
                (1, 43, 1, 53),
            ),
        ];

        Tester::new(
            "keyframe-declaration-no-important",
            json!([true]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn extra_edge_cases_and_regressions() {
        let pass = [
            // Strings and comments containing `!important` inside @keyframes are ignored
            "@keyframes slide { from { content: \"!important\"; } }",
            "@keyframes slide { from { margin: 1px /* !important */; } }",
            // Percentage selectors without `!important`
            "@-moz-keyframes slide { 0% { opacity: 0; } 50%, 100% { opacity: 1; } }",
            "@-o-keyframes slide { to { transform: translateX(10px); } }",
        ];

        let fail = [
            // Uppercase `!IMPORTANT` inside a percentage keyframe block
            reject(
                "@keyframes slide { 50% { margin: 1px !IMPORTANT; } }",
                None,
                REJECTED_MESSAGE,
                (1, 38, 1, 48),
            ),
            // Mixed-case `!ImPoRtAnT` inside vendor-prefixed `@-moz-keyframes`
            reject(
                "@-moz-keyframes slide { 0%, 100% { top: 0 !ImPoRtAnT; } }",
                None,
                REJECTED_MESSAGE,
                (1, 43, 1, 53),
            ),
            // Multiple `!important` declarations in the same keyframe block
            reject_warnings(
                "@keyframes slide { from { top: 0 !important; left: 0 !important; } }",
                None,
                vec![
                    (REJECTED_MESSAGE.to_string(), (1, 34, 1, 44)),
                    (REJECTED_MESSAGE.to_string(), (1, 54, 1, 64)),
                ],
            ),
            // Custom property declaration with `!important` inside `@keyframes`
            reject(
                "@keyframes slide { from { --custom: 1px !important; } }",
                None,
                REJECTED_MESSAGE,
                (1, 41, 1, 51),
            ),
            // Multi-byte UTF-8 keyframe name and comment before `!important`
            reject(
                "@keyframes анимация { from { /* 🚀 */ margin: 1px !important; } }",
                None,
                REJECTED_MESSAGE,
                (1, 50, 1, 60),
            ),
        ];

        Tester::new("keyframe-declaration-no-important", json!(true), pass, fail).test();
    }
}
