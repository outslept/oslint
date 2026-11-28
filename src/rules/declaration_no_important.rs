//! Disallows `!important` within declarations (`declaration-no-important`).
//!
//! This rule is a 1:1 behavioral port of Stylelint's official
//! [`declaration-no-important`](https://stylelint.io/user-guide/rules/declaration-no-important/)
//! rule.
//!
//! # Checked Constructs
//!
//! 1. **Declarations with `!important`**: reports any CSS declaration that has
//!    an `!important` annotation (case-insensitive, with or without whitespace
//!    between `!` and `important`), highlighting the exact span from `!` to the
//!    end of `important`.
//! 2. **Ignored constructs**: `!important` occurring inside strings (e.g.
//!    `content: "!important"`) or CSS comments (`/* !important */`) is not a
//!    declaration annotation and is ignored.
//!
//! # Configuration
//!
//! - **Primary option**: `true` (enables the rule). This rule has no secondary
//!   options.

use oxc_css_parser::ast::Declaration;

use crate::{context::LintContext, rules::Rule};

/// Diagnostic message emitted when `!important` is used in a declaration.
const REJECTED_MSG: &str = "Disallowed !important";

crate::define_stx_lint! {
    /// Disallows `!important` in declarations.
    ///
    /// Set the primary option to `true`.
    ///
    /// ```css
    /// a { color: pink !important; } /* reported */
    /// ```
    "declaration-no-important", restriction, short_description = "Disallow !important within declarations";
    #[derive(Debug, Default, Clone, Copy)]
    pub struct DeclarationNoImportant;
}

impl Rule for DeclarationNoImportant {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        if let Some(important) = &decl.important {
            ctx.report(self.name(), important.span, REJECTED_MSG.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DeclarationNoImportant, REJECTED_MSG};
    use crate::{
        rules::RuleMeta,
        tester::{Tester, reject, reject_warnings},
    };
    use serde_json::json;

    const RULE_NAME: &str = DeclarationNoImportant::NAME;

    #[test]
    fn stylelint_default_config() {
        let pass = ["a { color: pink; }"];
        let fail = [
            reject(
                "a { color: pink !important; }",
                None,
                REJECTED_MSG,
                (1, 17, 1, 27),
            ),
            reject(
                "a { color: pink ! important; }",
                None,
                REJECTED_MSG,
                (1, 17, 1, 28),
            ),
            reject(
                "a { color: pink!important; }",
                None,
                REJECTED_MSG,
                (1, 16, 1, 26),
            ),
        ];
        Tester::new(RULE_NAME, json!([true]), pass, fail).test();
    }

    #[test]
    fn additional_edge_cases() {
        let pass = [
            "a { content: \"!important\"; }",
            "a { content: '!important'; }",
            "a { color: pink /* !important */; }",
            "a { background: url(http://example.com/!important.png); }",
        ];
        let fail = [
            reject(
                "a { color: pink !IMPORTANT; }",
                None,
                REJECTED_MSG,
                (1, 17, 1, 27),
            ),
            reject(
                "a { color: pink !ImPoRtAnT; }",
                None,
                REJECTED_MSG,
                (1, 17, 1, 27),
            ),
            reject(
                "@media (min-width: 0) { a { display: block !important; } }",
                None,
                REJECTED_MSG,
                (1, 44, 1, 54),
            ),
            reject_warnings(
                "a { color: pink !important; display: none !important; }",
                None,
                vec![
                    (REJECTED_MSG.to_string(), (1, 17, 1, 27)),
                    (REJECTED_MSG.to_string(), (1, 43, 1, 53)),
                ],
            ),
        ];
        Tester::new(RULE_NAME, json!([true]), pass, fail).test();
    }
}
