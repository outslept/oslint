//! Requires or disallows empty lines before Sass variables (`scss/dollar-variable-empty-line-before`).

use serde_json::Value;

use super::common::tree;
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::CssRule,
    utils::{has_empty_line, secondary_bool, secondary_str_list},
};

crate::define_oxstyle_rule! {
    /// Require or disallow empty lines before `$variable` declarations.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/dollar-variable-empty-line-before/README.md>
    ///
    /// ### What it does
    ///
    /// Require an empty line or disallow empty lines before `$`-variable declarations. If the
    /// `$`-variable declaration is the first declaration in a file, it's ignored.
    ///
    /// ### Why is this bad?
    ///
    /// A blank line before `$variable` declarations separates them from neighboring code.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @import "1.css";
    /// $var2: 200px;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// $var: 100px; // The first declaration in a stylesheet
    /// ```
    "scss/dollar-variable-empty-line-before", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssDollarVariableEmptyLineBefore {
        always: bool,
        except: Vec<String>,
        ignore: Vec<String>,
        disable_fix: bool,
    }
}

impl CssRule for ScssDollarVariableEmptyLineBefore {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            always,
            except: secondary_str_list(secondary, "except"),
            ignore: secondary_str_list(secondary, "ignore"),
            disable_fix: secondary_bool(secondary, "disableFix").unwrap_or(false),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(prop) = tree.nodes[id].decl().map(|d| d.prop) else {
                continue;
            };
            if !prop.starts_with('$') {
                continue;
            }
            if tree.nodes[id].parent == Some(0) && tree.prev_sibling(id).is_none() {
                continue;
            }
            let prev = tree.prev_sibling(id);
            let prev_is_comment = prev.is_some_and(|p| tree.nodes[p].is_comment());
            let prev_is_var = prev.is_some_and(|p| {
                tree.nodes[p]
                    .decl()
                    .is_some_and(|d| d.prop.starts_with('$'))
            });
            if self.ignore.iter().any(|v| v == "after-comment") && prev_is_comment {
                continue;
            }
            if self.ignore.iter().any(|v| v == "inside-single-line-block")
                && tree.nodes[id].parent != Some(0)
                && tree
                    .parent(id)
                    .is_some_and(|p| !tree.nodes[p].text.contains('\n'))
            {
                continue;
            }
            if self.ignore.iter().any(|v| v == "after-dollar-variable") && prev_is_var {
                continue;
            }
            let mut expect = self.always;
            if self.except.iter().any(|v| v == "first-nested") && prev.is_none() {
                expect = !expect;
            }
            if self.except.iter().any(|v| v == "after-comment") && prev_is_comment {
                expect = !expect;
            }
            if self.except.iter().any(|v| v == "after-dollar-variable") && prev_is_var {
                expect = !expect;
            }
            let before = tree.nodes[id].before;
            if expect == has_empty_line(before) {
                continue;
            }
            let fix = (!self.disable_fix).then(|| {
                let newline = super::common::newline(tree.source);
                let mut new_before = before.to_string();
                if expect && !has_empty_line(before) {
                    new_before = add_empty_before(before, newline);
                    if self.except.iter().any(|v| v == "first-nested") && !before.contains(newline)
                    {
                        new_before = format!("{newline}{newline}");
                    }
                } else if !expect && has_empty_line(before) {
                    new_before = remove_empty_before(before, newline);
                }
                let span = oxc_css_parser::Span {
                    start: tree.nodes[id].before_start,
                    end: tree.nodes[id].start,
                };
                Fix::single(span, new_before).with_node(tree.nodes[id].range)
            });
            ctx.report_with_fix(
                Self::NAME,
                tree.nodes[id].range,
                if expect {
                    "Expected an empty line before $-variable"
                } else {
                    "Unexpected empty line before $-variable"
                },
                fix,
            );
        }
    }
}

pub(super) fn add_empty_before(before: &str, newline: &str) -> String {
    if let Some(index) = before.find(newline) {
        format!("{}{newline}{}", &before[..index], &before[index..])
    } else {
        format!("{newline}{newline}{before}")
    }
}

pub(super) fn remove_empty_before(before: &str, newline: &str) -> String {
    let mut out = if before.starts_with("\n\r\n") {
        format!("\r\n{}", before.strip_prefix("\n\r\n").unwrap_or(before))
    } else {
        before.to_string()
    };
    let pair = format!("{newline}{newline}");
    while out.contains(&pair) {
        out = out.replacen(&pair, newline, 1);
    }
    out
}

crate::impl_rule_runner!(ScssDollarVariableEmptyLineBefore, run_once);
