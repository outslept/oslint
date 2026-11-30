//! Disallows specified operators in attribute selectors (`selector-attribute-operator-disallowed-list`).

use oxc_css_parser::ast::QualifiedRule;

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{for_each_selector_attribute_operator, parse_primary_strings},
};

/// Formats the diagnostic message when a disallowed attribute operator is used.
#[must_use]
pub fn rejected_message(operator: &str) -> String {
    format!("Disallowed operator \"{operator}\"")
}

crate::define_stx_lint! {
    /// Disallows listed operators in attribute selectors.
    ///
    /// Set to a literal operator or a list of operators, such as `["*=", "~="]`.
    /// Attribute presence selectors have no operator and are not checked. Does not fix violations.
    ///
    /// Example: `[class*="foo"] {}` is disallowed when `*=` is listed.
    "selector-attribute-operator-disallowed-list", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorAttributeOperatorDisallowedList {
        /// Disallowed attribute selector operators.
        disallowed: Vec<String>,
    }
}

impl SelectorAttributeOperatorDisallowedList {
    /// Creates a new rule instance from the primary configuration value.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            disallowed: parse_primary_strings(primary),
        }
    }
}

impl Rule for SelectorAttributeOperatorDisallowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        let raw = ctx.slice(rule.selector.span);
        for_each_selector_attribute_operator(raw, rule.selector.span.start, |operator, span| {
            if self.disallowed.iter().any(|o| o == operator) {
                ctx.report(Self::NAME, span, rejected_message(operator));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_default_config() {
        let pass = vec![
            "a[target] { }",
            "a[target=\"_blank\"] { }",
            "[class|=\"top\"] { }",
            "[class^=top] { }",
            "[class$=\"test\"] { }",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "/* stylelint-disable-next-line selector-attribute-operator-disallowed-list */\na[class*=\"foo\"], /* stylelint-disable-next-line selector-attribute-operator-disallowed-list */\na[id~=\"foo\"],\n/* stylelint-disable-next-line selector-attribute-operator-disallowed-list */\na[data-foo*=\"foo\"]\n{ }",
        ];
        let fail = vec![
            reject(
                "[title~=\"flower\"] { }",
                None,
                rejected_message("~="),
                (1, 7, 1, 9),
            ),
            reject(
                "[ title~=\"flower\" ] { }",
                None,
                rejected_message("~="),
                (1, 8, 1, 10),
            ),
            reject(
                "[title ~= \"flower\"] { }",
                None,
                rejected_message("~="),
                (1, 8, 1, 10),
            ),
            reject(
                "[class*=test] { }",
                None,
                rejected_message("*="),
                (1, 7, 1, 9),
            ),
            reject_warnings(
                "/* a comment */\na[class*=\"foo\"], /* a comment */\na[id~=\"foo\"],\n/* a comment */\na[data-foo*=\"foo\"]\n{ }",
                None,
                vec![
                    (rejected_message("*="), (2, 8, 2, 10)),
                    (rejected_message("~="), (3, 5, 3, 7)),
                    (rejected_message("*="), (5, 11, 5, 13)),
                ],
            ),
        ];
        Tester::new(
            "selector-attribute-operator-disallowed-list",
            json!(["*=", "~="]),
            &pass,
            &fail,
        )
        .test();

        Tester::new(
            "selector-attribute-operator-disallowed-list",
            json!("*="),
            ["a[target=\"_blank\"] { }"],
            [reject(
                "[title*=\"foo\"] { }",
                None,
                rejected_message("*="),
                (1, 7, 1, 9),
            )],
        )
        .test();
    }

    #[test]
    fn escapes_comments_and_non_standard_rules() {
        let pass = vec!["a[data\\*=foo] { }", "a[/* *= */ target=\"_blank\"] { }"];
        let fail = vec![reject(
            "a[/* comment */ title*=\"flower\"] { }",
            None,
            rejected_message("*="),
            (1, 22, 1, 24),
        )];
        Tester::new(
            "selector-attribute-operator-disallowed-list",
            json!(["*="]),
            &pass,
            &fail,
        )
        .test();

        Tester::new(
            "selector-attribute-operator-disallowed-list",
            json!(["*="]),
            [
                "%foo[title*=\"flower\"] { }",
                ".#{$foo}[title*=\"flower\"] { }",
            ],
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
