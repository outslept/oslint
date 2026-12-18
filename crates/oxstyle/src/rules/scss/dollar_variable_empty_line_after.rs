//! Requires or disallows empty lines after Sass variables (`scss/dollar-variable-empty-line-after`).

use serde_json::Value;

use super::common::tree;
use super::dollar_variable_empty_line_before::{add_empty_before, remove_empty_before};
use crate::{
    context::LintContext,
    diagnostic::{Edit, Fix},
    rules::CssRule,
    utils::{has_empty_line, secondary_bool, secondary_str_list},
};

crate::define_oxstyle_rule! {
    /// Require or disallow empty lines after `$variable` declarations.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/dollar-variable-empty-line-after/README.md>
    ///
    /// ### What it does
    ///
    /// Require an empty line or disallow empty lines after `$`-variable declarations. If the
    /// `$`-variable declaration is the last declaration in a file, it's ignored.
    ///
    /// ### Why is this bad?
    ///
    /// A blank line after `$variable` declarations separates configuration from the rules that
    /// follow.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// $var: 200px;
    /// @import '1.css';
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// $var: 100px; // The last declaration in a stylesheet
    /// ```
    "scss/dollar-variable-empty-line-after", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssDollarVariableEmptyLineAfter {
        always: bool,
        except: Vec<String>,
        ignore: Vec<String>,
        disable_fix: bool,
    }
}

impl CssRule for ScssDollarVariableEmptyLineAfter {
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
        let newline = super::common::newline(tree.source);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(prop) = tree.nodes[id].decl().map(|d| d.prop) else {
                continue;
            };
            if !prop.starts_with('$') {
                continue;
            }
            if tree.nodes[id].parent == Some(0) && tree.next_sibling(id).is_none() {
                continue;
            }
            let Some(parent_id) = tree.nodes[id].parent else {
                continue;
            };
            if self.ignore.iter().any(|v| v == "inside-single-line-block")
                && parent_id != 0
                && !tree.nodes[parent_id].text.contains('\n')
            {
                continue;
            }
            let except_last = self.except.iter().any(|v| v == "last-nested");
            let except_comment = self.except.iter().any(|v| v == "before-comment");
            let except_var = self.except.iter().any(|v| v == "before-dollar-variable");
            let ignore_comment = self.ignore.iter().any(|v| v == "before-comment");
            let expect = self.always;
            let next = tree.next_sibling(id);
            let report;
            if let Some(next_id) = next {
                let has_empty = has_empty_line(tree.nodes[next_id].before);
                let next_is_comment = tree.nodes[next_id].is_comment();
                let next_is_var = tree.nodes[next_id]
                    .decl()
                    .is_some_and(|d| d.prop.starts_with('$'));
                if next_is_comment {
                    if ignore_comment {
                        continue;
                    }
                    let return_skip = (expect && has_empty && !except_comment)
                        || (!expect && !has_empty && !except_comment)
                        || (expect && !has_empty && except_comment)
                        || (!expect && has_empty && except_comment);
                    report = !return_skip;
                } else if next_is_var {
                    let return_skip = (expect && has_empty && !except_var)
                        || (!expect && !has_empty && !except_var)
                        || (expect && !has_empty && except_var)
                        || (!expect && has_empty && except_var)
                        || (expect && has_empty && except_var);
                    report = !return_skip;
                } else {
                    report = expect != has_empty;
                }
            } else {
                let has_empty = has_empty_line(tree.nodes[parent_id].after);
                let return_skip = if except_last {
                    expect != has_empty
                } else {
                    expect == has_empty
                };
                report = !return_skip;
            }
            if !report {
                continue;
            }
            let fix = (!self.disable_fix)
                .then(|| build_fix(ctx, &tree, id, next, expect, except_last, newline));
            ctx.report_with_fix(
                Self::NAME,
                tree.nodes[id].range,
                if expect {
                    "Expected an empty line after $-variable"
                } else {
                    "Unexpected empty line after $-variable"
                },
                fix,
            );
        }
    }
}

fn build_fix(
    ctx: &LintContext<'_>,
    tree: &super::common::Tree<'_>,
    id: usize,
    next: Option<usize>,
    expect: bool,
    except_last: bool,
    newline: &str,
) -> Fix {
    let node = &tree.nodes[id];
    let mut edits = Vec::new();
    if let Some(next_id) = next {
        let next_node = &tree.nodes[next_id];
        let before = next_node.before;
        let has_empty = has_empty_line(before);
        let new_before = if expect && !has_empty {
            let mut value = add_empty_before(before, newline);
            if except_last && !before.contains(newline) {
                value = format!("{newline}{newline}");
            }
            value
        } else if (!expect && has_empty) || (expect && has_empty) {
            remove_empty_before(before, newline)
        } else if !expect && !has_empty {
            add_empty_before(before, newline)
        } else {
            before.to_string()
        };
        let changed = new_before != before;
        let _ = ctx;
        if changed {
            edits.push(Edit::new(
                oxc_css_parser::Span {
                    start: next_node.before_start,
                    end: next_node.start,
                },
                new_before,
            ));
        }
    } else {
        let parent = &tree.nodes[node.parent.unwrap_or(0)];
        let after = parent.after;
        let has_empty = has_empty_line(after);
        let new_after = if (expect != except_last) && !has_empty {
            add_empty_before(after, newline)
        } else if (expect == except_last) && has_empty {
            remove_empty_before(after, newline)
        } else {
            after.to_string()
        };
        if new_after != after {
            let start = parent.inner_end.saturating_sub(after.len() as u32);
            edits.push(Edit::new(
                oxc_css_parser::Span {
                    start,
                    end: parent.inner_end,
                },
                new_after,
            ));
        }
    }
    Fix {
        edits,
        kind: crate::diagnostic::FixKind::Safe,
        node: Some(node.range),
    }
}

crate::impl_rule_runner!(ScssDollarVariableEmptyLineAfter, run_once);
