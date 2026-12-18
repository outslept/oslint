//! Requires `!default` on Sass variables (`scss/dollar-variable-default`).

use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule, utils::secondary_has_flag};

crate::define_oxstyle_rule! {
    /// Require `!default` flags on Sass variables.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/dollar-variable-default/README.md>
    ///
    /// ### What it does
    ///
    /// Require `!default` flag for `$`-variable declarations.
    ///
    /// ### Why is this bad?
    ///
    /// Values meant to be overridden by consumers need `!default`; without it a later import
    /// replaces the configured value.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// $var: 10px;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// $var: 10px !default;
    /// ```
    "scss/dollar-variable-default", style;
    #[derive(Debug, Clone)]
    pub struct ScssDollarVariableDefault {
        ignore_local: bool,
    }
}

impl CssRule for ScssDollarVariableDefault {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        Some(Self {
            ignore_local: secondary_has_flag(
                secondary.and_then(Value::as_object),
                "ignore",
                "local",
            ),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some((prop, value, ..)) = tree.nodes[id]
                .decl()
                .map(|decl| (decl.prop, decl.value, decl.prop_span, decl.value_span))
            else {
                continue;
            };
            if !prop.starts_with('$') {
                continue;
            }
            if self.ignore_local && !tree.parent_is_root(id) {
                continue;
            }
            if value.to_ascii_lowercase().contains("!default") {
                continue;
            }
            ctx.report(
                Self::NAME,
                tree.nodes[id].range,
                format!("Expected !default flag for \"{prop}\""),
            );
        }
    }
}

crate::impl_rule_runner!(ScssDollarVariableDefault, run_once);
