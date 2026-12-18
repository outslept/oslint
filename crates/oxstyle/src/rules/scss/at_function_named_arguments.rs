//! Controls named arguments in SCSS function calls (`scss/at-function-named-arguments`).

use serde_json::Value;

use super::common::{function_calls, parse_arguments, tree};
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{OptionMatcher, parse_option_matchers, secondary_has_flag},
};

crate::define_oxstyle_rule! {
    /// Require or disallow named arguments in SCSS function calls.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-function-named-arguments/README.md>
    ///
    /// ### What it does
    ///
    /// Checks that arguments in calls to user-defined Sass functions are passed by name.
    ///
    /// ### Why is this bad?
    ///
    /// Named arguments make calls with several parameters easier to read and independent of
    /// parameter order.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// .foo {
    ///   animation: animation(250ms, 100ms, infinite);
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// .foo {
    ///   animation: animation($duration: 250ms);
    /// }
    /// ```
    "scss/at-function-named-arguments", style;
    #[derive(Debug, Clone)]
    pub struct ScssAtFunctionNamedArguments {
        always: bool,
        ignore_single_argument: bool,
        ignore_functions: Vec<OptionMatcher>,
    }
}

impl CssRule for ScssAtFunctionNamedArguments {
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
            ignore_functions: parse_option_matchers(secondary, "ignoreFunctions"),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some((value, value_span)) = tree.nodes[id]
                .decl()
                .map(|decl| (decl.value, decl.value_span))
            else {
                continue;
            };
            for call in function_calls(source, value_span) {
                if call.name.is_empty()
                    || crate::rules::standard::function_no_unknown::is_known_function(call.name)
                {
                    continue;
                }
                let stripped = call.name.strip_prefix("#{").unwrap_or(call.name);
                if self.ignore_functions.iter().any(|m| m.is_match(stripped)) {
                    continue;
                }
                let args = parse_arguments(source, call.open_paren, call.close_paren);
                if args.len() == 1 && self.ignore_single_argument {
                    continue;
                }
                let _ = value;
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
                        "Expected a named parameter to be used in function call"
                    } else {
                        "Unexpected a named parameter in function call"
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
}

crate::impl_rule_runner!(ScssAtFunctionNamedArguments, run_once);
