//! Disallows redundant nested style rules (`block-no-redundant-nested-style-rules`).
//!
//! # Checked Constructs
//!
//! Style rules nested inside another block (a style rule, `@media`, `@scope`,
//! ...) are inspected:
//!
//! 1. **Sole `&` selector (`ruleNode.selector === '&'` in Stylelint)**:
//!    a nested style rule whose selector is only `&` (whitespace and comments
//!    before `{` are allowed, PostCSS keeps them in `raws.between`) is reported.
//!
//! 2. **Root-level rules (`isRoot(parent)` in Stylelint)**:
//!    a top-level `& {}` is not nested and is ignored.
//!
//! 3. **Compound, complex and interpolated selectors** such as `&:hover`,
//!    `&.foo`, `& .foo`, `& > .foo`, `&, .foo` or SCSS `#{$foo} &` are allowed.
//!
//! 4. **Custom property values**: in `--x: { & {} }` the braces belong to the
//!    declaration value (PostCSS), so nothing inside is a rule.
//!
//! The scan is a single pass over the source. Comment boundaries come from the
//! parser; strings and `#{...}` / `@{...}` interpolations are skipped.

use memchr::memchr;
use oxc_css_parser::Span;
use serde_json::Value;

use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{find_matching_brace_bounded, skip_string_bounded},
};

crate::define_oxstyle_rule! {
    /// Disallow redundant nested style rules.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/block-no-redundant-nested-style-rules>
    ///
    /// ### What it does
    ///
    /// Flags nested style rules whose selector is solely `&` inside another
    /// style rule or at-rule block (such as `@media` or `@scope`).
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. A `& {}` block is redundant, as its declarations
    /// [can sit directly](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Nesting/At-rules)
    /// in the parent rule or nested at-rule.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { & { color: red; } }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: red; }
    /// ```
    "block-no-redundant-nested-style-rules", suspicious, recommended = true,
    short_description = "Disallow redundant nested style rules.";
    #[derive(Debug, Clone, Copy)]
    pub struct BlockNoRedundantNestedStyleRules;
}

const REJECTED_MESSAGE: &str = "Redundant nested style rule";

impl CssRule for BlockNoRedundantNestedStyleRules {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        matches!(primary, Some(Value::Bool(true))).then_some(Self)
    }

    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        memchr(b'&', ctx.source.as_bytes()).is_some()
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        let Ok(len) = u32::try_from(source.len()) else {
            return;
        };
        let mut comments = Vec::new();
        for comment in ctx.comments_in_range(0, len) {
            comments.push((comment.span.start, comment.span.end));
        }
        for span in find_redundant_rules(source.as_bytes(), &comments) {
            ctx.report(Self::NAME, span, REJECTED_MESSAGE.to_string());
        }
    }
}

crate::impl_rule_runner!(BlockNoRedundantNestedStyleRules, run_once);

/// What an open `{` belongs to.
#[derive(Clone, Copy)]
enum Frame {
    /// An ordinary block.
    Block,
    /// A nested rule whose selector is only `&`; holds the offset of the `&`.
    Redundant(u32),
    /// The value of a custom property (`--x: { ... }`); nothing inside is a rule.
    Opaque,
}

/// Walks over the comment spans (sorted by start) while the scan moves forward.
struct CommentCursor<'c> {
    spans: &'c [(u32, u32)],
    next: usize,
}

impl CommentCursor<'_> {
    /// Returns where the comment ends if one starts exactly at `pos`.
    fn end_of_comment_at(&mut self, pos: usize) -> Option<usize> {
        while let Some(&(start, _)) = self.spans.get(self.next) {
            if (start as usize) < pos {
                self.next += 1;
            } else {
                break;
            }
        }
        let &(start, end) = self.spans.get(self.next)?;
        if start as usize == pos {
            self.next += 1;
            Some(end as usize)
        } else {
            None
        }
    }
}

#[inline]
fn offset(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX)
}

