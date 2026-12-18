//! Specifies a pattern for Sass variables (`scss/dollar-variable-pattern`).

use serde_json::Value;

use super::common::{NodeKind, tree};
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{PatternMatcher, secondary_has_flag},
};

crate::define_oxstyle_rule! {
    /// Specify a pattern for Sass variables.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/dollar-variable-pattern/README.md>
    ///
    /// ### What it does
    ///
    /// Specify a pattern for Sass-like variables.
    ///
    /// ### Why is this bad?
    ///
    /// A consistent naming pattern keeps Sass variables easy to find and distinguishes them
    /// from CSS custom properties.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// /* stylelint scss/dollar-variable-pattern: /foo-.+/ */
    /// a { $boo-bar: 0; }
    /// a { $fooBar: 0; }
    ///
    /// /* stylelint scss/dollar-variable-pattern: /[a-z][a-zA-Z]+/ */
    /// a { $foo-bar: 0; }
    /// a { $FooBar: 0; }
    /// a { $fooBar-baz: 0; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// /* stylelint scss/dollar-variable-pattern: /foo-.+/ */
    /// a { $foo-bar: 0; }
    /// a { $foo-bar-baz: 0; }
    /// a { $foo-barBaz: 0; }
    /// a { $boo-foo-bar: 0; }
    ///
    /// /* stylelint scss/dollar-variable-pattern: /[a-z][a-zA-Z]+/ */
    /// a { $fooBar: 0; }
    /// a { $fooBarBaz: 0; }
    /// ```
    "scss/dollar-variable-pattern", style;
    #[derive(Debug, Clone)]
    pub struct ScssDollarVariablePattern {
        matcher: PatternMatcher,
        ignore_local: bool,
        ignore_global: bool,
    }
}

impl CssRule for ScssDollarVariablePattern {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let raw = primary?.as_str()?;
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            matcher: PatternMatcher::new(Some(raw)),
            ignore_local: secondary_has_flag(secondary, "ignore", "local"),
            ignore_global: secondary_has_flag(secondary, "ignore", "global"),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let NodeKind::Declaration { prop, .. } = tree.nodes[id].kind else {
                continue;
            };
            let Some(variable_name) = prop.strip_prefix('$') else {
                continue;
            };
            let is_root = tree.parent_is_root(id);
            if (self.ignore_global && is_root) || (self.ignore_local && !is_root) {
                continue;
            }
            if self.matcher.is_match(variable_name) {
                continue;
            }
            ctx.report(
                Self::NAME,
                tree.word_span(id, prop),
                format!(
                    "Expected \"{variable_name}\" to match pattern \"{}\"",
                    self.matcher.raw_pattern
                ),
            );
        }
    }
}

crate::impl_rule_runner!(ScssDollarVariablePattern, run_once);
