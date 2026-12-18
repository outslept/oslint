//! Disallows configured functions (`scss/function-disallowed-list`).

use serde_json::Value;

use super::common::{function_calls, tree};
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{OptionMatcher, parse_primary_option_matchers},
};

crate::define_oxstyle_rule! {
    /// Specify a list of disallowed functions.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/function-disallowed-list/README.md>
    ///
    /// ### What it does
    ///
    /// Reports function calls whose names match the configured list of literal strings or
    /// `/regex/` patterns.
    ///
    /// ### Why is this bad?
    ///
    /// A project-specific function list documents which helpers should not appear in
    /// stylesheets.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a { margin-left: math.random(100); }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a { margin-left: math.abs(100); }
    /// ```
    "scss/function-disallowed-list", style;
    #[derive(Debug, Clone)]
    pub struct ScssFunctionDisallowedList {
        disallowed: Vec<OptionMatcher>,
    }
}

impl CssRule for ScssFunctionDisallowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        Some(Self {
            disallowed: parse_primary_option_matchers(primary?),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let (value, span, skip_first) = if let Some(decl) = tree.nodes[id].decl() {
                (decl.value, decl.value_span, false)
            } else if let Some(rule) = tree.nodes[id].at_rule() {
                let skip = matches!(
                    rule.name.to_ascii_lowercase().as_str(),
                    "function" | "include" | "mixin"
                );
                (rule.params, rule.params_span, skip)
            } else {
                continue;
            };
            if value.is_empty() {
                continue;
            }
            let mut first_skipped = !skip_first;
            for call in function_calls(source, span) {
                if !first_skipped {
                    first_skipped = true;
                    continue;
                }
                if call.name.is_empty()
                    || (crate::rules::standard::function_no_unknown::is_known_function(call.name)
                        && !matches!(call.name.to_ascii_lowercase().as_str(), "random" | "regexp"))
                {
                    continue;
                }
                let name = call
                    .name
                    .find('.')
                    .map_or(call.name, |index| &call.name[index + 1..]);
                let matches = self
                    .disallowed
                    .iter()
                    .filter(|matcher| matcher.is_match(name))
                    .count();
                for _ in 0..matches {
                    ctx.report(
                        Self::NAME,
                        tree.word_span(id, name),
                        format!("Unexpected function \"{name}\""),
                    );
                }
            }
        }
    }
}

crate::impl_rule_runner!(ScssFunctionDisallowedList, run_once);
