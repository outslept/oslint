//! Disallows `@use ... as *` (`scss/at-use-no-unnamespaced`).

use regex::Regex;
use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow `@use` without a namespace.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-use-no-unnamespaced/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow usage of `@use` without a namespace.
    ///
    /// ### Why is this bad?
    ///
    /// Loading a module without a namespace pollutes the global scope and hides where a member
    /// comes from.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @use "foo" as *;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @use "foo";
    /// ```
    "scss/at-use-no-unnamespaced", style;
    #[derive(Debug, Clone)]
    pub struct ScssAtUseNoUnnamespaced;
}

impl CssRule for ScssAtUseNoUnnamespaced {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let pattern = Regex::new(r"(as\s*\*)\s*(?:$|with\s*\()").expect("valid regex");
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "use" {
                continue;
            }
            let Some(caps) = pattern.captures(rule.params) else {
                continue;
            };
            let word = caps.get(1).map_or("", |m| m.as_str());
            ctx.report(
                Self::NAME,
                tree.word_span(id, word),
                "Unexpected @use without namespace",
            );
        }
    }
}

crate::impl_rule_runner!(ScssAtUseNoUnnamespaced, run_once);
