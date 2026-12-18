use crate::lint::standard::standard_selector_rule;
use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{attribute_operator, parse_primary_strings},
};
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Disallow specified operators in attribute selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-attribute-operator-disallowed-list>
    ///
    /// ### What it does
    ///
    /// Reports attribute selectors that use one of the listed operators
    /// (`=`, `~=`, `|=`, `^=`, `$=`, `*=`).
    ///
    /// ### Why is this bad?
    ///
    /// Substring operators such as `*=` are slow to match and easy to get
    /// wrong, so some style guides restrict them.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code with `["*=", "~="]`:
    ///
    /// ```css
    /// [class*="col-"] {}
    /// [title~="flower"] {}
    /// ```
    ///
    /// Examples of **correct** code with the same configuration:
    ///
    /// ```css
    /// [target] {}
    /// [target="_blank"] {}
    /// ```
    "selector-attribute-operator-disallowed-list", restriction,
    short_description = "Disallow specified operators in attribute selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorAttributeOperatorDisallowedList {
        disallowed: Vec<String>,
    }
}

pub fn rejected_message(operator: &str) -> String {
    format!("Disallowed operator \"{operator}\"")
}

impl CssRule for SelectorAttributeOperatorDisallowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let disallowed = parse_primary_strings(primary?);
        (!disallowed.is_empty()).then_some(Self { disallowed })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::AttributeSelector(attr) = node.kind() else {
            return;
        };
        let Some(matcher) = &attr.matcher else {
            return;
        };
        let operator = attribute_operator(&matcher.kind);
        if !self.disallowed.iter().any(|o| o == operator) {
            return;
        }
        if standard_selector_rule(ctx, node).is_some() {
            ctx.report(Self::NAME, matcher.span, rejected_message(operator));
        }
    }
}

crate::impl_rule_runner!(
    SelectorAttributeOperatorDisallowedList,
    run = [AttributeSelector]
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_start, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorAttributeOperatorDisallowedList::NAME;

    #[test]
    fn array_config() {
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
            "/* stylelint-disable-next-line selector-attribute-operator-disallowed-list */\n\
             a[class*=\"foo\"], /* stylelint-disable-next-line selector-attribute-operator-disallowed-list */\n\
             a[id~=\"foo\"],\n\
             /* stylelint-disable-next-line selector-attribute-operator-disallowed-list */\n\
             a[data-foo*=\"foo\"]\n\
             { }",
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
                "/* a comment */\n\
                 a[class*=\"foo\"], /* a comment */\n\
                 a[id~=\"foo\"],\n\
                 /* a comment */\n\
                 a[data-foo*=\"foo\"]\n\
                 { }",
                None,
                vec![
                    (rejected_message("*="), (2, 8, 2, 10)),
                    (rejected_message("~="), (3, 5, 3, 7)),
                    (rejected_message("*="), (5, 11, 5, 13)),
                ],
            ),
        ];
        Tester::new(RULE_NAME, json!(["*=", "~="]), pass, fail).test();
    }

    #[test]
    fn string_config() {
        let pass = vec!["a[target=\"_blank\"] { }"];
        let fail = vec![reject_start(
            "[title*=\"foo\"] { }",
            None,
            rejected_message("*="),
            (1, 7),
        )];
        Tester::new(RULE_NAME, json!("*="), pass, fail).test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!(["~="]),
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
