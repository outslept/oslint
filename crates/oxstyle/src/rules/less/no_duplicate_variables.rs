//! Disallows duplicate variable names in Less (`less/no-duplicate-variables`).

use serde_json::Value;

use super::common::{is_each_function, is_standard_syntax_at_rule, is_valid_variable, tree};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow duplicate variable names in Less.
    ///
    /// Reference: <https://github.com/stylelint-less/stylelint-less/blob/main/packages/stylelint-less/src/rules/no-duplicate-variables/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow duplicate variables within a scope.
    ///
    /// ### Why is this bad?
    ///
    /// A duplicate Less variable silently overrides the earlier value within the same scope.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```less
    /// @color: red;
    /// @color: blue;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```less
    /// @color: red;
    /// a { @color: blue; }
    /// ```
    "less/no-duplicate-variables", suspicious;
    #[derive(Debug, Clone)]
    pub struct LessNoDuplicateVariables;
}

impl CssRule for LessNoDuplicateVariables {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            if !tree.nodes[id].is_rule() {
                continue;
            }
            let mut variables: Vec<String> = Vec::new();
            for &child_id in &tree.nodes[id].children {
                let Some(rule) = tree.nodes[child_id].at_rule() else {
                    continue;
                };
                if is_standard_syntax_at_rule(&rule) {
                    continue;
                }
                if !is_valid_variable(&rule) {
                    ctx.report(
                        Self::NAME,
                        tree.word_span(child_id, rule.name),
                        format!("Unexpected Invalid variable  \"{}\"", rule.name),
                    );
                } else if variables.iter().any(|name| name == rule.name) {
                    ctx.report(
                        Self::NAME,
                        tree.word_span(child_id, rule.name),
                        format!("unexpected duplicate property in \"{}\"", rule.name),
                    );
                } else {
                    variables.push(rule.name.to_string());
                }
            }
        }
        let mut global_variables: Vec<String> = Vec::new();
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            if tree.nodes[id].parent != Some(0) {
                continue;
            }
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if is_standard_syntax_at_rule(&rule) || is_each_function(&rule) {
                continue;
            }
            if !is_valid_variable(&rule) {
                ctx.report(
                    Self::NAME,
                    tree.word_span(id, rule.name),
                    format!("Unexpected Invalid variable  \"{}\"", rule.name),
                );
            } else if global_variables.iter().any(|name| name == rule.name) {
                ctx.report(
                    Self::NAME,
                    tree.word_span(id, rule.name),
                    format!("unexpected duplicate property in \"{}\"", rule.name),
                );
            } else {
                global_variables.push(rule.name.to_string());
            }
        }
    }
}

crate::impl_rule_runner!(LessNoDuplicateVariables, run_once);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject_message};
    use serde_json::json;

    #[test]
    fn duplicates() {
        Tester::new(
            LessNoDuplicateVariables::NAME,
            json!([true]),
            ["a { @x: 1; @y: 2; }"],
            [reject_message(
                "a { @x: 1; @x: 2; }",
                None,
                "unexpected duplicate property in \"x\"",
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
