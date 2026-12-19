//! Disallows empty blocks (`block-no-empty`).
//!
//! # Checked Constructs
//!
//! All `{ ... }` blocks of style rules, at-rules (`@media`, `@supports`,
//! `@keyframes`, etc.) and nested rules are inspected. A block is empty when:
//!
//! 1. **It has no parsed children** (declarations, rules, at-rules).
//!
//! 2. **Its comments do not count as content.**
//!    - Linter configuration comments (e.g. `/* oxstyle-disable */` or `/* stylelint-disable */`) never
//!      count (`isConfigurationComment`).
//!    - Other comments (`/* ... */`, and `// ...` in SCSS/Less) count as
//!      content, unless `{ "ignore": ["comments"] }` is set.
//!
//! 3. **Nothing but whitespace follows the last comment** (`hasNonWhitespace`
//!    on `raws.after` in Stylelint). In PostCSS a stray `;` is attached to the
//!    node that follows it, so `a { ; }` is not empty, while the `;` in
//!    `a { ; /* c */ }` does not count when comments are ignored.
//!
//! # Options
//!
//! The primary option is `true`. The only secondary option is
//! `ignore: ["comments"]`.

use oxc_css_parser::{Span, Syntax};
use serde_json::Value;

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::secondary_has_flag,
};

crate::define_oxstyle_rule! {
    /// Disallow empty blocks.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/block-no-empty>
    ///
    /// ### What it does
    ///
    /// Flags empty `{ ... }` blocks in style rules, at-rules, and keyframes.
    /// Linter configuration comments never count as block content, and ordinary
    /// comments can also be ignored with `{ "ignore": ["comments"] }`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid leftovers from edits, such as empty style rules.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    ///   /* foo */
    /// }
    /// ```
    "block-no-empty", suspicious, recommended = true,
    short_description = "Disallow empty blocks.";
    #[derive(Debug, Clone, Copy)]
    pub struct BlockNoEmpty {
        /// When `true`, blocks containing only non-configuration comments are also
        /// reported as empty (`"ignore": ["comments"]`).
        ignore_comments: bool,
    }
}

const REJECTED_MESSAGE: &str = "Empty block";

impl CssRule for BlockNoEmpty {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if !matches!(primary, Some(Value::Bool(true))) {
            return None;
        }
        Some(Self {
            ignore_comments: secondary_has_flag(
                secondary.and_then(Value::as_object),
                "ignore",
                "comments",
            ),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::SimpleBlock(block) = node.kind() else {
            return;
        };
        // Fast path: a block with parsed children is never empty.
        if !block.statements.is_empty() {
            return;
        }

        if ctx.syntax == Syntax::Sass {
            self.check_sass_empty_block(node, ctx);
            return;
        }

        let bytes = ctx.source.as_bytes();
        let start = block.span.start;
        if bytes.get(start as usize) != Some(&b'{') {
            return;
        }
        // The inside of the block: between `{` and `}`; an unclosed block at EOF has no `}`.
        let inner_start = start + 1;
        let end = block.span.end;
        let is_closed = end > inner_start && bytes.get((end - 1) as usize) == Some(&b'}');
        let inner_end = if is_closed { end - 1 } else { end };

        let mut last_comment_end = inner_start;
        for comment in ctx.comments_in_range(inner_start, inner_end) {
            // Regular comments are content unless `ignore: ["comments"]` is set;
            // configuration comments never are.
            if !self.ignore_comments && !ctx.is_configuration_comment(comment.content) {
                return;
            }
            last_comment_end = comment.span.end;
        }

        // Only text after the last comment can make the block non-empty (e.g. `{ ; }`).
        let trailing = &bytes[last_comment_end as usize..inner_end as usize];
        if trailing
            .iter()
            .any(|&b| !(b.is_ascii_whitespace() || b == 0x0B))
        {
            return;
        }

        ctx.report(Self::NAME, block.span, REJECTED_MESSAGE.to_string());
    }
}

impl BlockNoEmpty {
    /// Reports an empty indented-Sass style rule the way Stylelint does.
    ///
    /// SugarSS has no `{ ... }` block, so an empty rule is a zero-width
    /// `SimpleBlock` after the selector. Stylelint reports the selector's last
    /// character as the start and the node's inclusive `source.end` plus one as
    /// the end, which can point one column past a line ending.
    fn check_sass_empty_block<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::SimpleBlock(block) = node.kind() else {
            return;
        };
        if block.span.start != block.span.end {
            return;
        }
        let Some(parent) = ctx.nodes().parent_node(node.id()) else {
            return;
        };
        let AstKind::QualifiedRule(rule) = parent.kind() else {
            return;
        };
        let source = ctx.source;
        let selector = ctx.slice(rule.selector.span);
        let selector_len = selector.chars().count();
        if selector_len == 0 {
            return;
        }
        let start_offset = offset_after_chars(
            source,
            rule.selector.span.start,
            selector_len.saturating_sub(1),
        );
        let (line, column) = ctx.line_index.line_col(source, start_offset);
        let (end_line, end_column) = ctx.line_index.line_col(source, rule.selector.span.end);
        // Stylelint's `rangeBy({}).end` adds one to the inclusive end column.
        let position = (line, column, end_line, end_column + 1);
        ctx.report_with_positions(
            Self::NAME,
            Span {
                start: start_offset,
                end: rule.selector.span.end,
            },
            position,
            REJECTED_MESSAGE.to_string(),
        );
    }
}

