//! Specifies a pattern for Sass function names (`scss/at-function-pattern`).

use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule, utils::PatternMatcher};

crate::define_oxstyle_rule! {
    /// Specify a pattern for Sass function names.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-function-pattern/README.md>
    ///
    /// ### What it does
    ///
    /// Specify a pattern for Sass/SCSS-like function names.
    ///
    /// ### Why is this bad?
    ///
    /// A consistent naming pattern makes Sass functions easier to find and distinguishes them
    /// from mixins and variables.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @function boo-bar ($n) {
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @function foo-bar ($n){
    /// ```
    "scss/at-function-pattern", style;
    #[derive(Debug, Clone)]
    pub struct ScssAtFunctionPattern {
        matcher: PatternMatcher,
    }
}

impl CssRule for ScssAtFunctionPattern {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let raw = primary?.as_str()?;
        Some(Self {
            matcher: PatternMatcher::new(Some(raw)),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "function" {
                continue;
            }
            let name = match rule.params.find('(') {
                Some(index) => rule.params[..index].trim_end(),
                None => rule.params,
            };
            if self.matcher.is_match(name) {
                continue;
            }
            ctx.report(
                Self::NAME,
                tree.word_span(id, name),
                format!(
                    "Expected \"{name}\" to match pattern \"{}\"",
                    self.matcher.raw_pattern
                ),
            );
        }
    }
}

crate::impl_rule_runner!(ScssAtFunctionPattern, run_once);
