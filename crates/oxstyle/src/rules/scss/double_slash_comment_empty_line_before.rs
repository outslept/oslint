//! Requires or disallows empty lines before `//` comments (`scss/double-slash-comment-empty-line-before`).

use serde_json::Value;

use super::common::{NodeKind, tree};
use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::CssRule,
    utils::{has_empty_line, secondary_has_flag},
};

crate::define_oxstyle_rule! {
    /// Require or disallow an empty line before `//` comments.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/double-slash-comment-empty-line-before/README.md>
    ///
    /// ### What it does
    ///
    /// Require or disallow an empty line before `//` comments.
    ///
    /// ### Why is this bad?
    ///
    /// A blank line before a `//` comment separates it from the previous statement and makes
    /// the comment easier to notice.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a {}
    /// // comment
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a {}
    ///
    /// // comment
    /// ```
    "scss/double-slash-comment-empty-line-before", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssDoubleSlashCommentEmptyLineBefore {
        always: bool,
        except_first_nested: bool,
        except_inside_block: bool,
        ignore_stylelint_commands: bool,
        ignore_between_comments: bool,
        ignore_inside_block: bool,
    }
}

impl CssRule for ScssDoubleSlashCommentEmptyLineBefore {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            always,
            except_first_nested: secondary_has_flag(secondary, "except", "first-nested"),
            except_inside_block: secondary_has_flag(secondary, "except", "inside-block"),
            ignore_stylelint_commands: secondary_has_flag(
                secondary,
                "ignore",
                "stylelint-commands",
            ),
            ignore_between_comments: secondary_has_flag(secondary, "ignore", "between-comments"),
            ignore_inside_block: secondary_has_flag(secondary, "ignore", "inside-block"),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let newline = if tree.source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let NodeKind::Comment { text, kind, .. } = tree.nodes[id].kind else {
                continue;
            };
            if kind != oxc_css_parser::token::CommentKind::Line {
                continue;
            }
            let node = &tree.nodes[id];
            let inline = !node.before.contains('\n');
            if inline {
                continue;
            }
            let parent = node.parent.unwrap_or(0);
            if parent == 0 && tree.prev_sibling(id).is_none() {
                continue;
            }
            if self.ignore_stylelint_commands && text.trim_start().starts_with("stylelint-") {
                continue;
            }
            if parent != 0 && self.ignore_inside_block {
                continue;
            }
            let prev = tree.prev_sibling(id);
            if prev.is_some_and(|p| tree.nodes[p].is_comment()) && self.ignore_between_comments {
                continue;
            }
            let expect = if self.except_first_nested && parent != 0 && prev.is_none() {
                false
            } else if parent != 0 && self.except_inside_block {
                !self.always
            } else {
                self.always
            };
            let before = node.before;
            let has_empty = has_empty_line(before);
            if expect == has_empty {
                continue;
            }
            let new_before = if expect {
                super::dollar_variable_empty_line_before::add_empty_before(before, newline)
            } else {
                super::dollar_variable_empty_line_before::remove_empty_before(before, newline)
            };
            let fix = Fix::single(
                oxc_css_parser::Span {
                    start: node.before_start,
                    end: node.start,
                },
                new_before,
            )
            .with_node(node.range);
            ctx.report_with_fix(
                Self::NAME,
                node.range,
                if expect {
                    "Expected empty line before comment"
                } else {
                    "Unexpected empty line before comment"
                },
                fix,
            );
        }
    }
}

crate::impl_rule_runner!(ScssDoubleSlashCommentEmptyLineBefore, run_once);
