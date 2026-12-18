//! Controls whitespace before the colon in Sass variables (`scss/dollar-variable-colon-space-before`).

use serde_json::Value;

use super::common::{space_before_violation, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require or disallow whitespace before `:` in `$variable` declarations.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/dollar-variable-colon-space-before/README.md>
    ///
    /// ### What it does
    ///
    /// Require a single space or disallow whitespace before the colon in `$`-variable
    /// declarations.
    ///
    /// ### Why is this bad?
    ///
    /// A consistent space before the colon keeps `$variable` declarations easy to read.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a { $var: 10px }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a { $var : 10px }
    /// ```
    "scss/dollar-variable-colon-space-before", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssDollarVariableColonSpaceBefore {
        always: bool,
    }
}

impl CssRule for ScssDollarVariableColonSpaceBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(decl) = tree.nodes[id].decl() else {
                continue;
            };
            if !decl.prop.starts_with('$') {
                continue;
            }
            let Some(colon_rel) = decl.between.find(':') else {
                continue;
            };
            let colon_pos = decl.prop_span.end + colon_rel as u32;
            if !space_before_violation(tree.source, colon_pos as usize, self.always) {
                continue;
            }
            let message = if self.always {
                "Expected single space before \":\""
            } else {
                "Unexpected whitespace before \":\""
            };
            let replacement = if self.always { " :" } else { ":" };
            let new_between = format!("{replacement}{}", &decl.between[colon_rel + 1..]);
            let span = oxc_css_parser::Span {
                start: decl.prop_span.end,
                end: decl.value_span.start,
            };
            let fix = Fix::single(span, new_between).with_node(tree.nodes[id].range);
            ctx.report_with_fix(
                Self::NAME,
                oxc_css_parser::Span {
                    start: colon_pos,
                    end: colon_pos,
                },
                message,
                fix,
            );
        }
    }
}

crate::impl_rule_runner!(ScssDollarVariableColonSpaceBefore, run_once);
