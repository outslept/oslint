//! Controls named arguments in `@include` calls (`scss/at-mixin-named-arguments`).

use serde_json::Value;

use super::common::{parse_arguments, tree};
use crate::{context::LintContext, rules::CssRule, utils::secondary_has_flag};

crate::define_oxstyle_rule! {
    /// Require or disallow named arguments in `@include` calls.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-mixin-named-arguments/README.md>
    ///
    /// ### What it does
    ///
    /// Checks that arguments in `@include` calls are passed by name.
    ///
    /// ### Why is this bad?
    ///
    /// Named arguments make mixin calls with several parameters easier to read and independent
    /// of parameter order.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// .foo {
    ///   @include animation(250ms, 100ms, infinite);
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// .foo {
    ///   @include animation($duration: 250ms);
    /// }
    /// ```
    "scss/at-mixin-named-arguments", style;
    #[derive(Debug, Clone)]
    pub struct ScssAtMixinNamedArguments {
        always: bool,
        ignore_single_argument: bool,
    }
}

impl CssRule for ScssAtMixinNamedArguments {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            always,
            ignore_single_argument: secondary_has_flag(secondary, "ignore", "single-argument"),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "include" {
                continue;
            }
            let params = rule.params;
            let Some(open_rel) = params.find('(') else {
                continue;
            };
            let Some(close_rel) = params.rfind(')') else {
                continue;
            };
            if close_rel <= open_rel + 1 || close_rel + 1 != params.len() {
                continue;
            }
            let open = rule.params_span.start + open_rel as u32;
            let close = rule.params_span.start + close_rel as u32;
            let args = parse_arguments(source, open, close);
            if args.is_empty() || (args.len() == 1 && self.ignore_single_argument) {
                continue;
            }
            for arg in args {
                let report = if self.always {
                    !(arg.key.is_some() && arg.key.is_some_and(|k| k.starts_with('$')))
                } else {
                    arg.key.is_some()
                };
                if !report {
                    continue;
                }
                let message = if self.always {
                    "Expected a named parameter to be used in at-include call"
                } else {
                    "Unexpected a named parameter in at-include call"
                };
                ctx.report(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start: arg.start,
                        end: arg.end,
                    },
                    message,
                );
            }
        }
    }
}

crate::impl_rule_runner!(ScssAtMixinNamedArguments, run_once);
