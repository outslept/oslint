//! Disallows divided nested property groups (`scss/declaration-nested-properties-no-divided-groups`).

use std::collections::HashMap;

use serde_json::Value;

use super::common::{NodeKind, parse_nested_prop_name, tree};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require all nested properties of a namespace to be in one group.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/declaration-nested-properties-no-divided-groups/README.md>
    ///
    /// ### What it does
    ///
    /// Requires nested properties of the same namespace to stay in one group. A namespace is
    /// everything before the first `-` in a property name, such as `margin` in `margin-bottom`.
    ///
    /// ### Why is this bad?
    ///
    /// Splitting declarations of the same property namespace into several nested groups breaks
    /// the logical grouping.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a {
    ///   background: url(img.png) center {
    ///     size: auto;
    ///   }
    ///   background: {
    ///     repeat: no-repeat;
    ///   }
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a {
    ///   background: url(img.png) center {
    ///     size: auto;
    ///   }
    ///   background-repeat: no-repeat;
    /// }
    /// ```
    "scss/declaration-nested-properties-no-divided-groups", style;
    #[derive(Debug, Clone)]
    pub struct ScssDeclarationNestedPropertiesNoDividedGroups;
}

impl CssRule for ScssDeclarationNestedPropertiesNoDividedGroups {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for container in 1..tree.nodes.len() {
            if !tree.nodes[container].is_rule() && !tree.nodes[container].is_at_rule() {
                continue;
            }
            let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
            let mut order: Vec<String> = Vec::new();
            for &child_id in &tree.nodes[container].children {
                let name = match tree.nodes[child_id].kind {
                    NodeKind::Rule { selector, .. } => parse_nested_prop_name(selector),
                    NodeKind::Declaration { prop, .. }
                        if tree.nodes[child_id].open_brace.is_some() =>
                    {
                        (!prop.is_empty()).then(|| prop.to_string())
                    }
                    _ => None,
                };
                let Some(name) = name else {
                    continue;
                };
                if !groups.contains_key(&name) {
                    order.push(name.clone());
                }
                groups.entry(name).or_default().push(child_id);
            }
            for namespace in order {
                let Some(list) = groups.remove(&namespace) else {
                    continue;
                };
                if list.len() <= 1 {
                    continue;
                }
                for child_id in list {
                    ctx.report(
                        Self::NAME,
                        tree.word_span(child_id, &namespace),
                        format!(
                            "Expected all nested properties of \"{namespace}\" namespace to be in one nested group"
                        ),
                    );
                }
            }
        }
    }
}

crate::impl_rule_runner!(ScssDeclarationNestedPropertiesNoDividedGroups, run_once);