/// Byte offset `count` characters after `start` in `source`.
fn offset_after_chars(source: &str, start: u32, count: usize) -> u32 {
    let start = start as usize;
    let Some(rest) = source.get(start..) else {
        return start as u32;
    };
    let offset = rest
        .char_indices()
        .nth(count)
        .map_or(start + rest.len(), |(index, _)| start + index);
    u32::try_from(offset).unwrap_or(u32::MAX)
}

crate::impl_rule_runner!(BlockNoEmpty, run = [SimpleBlock]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    fn ignoring_comments() -> Value {
        json!([true, { "ignore": ["comments"] }])
    }

    #[test]
    fn stylelint_true() {
        let pass = vec![
            "",
            "@import \"foo.css\";",
            "a { color: pink; }",
            "a { /* foo */ }",
            "a {\n/* foo */\n}",
            "a {\n/* foo */\n/* bar */\n}",
            "a {\n/*\nfoo\nbar\n*/\n}",
            "a { ; }",
            "@media print { a { color: pink; } }",
            "@media print { a { /* foo */ } }",
            "@media print { a { ; } }",
            "@media print { ; }",
            "@import url(x.css)",
            "a { /* stylelint-disable */ }",
            "a { /* stylelint-disable block-no-empty */ }",
            "a { /* stylelint-disable-line block-no-empty */ }",
        ];
        let fail = vec![
            reject("a {}", None, REJECTED_MESSAGE, (1, 3, 1, 5)),
            reject("a { }", None, REJECTED_MESSAGE, (1, 3, 1, 6)),
            reject("a {\n}", None, REJECTED_MESSAGE, (1, 3, 2, 2)),
            reject("a {\r\n}", None, REJECTED_MESSAGE, (1, 3, 2, 2)),
            reject("a {\n\n}", None, REJECTED_MESSAGE, (1, 3, 3, 2)),
            reject("a {\t}", None, REJECTED_MESSAGE, (1, 3, 1, 6)),
            reject("a {\t\t}", None, REJECTED_MESSAGE, (1, 3, 1, 7)),
            reject("@media print {}", None, REJECTED_MESSAGE, (1, 14, 1, 16)),
            reject("@media print {\n}", None, REJECTED_MESSAGE, (1, 14, 2, 2)),
            reject("@media print {\r\n}", None, REJECTED_MESSAGE, (1, 14, 2, 2)),
            reject("@media print {\t}", None, REJECTED_MESSAGE, (1, 14, 1, 17)),
            reject(
                "@media print { a {} }",
                None,
                REJECTED_MESSAGE,
                (1, 18, 1, 20),
            ),
            reject(
                "@media print /*comment*/, screen {}",
                None,
                REJECTED_MESSAGE,
                (1, 34, 1, 36),
            ),
            reject(
                "a { /* stylelint-disable foo */ }",
                None,
                REJECTED_MESSAGE,
                (1, 3, 1, 34),
            ),
        ];
        Tester::new(BlockNoEmpty::NAME, json!([true]), &pass, &fail).test();
    }

    #[test]
    fn stylelint_ignore_comments() {
        let pass = vec![
            "a { /* foo */ color: pink; }",
            "a {\n/* foo */\ncolor: pink;\n}",
            "@import \"foo.css\";",
            "a { /* stylelint-disable */ }",
        ];
        let fail = vec![
            reject("a { /* foo */ }", None, REJECTED_MESSAGE, (1, 3, 1, 16)),
            reject("a {\n/* foo */\n}", None, REJECTED_MESSAGE, (1, 3, 3, 2)),
            reject(
                "a {\n/* foo */\n/* bar */\n}",
                None,
                REJECTED_MESSAGE,
                (1, 3, 4, 2),
            ),
            reject(
                "a {\n/*\nfoo\nbar\n*/\n}",
                None,
                REJECTED_MESSAGE,
                (1, 3, 6, 2),
            ),
            reject(
                "@media print { a { /* foo */ } }",
                None,
                REJECTED_MESSAGE,
                (1, 18, 1, 31),
            ),
            reject(
                "a { /* stylelint-disable foo */ }",
                None,
                REJECTED_MESSAGE,
                (1, 3, 1, 34),
            ),
        ];
        Tester::new(BlockNoEmpty::NAME, ignoring_comments(), &pass, &fail).test();
    }

    #[test]
    fn stylelint_scss() {
        let pass = vec![
            "a {\n// foo\n}",
            "a {\n// foo\n// bar\n}",
            "@media print { a {\n// foo\n} }",
        ];
        Tester::new(BlockNoEmpty::NAME, json!([true]), &pass, &[])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_scss_ignore_comments() {
        let pass = vec!["a {\n// foo\ncolor: pink;\n}"];
        let fail = vec![
            reject("a {\n// foo\n}", None, REJECTED_MESSAGE, (1, 3, 3, 2)),
            reject(
                "a {\n// foo\n// bar\n}",
                None,
                REJECTED_MESSAGE,
                (1, 3, 4, 2),
            ),
            reject(
                "@media print { a {\n// foo\n} }",
                None,
                REJECTED_MESSAGE,
                (1, 18, 3, 2),
            ),
        ];
        Tester::new(BlockNoEmpty::NAME, ignoring_comments(), &pass, &fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn nested_and_at_rule_blocks_are_checked_independently() {
        let pass = vec![
            "@keyframes fade { from { opacity: 0; } to { opacity: 1; } }",
            "a { b { c { color: red; } } }",
            "/* stylelint-disable-next-line block-no-empty */\na {}",
        ];
        let fail = vec![
            reject("@keyframes fade {}", None, REJECTED_MESSAGE, (1, 17, 1, 19)),
            reject(
                "@keyframes fade { from {} }",
                None,
                REJECTED_MESSAGE,
                (1, 24, 1, 26),
            ),
            reject("a { b { c {} } }", None, REJECTED_MESSAGE, (1, 11, 1, 13)),
            reject_warnings(
                "a {} b {}",
                None,
                vec![
                    (REJECTED_MESSAGE.to_string(), (1, 3, 1, 5)),
                    (REJECTED_MESSAGE.to_string(), (1, 8, 1, 10)),
                ],
            ),
        ];
        Tester::new(BlockNoEmpty::NAME, json!([true]), &pass, &fail).test();
    }

    #[test]
    fn a_semicolon_counts_only_when_it_follows_the_last_comment() {
        // PostCSS attaches a stray `;` to the node after it, so it only
        // counts as content when it comes after the last comment.
        let pass = vec!["a { /* stylelint-disable foo */ ; }"];
        let fail = vec![reject(
            "a { ; /* stylelint-disable foo */ }",
            None,
            REJECTED_MESSAGE,
            (1, 3, 1, 36),
        )];
        Tester::new(BlockNoEmpty::NAME, json!([true]), &pass, &fail).test();

        let pass = vec!["a { /* c */ ; }"];
        let fail = vec![reject(
            "a { ; /* c */ }",
            None,
            REJECTED_MESSAGE,
            (1, 3, 1, 16),
        )];
        Tester::new(BlockNoEmpty::NAME, ignoring_comments(), &pass, &fail).test();
    }

    #[test]
    fn stylelint_sugarss_empty_rules() {
        let pass = vec!["a\n  color: pink", "a\n  /* comment */"];
        let fail = vec![
            reject(".a", None, REJECTED_MESSAGE, (1, 2, 1, 4)),
            reject(
                ".a\n  padding: 25px\n  .a\n",
                None,
                REJECTED_MESSAGE,
                (3, 4, 3, 6),
            ),
        ];
        Tester::new(BlockNoEmpty::NAME, json!([true]), &pass, &fail)
            .with_custom_syntax("sugarss")
            .test();
    }

    #[test]
    fn less_line_comments_follow_the_ignore_option() {
        let pass = vec!["a {\n// less comment\n}"];
        Tester::new(BlockNoEmpty::NAME, json!([true]), &pass, &[])
            .with_custom_syntax("postcss-less")
            .test();

        let fail = vec![reject(
            "a {\n// less comment\n}",
            None,
            REJECTED_MESSAGE,
            (1, 3, 3, 2),
        )];
        Tester::new(BlockNoEmpty::NAME, ignoring_comments(), [], &fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn only_true_enables_the_rule_and_ignore_comments_is_read() {
        let build = |primary: Value, secondary: Option<Value>| {
            BlockNoEmpty::from_configuration(Some(&primary), secondary.as_ref())
        };
        assert!(build(json!(true), None).is_some_and(|rule| !rule.ignore_comments));
        assert!(
            build(json!(true), Some(json!({ "ignore": ["comments"] })))
                .is_some_and(|rule| rule.ignore_comments)
        );
        assert!(build(json!(false), None).is_none());
        assert!(build(json!("on"), None).is_none());
        assert!(build(json!(1), None).is_none());
        assert!(BlockNoEmpty::from_configuration(None, None).is_none());
    }
}