/// Returns the spans of all redundant nested `& {}` rules, sorted by start.
fn find_redundant_rules(bytes: &[u8], comments: &[(u32, u32)]) -> Vec<Span> {
    let len = bytes.len();
    let mut found = Vec::new();
    let mut stack: Vec<Frame> = Vec::new();
    let mut opaque_depth: u32 = 0;
    let mut cursor = CommentCursor {
        spans: comments,
        next: 0,
    };
    // Start of the statement being read and whether its only token so far is `&`.
    let mut statement_start: Option<usize> = None;
    let mut is_sole_ampersand = false;
    let mut paren_depth: u32 = 0;
    let mut i = 0;

    while i < len {
        if let Some(end) = cursor.end_of_comment_at(i) {
            i = end;
            continue;
        }
        let b = bytes[i];
        if b.is_ascii_whitespace() || b == 0x0B {
            i += 1;
            continue;
        }

        if paren_depth == 0 {
            match b {
                b';' => {
                    statement_start = None;
                    i += 1;
                    continue;
                }
                b'{' => {
                    let frame = match statement_start {
                        Some(start) if bytes[start..].starts_with(b"--") => {
                            opaque_depth += 1;
                            Frame::Opaque
                        }
                        Some(start)
                            if is_sole_ampersand && !stack.is_empty() && opaque_depth == 0 =>
                        {
                            Frame::Redundant(offset(start))
                        }
                        _ => Frame::Block,
                    };
                    stack.push(frame);
                    statement_start = None;
                    i += 1;
                    continue;
                }
                b'}' => {
                    match stack.pop() {
                        Some(Frame::Redundant(start)) => found.push(Span {
                            start,
                            end: offset(i + 1),
                        }),
                        Some(Frame::Opaque) => opaque_depth -= 1,
                        Some(Frame::Block) | None => {}
                    }
                    statement_start = None;
                    i += 1;
                    continue;
                }
                _ => {}
            }
        }

        // An ordinary token of the current statement.
        if statement_start.is_none() {
            statement_start = Some(i);
            is_sole_ampersand = b == b'&';
        } else {
            is_sole_ampersand = false;
        }
        match b {
            b'(' => {
                paren_depth += 1;
                i += 1;
            }
            b')' => {
                paren_depth = paren_depth.saturating_sub(1);
                i += 1;
            }
            b'"' | b'\'' => i = skip_string_bounded(bytes, i, len),
            b'#' | b'@' if bytes.get(i + 1) == Some(&b'{') => {
                i = find_matching_brace_bounded(bytes, i + 1, len).map_or(len, |close| close + 1);
            }
            _ => i += 1,
        }
    }

    // Frames close in reverse order; report in source order.
    found.sort_unstable_by_key(|span| span.start);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = BlockNoRedundantNestedStyleRules::NAME;

    #[test]
    fn stylelint_true() {
        let pass = vec![
            "",
            "a {}",
            "& {}",
            "a { &:hover {} }",
            "a { &.foo {} }",
            "a { &#foo {} }",
            "a { &[foo] {} }",
            "a { & .foo {} }",
            "a { & > .foo {} }",
            "a { &::before { content: \"\"; } }",
            "a & {}",
            "@media all { a {} }",
            "a { @media all { color: red; } }",
            "a { /* comment */ &.foo {} }",
            "a { & /* comment */ .foo {} }",
        ];
        let fail = vec![
            reject("a { & {} }", None, REJECTED_MESSAGE, (1, 5, 1, 9)),
            reject(
                "a { @media all { & {} } }",
                None,
                REJECTED_MESSAGE,
                (1, 18, 1, 22),
            ),
            reject(
                "@scope (a) { & {} }",
                None,
                REJECTED_MESSAGE,
                (1, 14, 1, 18),
            ),
            reject(
                "a { @media all {} & {} }",
                None,
                REJECTED_MESSAGE,
                (1, 19, 1, 23),
            ),
            reject_warnings(
                "a { & {} & {} }",
                None,
                vec![
                    (REJECTED_MESSAGE.to_string(), (1, 5, 1, 9)),
                    (REJECTED_MESSAGE.to_string(), (1, 10, 1, 14)),
                ],
            ),
            reject(
                "a { & /* foo */ {} }",
                None,
                REJECTED_MESSAGE,
                (1, 5, 1, 19),
            ),
            reject(
                "a { /* foo */ & {} }",
                None,
                REJECTED_MESSAGE,
                (1, 15, 1, 19),
            ),
        ];
        Tester::new(RULE_NAME, json!([true]), &pass, &fail).test();
    }

    #[test]
    fn a_rule_after_declarations_or_without_spaces_is_reported() {
        let fail = vec![
            reject(
                "a { color: red; & {} }",
                None,
                REJECTED_MESSAGE,
                (1, 17, 1, 21),
            ),
            reject("a { &{} }", None, REJECTED_MESSAGE, (1, 5, 1, 8)),
            reject("a { & /* c */ {} }", None, REJECTED_MESSAGE, (1, 5, 1, 17)),
        ];
        Tester::new(RULE_NAME, json!([true]), [], &fail).test();
    }

    #[test]
    fn a_rule_directly_inside_an_at_rule_is_reported() {
        let fail = vec![reject(
            "@media all { & {} }",
            None,
            REJECTED_MESSAGE,
            (1, 14, 1, 18),
        )];
        Tester::new(RULE_NAME, json!([true]), [], &fail).test();
    }

    #[test]
    fn braces_in_strings_and_comments_are_not_blocks() {
        let pass = vec!["a { content: \"& {\"; }", "a { /* & {} */ }"];
        let fail = vec![reject(
            "a { content: \"}\"; & {} }",
            None,
            REJECTED_MESSAGE,
            (1, 19, 1, 23),
        )];
        Tester::new(RULE_NAME, json!([true]), &pass, &fail).test();
    }

    #[test]
    fn nested_redundant_rules_are_reported_in_source_order() {
        let fail = vec![reject_warnings(
            "a { & { & {} } }",
            None,
            vec![
                (REJECTED_MESSAGE.to_string(), (1, 5, 1, 15)),
                (REJECTED_MESSAGE.to_string(), (1, 9, 1, 13)),
            ],
        )];
        Tester::new(RULE_NAME, json!([true]), [], &fail).test();
    }

    #[test]
    fn non_ascii_text_does_not_shift_the_columns() {
        let pass = vec!["/* Привет — мир */ a { content: \"Привет\"; &.foo {} }"];
        let fail = vec![reject(
            "/* Привет */ a { & { color: red; } }",
            None,
            REJECTED_MESSAGE,
            (1, 18, 1, 35),
        )];
        Tester::new(RULE_NAME, json!([true]), &pass, &fail).test();
    }

    #[test]
    fn selector_lists_with_an_ampersand_are_not_redundant() {
        let pass = vec!["a { &, .foo {} }", "a { .foo, & {} }"];
        Tester::new(RULE_NAME, json!([true]), &pass, &[]).test();
    }

    #[test]
    fn a_custom_property_value_is_not_a_block_of_rules() {
        let pass = vec!["a { --x: { & {} } }"];
        Tester::new(RULE_NAME, json!([true]), &pass, &[]).test();
    }

    #[test]
    fn scss_interpolation_and_line_comments() {
        let pass = vec![
            "a { #{$foo} & {} }",
            "a { & #{$foo} {} }",
            "a { &-#{$foo} {} }",
        ];
        let fail = vec![
            reject(
                "a {\n  & // line comment\n  {\n    color: red;\n  }\n}",
                None,
                REJECTED_MESSAGE,
                (2, 3, 5, 4),
            ),
            reject(
                "#{$selector} { & {} }",
                None,
                REJECTED_MESSAGE,
                (1, 16, 1, 20),
            ),
        ];
        Tester::new(RULE_NAME, json!([true]), &pass, &fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less_nested_ampersand_is_reported() {
        let pass = vec![".a { &:hover {} }", ".a-@{b} { &.c {} }"];
        let fail = vec![reject(".a { & {} }", None, REJECTED_MESSAGE, (1, 6, 1, 10))];
        Tester::new(RULE_NAME, json!([true]), &pass, &fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn only_true_enables_the_rule() {
        let build = |primary: Value| {
            BlockNoRedundantNestedStyleRules::from_configuration(Some(&primary), None)
        };
        assert!(build(json!(true)).is_some());
        assert!(build(json!(false)).is_none());
        assert!(build(json!("on")).is_none());
        assert!(build(json!(1)).is_none());
        assert!(BlockNoRedundantNestedStyleRules::from_configuration(None, None).is_none());
    }
}
