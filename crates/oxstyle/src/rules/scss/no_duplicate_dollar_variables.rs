//! Disallows duplicate Sass variables (`scss/no-duplicate-dollar-variables`).

use std::collections::HashMap;

use serde_json::{Map, Value};

use super::common::{NodeKind, tree};
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{secondary_str, secondary_str_list},
};

#[derive(Clone, Copy, Default)]
struct VarData {
    default_count: i64,
    is_declared: bool,
}

crate::define_oxstyle_rule! {
    /// Disallow duplicate Sass variables.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/no-duplicate-dollar-variables/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow duplicate dollar variables within a stylesheet. A dollar variable is considered
    /// a duplicate if it shadows a variable of the same name (see the
    /// [Sass documentation](https://sass-lang.com/documentation/variables#shadowing)). Two
    /// dollar variables are not duplicates if their scopes are unrelated.
    ///
    /// ### Why is this bad?
    ///
    /// A duplicate variable silently shadows the earlier value, so one definition has no effect
    /// and is easy to miss.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// $a: 1;
    /// $a: 2;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// $a: 1;
    /// $b: 2;
    /// ```
    "scss/no-duplicate-dollar-variables", suspicious;
    #[derive(Debug, Clone)]
    pub struct ScssNoDuplicateDollarVariables {
        ignore_inside: Option<String>,
        ignore_inside_at_rules: Vec<String>,
        ignore_defaults: IgnoreDefaults,
    }
}

#[derive(Debug, Clone, Copy)]
enum IgnoreDefaults {
    Bool(bool),
    Count(i64),
}

impl CssRule for ScssNoDuplicateDollarVariables {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        let secondary = secondary.and_then(Value::as_object);
        Some(Self::from_options(secondary))
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let mut scopes: HashMap<(Vec<usize>, String), VarData> = HashMap::new();
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let NodeKind::Declaration { prop, value, .. } = tree.nodes[id].kind else {
                continue;
            };
            if !prop.starts_with('$') {
                continue;
            }
            let parent = tree.nodes[id].parent;
            let parent_is_at_rule = parent.is_some_and(|p| tree.nodes[p].is_at_rule());
            let parent_parent_is_root = parent
                .and_then(|p| tree.nodes[p].parent)
                .is_some_and(|p| tree.nodes[p].parent.is_none() || p == 0);
            let ignored_at_rule = parent_is_at_rule
                && (self.ignore_inside.as_deref() == Some("at-rule")
                    || (self.ignore_inside.as_deref() == Some("nested-at-rule")
                        && !parent_parent_is_root));
            let ignored_specified = parent_is_at_rule
                && parent
                    .and_then(|p| tree.nodes[p].at_rule())
                    .is_some_and(|rule| {
                        self.ignore_inside_at_rules
                            .iter()
                            .any(|name| name == rule.name)
                    });
            if ignored_at_rule || ignored_specified {
                continue;
            }
            let path = ancestor_path(&tree, id);
            let is_default = value.contains("!default");
            let mut found = VarData::default();
            for depth in 1..=path.len() {
                let key = (path[..depth].to_vec(), prop.to_string());
                if let Some(data) = scopes.get(&key) {
                    found = *data;
                    break;
                }
            }
            if is_declared(found, is_default, self.ignore_defaults) {
                ctx.report(
                    Self::NAME,
                    tree.word_span(id, prop),
                    format!("Unexpected duplicate dollar variable {prop}"),
                );
            }
            let updated = process_data(found, is_default, self.ignore_defaults);
            scopes.insert((path, prop.to_string()), updated);
        }
    }
}

impl ScssNoDuplicateDollarVariables {
    fn from_options(secondary: Option<&Map<String, Value>>) -> Self {
        let ignore_inside = secondary_str(secondary, "ignoreInside").map(str::to_string);
        let ignore_inside_at_rules = secondary_str_list(secondary, "ignoreInsideAtRules");
        let ignore_defaults = match secondary.and_then(|map| map.get("ignoreDefaults")) {
            Some(Value::Bool(value)) => IgnoreDefaults::Bool(*value),
            Some(Value::Number(number)) => IgnoreDefaults::Count(
                number
                    .as_i64()
                    .or_else(|| number.as_f64().map(|f| f as i64))
                    .unwrap_or(1),
            ),
            _ => IgnoreDefaults::Count(1),
        };
        Self {
            ignore_inside,
            ignore_inside_at_rules,
            ignore_defaults,
        }
    }
}

fn process_data(data: VarData, is_default: bool, ignore_defaults: IgnoreDefaults) -> VarData {
    let ignore_enabled = !matches!(ignore_defaults, IgnoreDefaults::Bool(false));
    VarData {
        default_count: if is_default {
            data.default_count + 1
        } else {
            data.default_count
        },
        is_declared: if is_default && ignore_enabled {
            data.is_declared
        } else {
            true
        },
    }
}

fn is_declared(data: VarData, is_default: bool, ignore_defaults: IgnoreDefaults) -> bool {
    if is_default {
        match ignore_defaults {
            IgnoreDefaults::Bool(true) => return false,
            IgnoreDefaults::Count(count) => {
                return data.default_count >= count;
            }
            IgnoreDefaults::Bool(false) => {}
        }
    }
    data.is_declared
}

fn ancestor_path(tree: &super::common::Tree<'_>, id: usize) -> Vec<usize> {
    let mut path = Vec::new();
    let mut current = tree.nodes[id].parent;
    while let Some(id) = current {
        path.push(id);
        current = tree.nodes[id].parent;
    }
    path.reverse();
    path
}

crate::impl_rule_runner!(ScssNoDuplicateDollarVariables, run_once);
