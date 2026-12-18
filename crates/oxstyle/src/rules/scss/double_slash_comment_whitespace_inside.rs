//! Controls whitespace inside `//` comments (`scss/double-slash-comment-whitespace-inside`).

use serde_json::Value;

use super::common::{NodeKind, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require or disallow a space after the double slash in `//` comments.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/double-slash-comment-whitespace-inside/README.md>
    ///
    /// ### What it does
    ///
    /// Require or disallow whitespace after the `//` in `//`-comments. This rule only works
    /// with SCSS-like
    /// [single-line comments](https://sass-lang.com/documentation/syntax/comments) and ignores
    /// CSS comments (`/* */`).
    ///
    /// ### Why is this bad?
    ///
    /// A consistent space after `//` keeps comments readable.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// //comment
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// // comment
    /// ```
    "scss/double-slash-comment-whitespace-inside", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssDoubleSlashCommentWhitespaceInside {
        always: bool,
    }
}

impl CssRule for ScssDoubleSlashCommentWhitespaceInside {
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
            let NodeKind::Comment { text, kind, .. } = tree.nodes[id].kind else {
                continue;
            };
            if kind != oxc_css_parser::token::CommentKind::Line || text.trim().is_empty() {
                continue;
            }
            let raw = tree.nodes[id].text;
            let after2 = raw.strip_prefix("//").unwrap_or("");
            let slash_count = after2.bytes().take_while(|&b| b == b'/').count();
            let rest = &after2[slash_count..];
            if rest.trim().is_empty() {
                continue;
            }
            let has_space = rest
                .as_bytes()
                .first()
                .is_none_or(|b| b.is_ascii_whitespace());
            if has_space == self.always {
                continue;
            }
            let message = if self.always {
                "Expected a space after //"
            } else {
                "Unexpected space after //"
            };
            let fixed = if self.always {
                format!("//{} {}", &after2[..slash_count], rest)
            } else {
                format!("//{}{}", &after2[..slash_count], rest.trim_start())
            };
            let span = oxc_css_parser::Span {
                start: tree.nodes[id].start,
                end: tree.nodes[id].end,
            };
            let fix = Fix::single(span, fixed).with_node(tree.nodes[id].range);
            let pos = tree.nodes[id].start + 2 + slash_count as u32;
            ctx.report_with_fix(
                Self::NAME,
                oxc_css_parser::Span {
                    start: pos,
                    end: pos,
                },
                message,
                fix,
            );
        }
    }
}

crate::impl_rule_runner!(ScssDoubleSlashCommentWhitespaceInside, run_once);
