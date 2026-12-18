//! Controls whether `//` comments are inline (`scss/double-slash-comment-inline`).

use std::collections::HashSet;

use serde_json::Value;

use super::common::{NodeKind, tree};
use crate::{context::LintContext, rules::CssRule, utils::secondary_has_flag};

crate::define_oxstyle_rule! {
    /// Require or disallow inline `//` comments.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/double-slash-comment-inline/README.md>
    ///
    /// ### What it does
    ///
    /// Require or disallow `//`-comments to be inline comments. An inline comment in terms of
    /// this rule is a comment that is placed on the same line with any other code, either
    /// before or after it.
    ///
    /// ### Why is this bad?
    ///
    /// Giving `//` comments one placement convention keeps inline notes and block comments
    /// predictable.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// // comment
    /// a { width: 10px; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a { // comment
    ///   width: 10px;
    /// }
    /// ```
    "scss/double-slash-comment-inline", style;
    #[derive(Debug, Clone)]
    pub struct ScssDoubleSlashCommentInline {
        always: bool,
        ignore_stylelint_commands: bool,
    }
}

impl CssRule for ScssDoubleSlashCommentInline {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self {
            always,
            ignore_stylelint_commands: secondary_has_flag(
                secondary.and_then(Value::as_object),
                "ignore",
                "stylelint-commands",
            ),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        let mut seen = HashSet::new();
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let NodeKind::Comment { text, kind, .. } = tree.nodes[id].kind else {
                continue;
            };
            if kind != oxc_css_parser::token::CommentKind::Line {
                continue;
            }
            seen.insert(tree.nodes[id].start);
            self.check(source, tree.nodes[id].start, text.trim_start(), ctx);
        }
        if ctx.syntax != oxc_css_parser::Syntax::Css {
            for (id, _) in tree.nodes.iter().enumerate().skip(1) {
                let Some((_, selector_span)) = tree.nodes[id].rule_selector() else {
                    continue;
                };
                let start = selector_span.start as usize;
                let end = (selector_span.end as usize).min(source.len());
                let Some(selector) = source.get(start..end) else {
                    continue;
                };
                let bytes = selector.as_bytes();
                let mut i = 0usize;
                while i + 1 < bytes.len() {
                    if bytes[i] == b'/' && bytes[i + 1] == b'/' {
                        let absolute = start + i;
                        if !seen.contains(&(absolute as u32)) {
                            seen.insert(absolute as u32);
                            let line_end = source[absolute..]
                                .find('\n')
                                .map_or(source.len(), |rel| absolute + rel);
                            let text = source[absolute + 2..line_end].trim_start();
                            self.check(source, absolute as u32, text, ctx);
                        }
                        break;
                    }
                    i += 1;
                }
            }
        }
    }
}

impl ScssDoubleSlashCommentInline {
    fn check(&self, source: &str, start: u32, text: &str, ctx: &mut LintContext<'_>) {
        if self.ignore_stylelint_commands && text.starts_with("stylelint-") {
            return;
        }
        let start_usize = start as usize;
        let line_start = source[..start_usize].rfind('\n').map_or(0, |idx| idx + 1);
        let inline_after = !source[line_start..start_usize].trim().is_empty();
        let is_inline = inline_after;
        if is_inline == self.always {
            return;
        }
        let line_end = source[start_usize..]
            .find('\n')
            .map_or(source.len(), |rel| start_usize + rel);
        let message = if self.always {
            "Expected //-comment to be inline comment"
        } else {
            "Unexpected inline //-comment"
        };
        ctx.report(
            Self::NAME,
            oxc_css_parser::Span {
                start,
                end: line_end as u32,
            },
            message,
        );
    }
}

crate::impl_rule_runner!(ScssDoubleSlashCommentInline, run_once);
