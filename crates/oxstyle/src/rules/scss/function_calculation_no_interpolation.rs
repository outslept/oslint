//! Disallows interpolation inside calculation functions (`scss/function-calculation-no-interpolation`).

use serde_json::Value;

use super::common::{function_calls, tree};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow interpolation in `calc()`, `clamp()`, `min()` and `max()`.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/function-calculation-no-interpolation/README.md>
    ///
    /// ### What it does
    ///
    /// Reports interpolation inside `calc()`, `clamp()`, `min()`, and `max()`. Since Sass added
    /// first-class [`calc()`](https://sass-lang.com/documentation/values/calculations/)
    /// support, these functions accept variables and function calls directly, without
    /// interpolation.
    ///
    /// ### Why is this bad?
    ///
    /// Modern Sass calculation functions accept variables directly, so interpolation is
    /// unnecessary and turns values into strings.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// $c: 1;
    /// .a { .b: calc(#{$c + 1}); }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// .a { .b: calc(1 + 1); }
    /// ```
    "scss/function-calculation-no-interpolation", correctness;
    #[derive(Debug, Clone)]
    pub struct ScssFunctionCalculationNoInterpolation;
}

impl CssRule for ScssFunctionCalculationNoInterpolation {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(decl) = tree.nodes[id].decl() else {
                continue;
            };
            if decl.prop.starts_with("--") {
                continue;
            }
            for call in function_calls(source, decl.value_span) {
                if !matches!(call.name, "calc" | "max" | "min" | "clamp") {
                    continue;
                }
                let Some(open) = source.get(call.open_paren as usize..call.close_paren as usize)
                else {
                    continue;
                };
                if open.contains("#{") || open.contains('}') {
                    let pos = open
                        .find("#{")
                        .unwrap_or_else(|| open.find('}').unwrap_or(0));
                    let start = call.open_paren + pos as u32;
                    ctx.report(
                        Self::NAME,
                        oxc_css_parser::Span {
                            start,
                            end: start + 2,
                        },
                        format!("Unexpected interpolation in \"{}\"", call.name),
                    );
                }
            }
        }
    }
}

crate::impl_rule_runner!(ScssFunctionCalculationNoInterpolation, run_once);
