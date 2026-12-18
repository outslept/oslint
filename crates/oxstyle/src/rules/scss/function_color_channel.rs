//! Requires `color.channel()` instead of deprecated color channel functions (`scss/function-color-channel`).

use serde_json::Value;

use super::common::{function_calls, tree};
use crate::{context::LintContext, rules::CssRule};

const FUNCTIONS: &[&str] = &[
    "color.alpha",
    "color.blackness",
    "color.blue",
    "color.green",
    "color.hue",
    "color.lightness",
    "color.red",
    "color.saturation",
    "color.whiteness",
    "alpha",
    "blackness",
    "blue",
    "green",
    "hue",
    "lightness",
    "opacity",
    "red",
    "saturation",
];

crate::define_oxstyle_rule! {
    /// Require the `color.channel` function.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/function-color-channel/README.md>
    ///
    /// ### What it does
    ///
    /// Prefer `color.channel()` over the legacy color channel helpers such as `color.alpha()`,
    /// `color.red()`, and `color.lightness()`.
    ///
    /// ### Why is this bad?
    ///
    /// `color.channel()` replaces several legacy color helpers with one consistent module API.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @use "sass:color";
    /// p {
    ///   opacity: color.alpha(rgb(210, 225, 221, 0.4));
    ///   opacity: alpha(#abcdef80);
    ///   opacity: opacity($my-color);
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// p {
    ///   opacity: color.channel(rgb(210, 225, 221, 0.4), "alpha");
    /// }
    /// ```
    "scss/function-color-channel", style;
    #[derive(Debug, Clone)]
    pub struct ScssFunctionColorChannel;
}

impl CssRule for ScssFunctionColorChannel {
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
            if decl.prop == "filter" {
                continue;
            }
            for call in function_calls(source, decl.value_span) {
                if !FUNCTIONS.contains(&call.name) {
                    continue;
                }
                ctx.report(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start: call.name_start,
                        end: call.name_start + call.name.len() as u32,
                    },
                    "Expected the color.channel function to be used",
                );
            }
        }
    }
}

crate::impl_rule_runner!(ScssFunctionColorChannel, run_once);
