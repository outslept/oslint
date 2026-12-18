use crate::lint::standard::standard_selector_rule;
use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{attribute_operator, parse_primary_strings},
};
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Specify a list of allowed operators in attribute selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-attribute-operator-allowed-list>
    ///
    /// ### What it does
    ///
    /// Reports attribute selectors whose operator (`=`, `~=`, `|=`, `^=`,
    /// `$=`, `*=`) is not in the configured list. Presence-only selectors such
    /// as `[target]` have no operator and are never reported.
    ///
    /// ### Why is this bad?
    ///
    /// Substring operators such as `*=` are slow to match and easy to get
    /// wrong, so some style guides allow only a small set of operators.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code with `["=", "|="]`:
    ///
    /// ```css
    /// [title~="flower"] {}
    /// [class*="col-"] {}
    /// ```
    ///
    /// Examples of **correct** code with the same configuration:
    ///
    /// ```css
    /// [target] {}
    /// [target="_blank"] {}
    /// [class|="top"] {}
    /// ```
    "selector-attribute-operator-allowed-list", restriction,
    short_description = "Specify a list of allowed operators in attribute selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorAttributeOperatorAllowedList {
        allowed: Vec<String>,
    }
}

#[must_use]
pub fn rejected_message(operator: &str) -> String {
    format!("Disallowed operator \"{operator}\"")
}

impl CssRule for SelectorAttributeOperatorAllowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let primary = primary?;
        // An empty array is a valid config here: it allows no operator at all.
        matches!(primary, Value::String(_) | Value::Array(_)).then(|| Self {
            allowed: parse_primary_strings(primary),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::AttributeSelector(attr) = node.kind() else {
            return;
        };
        let Some(matcher) = &attr.matcher else {
            return;
        };
        let operator = attribute_operator(&matcher.kind);
        if self.allowed.iter().any(|o| o == operator) {
            return;
        }
        if standard_selector_rule(ctx, node).is_some() {
            ctx.report(Self::NAME, matcher.span, rejected_message(operator));
        }
    }
}

crate::impl_rule_runner!(
    SelectorAttributeOperatorAllowedList,
    run = [AttributeSelector]
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorAttributeOperatorAllowedList::NAME;

    #[test]
    fn array_config() {
        let pass = vec![
            "a[target] { }",
            "a[target=\"_blank\"] { }",
            "[class|=\"top\"] { }",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "/* stylelint-disable-next-line selector-attribute-operator-allowed-list */\na[class*=\"foo\"], /* stylelint-disable-next-line selector-attribute-operator-allowed-list */\na[id*=\"foo\"],\n/* stylelint-disable-next-line selector-attribute-operator-allowed-list */\na[data-foo*=\"foo\"]\n{ }",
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
                "[class^=top] { }",
                None,
                rejected_message("^="),
                (1, 7, 1, 9),
            ),
            reject(
                "[class$=\"test\"] { }",
                None,
                rejected_message("$="),
                (1, 7, 1, 9),
            ),
            reject(
                "[class*=test] { }",
                None,
                rejected_message("*="),
                (1, 7, 1, 9),
            ),
            reject_warnings(
                "/* a comment */\na[class*=\"foo\"], /* a comment */\na[id*=\"foo\"],\n/* a comment */\na[data-foo*=\"foo\"]\n{ }",
                None,
                vec![
                    (rejected_message("*="), (2, 8, 2, 10)),
                    (rejected_message("*="), (3, 5, 3, 7)),
                    (rejected_message("*="), (5, 11, 5, 13)),
                ],
            ),
        ];
        Tester::new(RULE_NAME, json!(["=", "|="]), pass, fail).test();
    }

    #[test]
    fn string_config() {
        let pass = vec!["a[target=\"_blank\"] { }"];
        let fail = vec![reject(
            "[title~=\"flower\"] { }",
            None,
            rejected_message("~="),
            (1, 7, 1, 9),
        )];
        Tester::new(RULE_NAME, json!("="), pass, fail).test();
    }

    #[test]
    fn non_standard_selector_is_ignored() {
        Tester::new(
            RULE_NAME,
            json!(["="]),
            [
                "%foo[title~=\"flower\"] { }",
                ".#{$foo}[title~=\"flower\"] { }",
            ],
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!(["="]),
            ["a[x=y] when (@mode = huge) {}"],
            [reject(
                "a[x~=y] when (@mode = huge) {}",
                None,
                rejected_message("~="),
                (1, 4, 1, 6),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
