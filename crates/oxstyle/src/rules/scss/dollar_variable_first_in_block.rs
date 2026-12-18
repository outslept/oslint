//! Requires Sass variables to be first in a block (`scss/dollar-variable-first-in-block`).

use serde_json::Value;

use super::common::tree;
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{secondary_has_flag, secondary_str_list},
};

crate::define_oxstyle_rule! {
    /// Require `$`-variables to come first in a block.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/dollar-variable-first-in-block/README.md>
    ///
    /// ### What it does
    ///
    /// Require `$`-variable declarations to be placed first in a block (root or a rule).
    ///
    /// ### Why is this bad?
    ///
    /// Putting `$variable` declarations first makes dependencies visible before the rules that
    /// use them.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @import "1.css";
    /// $var: 200px;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// $var: 100px;
    /// @import "1.css";
    /// ```
    "scss/dollar-variable-first-in-block", style;
    #[derive(Debug, Clone)]
    pub struct ScssDollarVariableFirstInBlock {
        ignore_comments: bool,
        ignore_imports: bool,
        except: Vec<String>,
    }
}

impl CssRule for ScssDollarVariableFirstInBlock {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            ignore_comments: secondary_has_flag(secondary, "ignore", "comments"),
            ignore_imports: secondary_has_flag(secondary, "ignore", "imports"),
            except: secondary_str_list(secondary, "except"),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(prop) = tree.nodes[id].decl().map(|decl| decl.prop) else {
                continue;
            };
            if !prop.starts_with('$') {
                continue;
            }
            let parent = tree.nodes[id].parent;
            if self.except.iter().any(|item| item == "root") && parent == Some(0) {
                continue;
            }
            if let Some(parent_id) = parent
                && let Some(parent_rule) = tree.nodes[parent_id].at_rule()
            {
                let name = parent_rule.name;
                let skipped = self.except.iter().any(|item| match item.as_str() {
                    "at-rule" => true,
                    "function" => name == "function",
                    "mixin" => name == "mixin",
                    "if-else" => name == "if" || name == "else",
                    "loops" => matches!(name, "each" | "for" | "while"),
                    _ => false,
                });
                if skipped {
                    continue;
                }
            }
            if let Some(prev) = tree.prev_sibling(id) {
                if tree.nodes[prev]
                    .decl()
                    .is_some_and(|decl| decl.prop.starts_with('$'))
                {
                    continue;
                }
            } else {
                continue;
            }
            let Some(parent_id) = parent else {
                continue;
            };
            let mut preceded_only_by_allowed = true;
            for &sibling in &tree.nodes[parent_id].children {
                if sibling == id {
                    break;
                }
                let is_var = tree.nodes[sibling]
                    .decl()
                    .is_some_and(|decl| decl.prop.starts_with('$'));
                let allowed_comment = self.ignore_comments && tree.nodes[sibling].is_comment();
                let allowed_import = self.ignore_imports
                    && tree.nodes[sibling]
                        .at_rule()
                        .is_some_and(|rule| matches!(rule.name, "import" | "use" | "forward"));
                if !is_var && !allowed_comment && !allowed_import {
                    preceded_only_by_allowed = false;
                }
            }
            if preceded_only_by_allowed {
                continue;
            }
            ctx.report(
                Self::NAME,
                tree.nodes[id].range,
                "Expected $-variable to be first in block",
            );
        }
    }
}

crate::impl_rule_runner!(ScssDollarVariableFirstInBlock, run_once);
