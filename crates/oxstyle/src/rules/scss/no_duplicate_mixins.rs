//! Disallows duplicate mixins (`scss/no-duplicate-mixins`).

use std::collections::HashMap;

use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow duplicate mixins.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/no-duplicate-mixins/README.md>
    ///
    /// ### What it does
    ///
    /// Reports duplicate `@mixin` definitions within a stylesheet.
    ///
    /// ### Why is this bad?
    ///
    /// Duplicate mixin definitions make it unclear which implementation is used.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @mixin font-size-default {
    ///   font-size: 16px;
    /// }
    /// @mixin font-size-default {
    ///   font-size: 18px;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @mixin font-size-default {
    ///   font-size: 16px;
    /// }
    /// @mixin font-size-lg {
    ///   font-size: 18px;
    /// }
    /// ```
    "scss/no-duplicate-mixins", suspicious;
    #[derive(Debug, Clone)]
    pub struct ScssNoDuplicateMixins;
}

impl CssRule for ScssNoDuplicateMixins {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let mut mixins: HashMap<String, usize> = HashMap::new();
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "mixin" {
                continue;
            }
            let name = at_rule_base_name(rule.params);
            let parent = tree.nodes[id].parent.unwrap_or(0);
            if let Some(&previous_parent) = mixins.get(&name) {
                let different_scopes =
                    previous_parent != parent && previous_parent != 0 && parent != 0;
                if different_scopes {
                    continue;
                }
                ctx.report(
                    Self::NAME,
                    tree.word_span(id, &name),
                    format!("Unexpected duplicate mixin {name}"),
                );
                mixins.remove(&name);
            }
            mixins.insert(name, parent);
        }
    }
}

pub(super) fn at_rule_base_name(params: &str) -> String {
    if let Some(start) = params.find('(')
        && let Some(relative_end) = params[start + 1..].find(')')
    {
        let end = start + 1 + relative_end;
        return format!("{}{}", &params[..start], &params[end + 1..])
            .trim()
            .to_string();
    }
    params.trim().to_string()
}

crate::impl_rule_runner!(ScssNoDuplicateMixins, run_once);
