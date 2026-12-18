//! Requires `scale-color()` instead of relative color functions (`scss/function-color-relative`).

use serde_json::Value;

use super::common::{function_calls, tree};
use crate::{context::LintContext, rules::CssRule};

const FUNCTIONS: &[&str] = &[
    "saturate",
    "desaturate",
    "darken",
    "lighten",
    "opacify",
    "fade-in",
    "transparentize",
    "fade-out",
];

crate::define_oxstyle_rule! {
    /// Require the `scale-color` function.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/function-color-relative/README.md>
    ///
    /// ### What it does
    ///
    /// Prefer `scale-color()` over the legacy relative color helpers such as `darken()`,
    /// `lighten()`, and `saturate()`.
    ///
    /// ### Why is this bad?
    ///
    /// The legacy color functions are deprecated in favor of module functions such as
    /// `color.scale()`.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// p {
    ///    color: saturate(blue, 20%);
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    ///  p {
    ///    color: scale-color(blue, $alpha: -40%);
    ///  }
    /// ```
    "scss/function-color-relative", style;
    #[derive(Debug, Clone)]
    pub struct ScssFunctionColorRelative;
}

impl CssRule for ScssFunctionColorRelative {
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
            let calls = function_calls(source, decl.value_span);
            let is_filter = decl.prop == "filter";
            for call in &calls {
                let report = if is_filter {
                    if call.name != "drop-shadow" {
                        continue;
                    }
                    let inner: Vec<_> = calls
                        .iter()
                        .filter(|color| {
                            FUNCTIONS.contains(&color.name)
                                && color.name_start > call.open_paren
                                && color.name_start < call.close_paren
                        })
                        .collect();
                    for color in inner {
                        ctx.report(
                            Self::NAME,
                            oxc_css_parser::Span {
                                start: color.name_start,
                                end: color.name_start + color.name.len() as u32,
                            },
                            "Expected the scale-color function to be used",
                        );
                    }
                    false
                } else {
                    FUNCTIONS.contains(&call.name)
                };
                if report {
                    ctx.report(
                        Self::NAME,
                        oxc_css_parser::Span {
                            start: call.name_start,
                            end: call.name_start + call.name.len() as u32,
                        },
                        "Expected the scale-color function to be used",
                    );
                }
            }
        }
    }
}

crate::impl_rule_runner!(ScssFunctionColorRelative, run_once);
