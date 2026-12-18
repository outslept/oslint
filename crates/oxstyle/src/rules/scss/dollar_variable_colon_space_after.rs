//! Controls whitespace after the colon in Sass variables (`scss/dollar-variable-colon-space-after`).

use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule, utils::is_js_whitespace};

crate::define_oxstyle_rule! {
    /// Require or disallow whitespace after `:` in `$variable` declarations.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/dollar-variable-colon-space-after/README.md>
    ///
    /// ### What it does
    ///
    /// Require or disallow whitespace after the colon in `$`-variable declarations.
    ///
    /// ### Why is this bad?
    ///
    /// A consistent space after the colon keeps `$variable` declarations easy to read.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a { $var :10px }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a { $var : 10px }
    /// ```
    "scss/dollar-variable-colon-space-after", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssDollarVariableColonSpaceAfter {
        expectation: &'static str,
    }
}

impl CssRule for ScssDollarVariableColonSpaceAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let expectation = match primary?.as_str()? {
            "always" => "always",
            "never" => "never",
            "always-single-line" => "always-single-line",
            "at-least-one-space" => "at-least-one-space",
            _ => return None,
        };
        Some(Self { expectation })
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
            let after = &decl.between[colon_rel + 1..];
            let violation = match self.expectation {
                "never" => after
                    .as_bytes()
                    .first()
                    .is_some_and(|b| is_js_whitespace(*b as char)),
                "always-single-line" => !decl.value.contains('\n') && after != " ",
                "always" => after.as_bytes().first().is_none_or(|b| {
                    *b != b' '
                        || after
                            .as_bytes()
                            .get(1)
                            .is_some_and(|b| is_js_whitespace(*b as char))
                }),
                "at-least-one-space" => !after.starts_with(' '),
                _ => false,
            };
            if !violation {
                continue;
            }
            let message = match self.expectation {
                "never" => "Unexpected whitespace after \":\"",
                "always-single-line" => {
                    "Expected single space after \":\" with a single-line value"
                }
                "always" => "Expected single space after \":\"",
                "at-least-one-space" => "Expected at least one space after \":\"",
                _ => "",
            };
            let new_between = match self.expectation {
                "never" => format!("{}:", &decl.between[..colon_rel]),
                "always-single-line" if decl.value.contains('\n') => decl.between.to_string(),
                "at-least-one-space" => {
                    if after.starts_with(' ') {
                        decl.between.to_string()
                    } else {
                        format!("{}: {}", &decl.between[..colon_rel], after)
                    }
                }
                _ => format!("{}: ", &decl.between[..colon_rel]),
            };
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

crate::impl_rule_runner!(ScssDollarVariableColonSpaceAfter, run_once);
