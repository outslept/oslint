//! Disallows assignments to namespaced variables (`scss/dollar-variable-no-namespaced-assignment`).

use regex::Regex;
use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow assigning to a namespaced `$variable`.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/dollar-variable-no-namespaced-assignment/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow assignment to namespaced variables.
    ///
    /// ### Why is this bad?
    ///
    /// Assigning to `namespace.$variable` mutates another module's state and makes data flow
    /// harder to follow.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// imported.$foo: 1;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a { b: imported.$foo-bar; }
    /// a { $foo: 0; }
    /// ```
    "scss/dollar-variable-no-namespaced-assignment", correctness;
    #[derive(Debug, Clone)]
    pub struct ScssDollarVariableNoNamespacedAssignment;
}

impl CssRule for ScssDollarVariableNoNamespacedAssignment {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let pattern = Regex::new(r"^[^$.]+\.\$.").expect("valid regex");
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(prop) = tree.nodes[id].decl().map(|decl| decl.prop) else {
                continue;
            };
            if !pattern.is_match(prop) {
                continue;
            }
            ctx.report(
                Self::NAME,
                tree.nodes[id].range,
                "Unexpected assignment to a namespaced $ variable",
            );
        }
    }
}

crate::impl_rule_runner!(ScssDollarVariableNoNamespacedAssignment, run_once);
