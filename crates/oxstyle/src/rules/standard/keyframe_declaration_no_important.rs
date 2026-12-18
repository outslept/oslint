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

use crate::context::LintContext;
use oxc_css_parser::ast::Declaration;

crate::define_oxstyle_rule! {
    /// Reports `!important` in keyframes, where it causes declarations to be ignored.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/keyframe-declaration-no-important>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `true`. This also checks vendor-prefixed
    /// keyframes and leaves declarations outside keyframes alone.
    ///
    /// ```css
    /// @keyframes slide { from { margin: 1px !important; } } /* reported */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid `!important` that has no effect. Some browsers
    /// [ignore the entire declaration when it contains `!important`](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/At-rules/@keyframes#!important_in_a_keyframe).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @keyframes foo {
    ///   from {
    ///     opacity: 0;
    ///   }
    ///   to {
    ///     opacity: 1 !important;
    ///   }
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @keyframes foo {
    ///   from {
    ///     opacity: 0;
    ///   }
    ///   to {
    ///     opacity: 1;
    ///   }
    /// }
    /// ```
    "keyframe-declaration-no-important", correctness, recommended = true, short_description = "Disallow !important within keyframe declarations";
        #[derive(Debug, Clone)]
    pub struct KeyframeDeclarationNoImportant;
}

/// Diagnostic message reported when `!important` is used inside a `@keyframes` declaration.
const REJECTED_MESSAGE: &str = "Disallowed !important";

impl crate::rules::CssRule for KeyframeDeclarationNoImportant {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        Some(KeyframeDeclarationNoImportant)
    }
    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        self.check_declaration(decl, node, ctx);
    }
}

crate::impl_rule_runner!(KeyframeDeclarationNoImportant, run = [Declaration]);

impl KeyframeDeclarationNoImportant {
    fn check_declaration<'a>(
        &self,
        decl: &'a Declaration<'a>,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if let Some(important) = &decl.important
            && node.flags().in_keyframes()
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
