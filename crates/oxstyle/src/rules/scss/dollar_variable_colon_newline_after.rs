//! Requires a newline after the colon in Sass variables (`scss/dollar-variable-colon-newline-after`).

use serde_json::Value;

use super::common::{newline, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule, utils::secondary_bool};

crate::define_oxstyle_rule! {
    /// Require a newline after `:` in `$variable` declarations.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/dollar-variable-colon-newline-after/README.md>
    ///
    /// ### What it does
    ///
    /// Require a newline after the colon in `$`-variable declarations.
    ///
    /// ### Why is this bad?
    ///
    /// The position of the newline after the colon should follow one convention so long
    /// variable declarations stay predictable.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// $var:100px;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// $var:
    ///   100px;
    /// ```
    "scss/dollar-variable-colon-newline-after", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssDollarVariableColonNewlineAfter {
        always: bool,
        multi_line: bool,
        disable_fix: bool,
    }
}

impl CssRule for ScssDollarVariableColonNewlineAfter {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let (always, multi_line) = match primary?.as_str()? {
            "always" => (true, false),
            "always-multi-line" => (true, true),
            _ => return None,
        };
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            always,
            multi_line,
            disable_fix: secondary_bool(secondary, "disableFix").unwrap_or(false),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let newline = newline(tree.source);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(decl) = tree.nodes[id].decl() else {
                continue;
            };
            if !decl.prop.starts_with('$') {
                continue;
            }
            let value = decl.value.trim();
            let starts_paren = value.starts_with('(');
            let ends_paren = value.ends_with(')')
                || value
                    .strip_suffix("!default")
                    .is_some_and(|v| v.trim_end().ends_with(')'));
            if starts_paren && ends_paren && value.contains('\n') {
                continue;
            }
            let Some(colon_rel) = decl.between.find(':') else {
                continue;
            };
            let colon_pos = decl.prop_span.end + colon_rel as u32;
            let after = &decl.between[colon_rel + 1..];
            let immediate_newline = after.starts_with('\n') || after.starts_with("\r\n");
            if self.multi_line && !decl.value.contains('\n') {
                continue;
            }
            if immediate_newline {
                continue;
            }
            let message = if self.multi_line {
                "Expected newline after \":\" with a multi-line value"
            } else {
                "Expected newline after \":\""
            };
            let fix = (!self.disable_fix).then(|| {
                let prefix = if self.multi_line {
                    decl.value
                        .split(newline)
                        .nth(1)
                        .map(|line| {
                            let ws_len = line.len() - line.trim_start().len();
                            line[..ws_len].to_string()
                        })
                        .unwrap_or_default()
                } else {
                    tree.nodes[id].before.replacen(newline, "", 1)
                };
                let new_between = format!("{}:{newline}{prefix}", &decl.between[..colon_rel]);
                let span = oxc_css_parser::Span {
                    start: decl.prop_span.end,
                    end: decl.value_span.start,
                };
                Fix::single(span, new_between).with_node(tree.nodes[id].range)
            });
            let _ = self.always;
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

crate::impl_rule_runner!(ScssDollarVariableColonNewlineAfter, run_once);
