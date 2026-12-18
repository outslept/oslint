//! Require or disallow an empty line before comments (`comment-empty-line-before`).
//!
//! # Checked Constructs
//!
//! 1. **Standalone block comments**: Checks `/* ... */` block comments that
//!    appear as statement-level siblings inside a stylesheet or block container.
//! 2. **Ignored comments**:
//!    - The very first node of the root stylesheet (`isFirstNodeOfRoot`).
//!    - Comments sharing a line with preceding or following code tokens
//!      (`isSharedLineComment`) or comments inside selector/value lists.
//!    - Non-standard single-line comments (`// ...`) in SCSS and Less
//!      (`isStandardSyntaxComment`).

use oxc_css_parser::{
    Span,
    ast::{SimpleBlock, Statement, Stylesheet},
    token::{Comment, CommentKind},
};
use serde_json::Value;

use crate::{
    context::LintContext,
    diagnostic::Fix,
    lint::semantic::{AstKind, AstNode},
    rules::{CssRule, custom_property_empty_line_before::EmptyLineMode},
    utils::{
        OptionMatcher, is_whitespace, options_matches, parse_option_matchers, secondary_has_flag,
    },
};

const NAME: &str = CommentEmptyLineBefore::NAME;

crate::define_oxstyle_rule! {
    /// Require or disallow an empty line before comments.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/comment-empty-line-before>
    ///
    /// ### What it does
    ///
    /// Enforces whether standalone block comments (`/* ... */`) must be
    /// preceded by an empty line (`"always"`) or must not be preceded by an
    /// empty line (`"never"`), with optional `except`, `ignore`, and
    /// `ignoreComments` filters.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, require an empty line before each
    /// comment for readability.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {}
    /// /* comment */
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {}
    ///
    /// /* comment */
    /// ```
    "comment-empty-line-before", style, fix = fix,
    short_description = "Require or disallow an empty line before comments.";
    #[derive(Debug, Clone)]
    pub struct CommentEmptyLineBefore {
        /// Primary mode (`"always"` or `"never"`).
        mode: EmptyLineMode,
        /// Whether `except: ["first-nested"]` is active.
        except_first_nested: bool,
        /// Whether `ignore: ["stylelint-commands"]` is active.
        ignore_commands: bool,
        /// Whether `ignore: ["after-comment"]` is active.
        ignore_after_comment: bool,
        /// Matchers configured via `ignoreComments`.
        ignore_comments: Vec<OptionMatcher>,
    }
}

impl CssRule for CommentEmptyLineBefore {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let mode = match primary?.as_str()? {
            "always" => EmptyLineMode::Always,
            "never" => EmptyLineMode::Never,
            _ => return None,
        };
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            mode,
            except_first_nested: secondary_has_flag(secondary, "except", "first-nested"),
            ignore_commands: secondary_has_flag(secondary, "ignore", "stylelint-commands"),
            ignore_after_comment: secondary_has_flag(secondary, "ignore", "after-comment"),
            ignore_comments: parse_option_matchers(secondary, "ignoreComments"),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::Stylesheet(ast) = node.kind() else {
            return;
        };
        walk_siblings(ast, ctx, |siblings, ctx| {
            let ChildKind::Comment(comment) = siblings.current().kind else {
                return;
            };
            let text = comment.content.trim();
            if comment.kind != CommentKind::Block
                || (self.ignore_commands && ctx.is_configuration_comment(text))
                || (self.ignore_after_comment && siblings.after_comment(ctx, false))
                || options_matches(&self.ignore_comments, text)
                || siblings.comment_shares_line(ctx, None)
            {
                return;
            }
            let expect_empty = self.mode == EmptyLineMode::Always
                && !(self.except_first_nested && siblings.first_nested(ctx));
            siblings.check_gap(ctx, NAME, "comment", comment.span, expect_empty);
        });
    }
}

crate::impl_rule_runner!(CommentEmptyLineBefore, run = [Stylesheet]);

/// Kind of statement-level child inside a container.
#[derive(Clone, Copy)]
pub(super) enum ChildKind<'a> {
    /// An AST statement node.
    Statement(&'a Statement<'a>),
    /// A comment token between statements.
    Comment(&'a Comment<'a>),
}

impl ChildKind<'_> {
    /// Returns `true` if this child is a comment.
    #[inline]
    #[must_use]
    pub(super) fn is_comment(self) -> bool {
        matches!(self, Self::Comment(_))
    }

    /// Returns `true` if this child is a rule statement.
    #[inline]
    #[must_use]
    pub(super) fn is_rule(self) -> bool {
        matches!(
            self,
            Self::Statement(
                Statement::QualifiedRule(_)
                    | Statement::KeyframeBlock(_)
                    | Statement::UnknownQualifiedRule(_)
                    | Statement::LessConditionalQualifiedRule(_)
                    | Statement::LessMixinDefinition(_)
            )
        )
    }
}

/// A statement or comment child paired with its effective span (including trailing `;`).
#[derive(Clone, Copy)]
pub(super) struct Child<'a> {
    pub kind: ChildKind<'a>,
    pub span: Span,
}

/// Cursor over sibling children in a stylesheet or block container.
#[derive(Clone, Copy)]
pub(super) struct Siblings<'a, 's> {
    children: &'s [Child<'a>],
    index: usize,
    pub parent: Option<(&'a Statement<'a>, Span)>,
    container_span: Span,
    opening_brace_end: Option<u32>,
    newline: &'static str,
}

impl<'a> Siblings<'a, '_> {
    /// Returns the current child at `self.index`.
    #[inline]
    #[must_use]
    pub(super) fn current(self) -> Child<'a> {
        self.children[self.index]
    }

    /// Returns the immediately preceding sibling child, if any.
    #[inline]
    #[must_use]
    pub(super) fn previous(self) -> Option<Child<'a>> {
        self.index.checked_sub(1).map(|i| self.children[i])
    }

    /// Returns the nearest preceding sibling that is not a comment sharing a neighbor's line.
    #[must_use]
    pub(super) fn previous_non_shared(self, ctx: &LintContext<'_>) -> Option<Child<'a>> {
        (0..self.index).rev().find_map(|i| {
            let candidate = self.children[i];
            (!candidate.kind.is_comment() || !self.comment_starts_on_neighbor_line(ctx, i))
                .then_some(candidate)
        })
    }

    /// Mirrors Stylelint's `isFirstNested(node)`.
    #[must_use]
    pub(super) fn first_nested(self, ctx: &LintContext<'_>) -> bool {
        self.parent.is_some()
            && self.previous().is_none_or(|prev| {
                self.opening_brace_end
                    .is_some_and(|start| same_line(ctx, start, prev.span.end))
                    && self.children[..self.index]
                        .iter()
                        .all(|child| child.kind.is_comment())
            })
    }

    /// Mirrors Stylelint's `isAfterComment(node)` and `isAfterSingleLineComment(node)`.
    #[must_use]
    pub(super) fn after_comment(self, ctx: &LintContext<'_>, single_line_only: bool) -> bool {
        self.index.checked_sub(1).is_some_and(|index| {
            let prev = Self { index, ..self };
            let child = prev.current();
            child.kind.is_comment()
                && (!single_line_only || same_line(ctx, child.span.start, child.span.end))
                && !prev.comment_shares_line(ctx, single_line_only.then_some(self.index))
        })
    }

    /// Returns `true` if the comment at `index` starts on the same line as an adjacent sibling.
    #[must_use]
    fn comment_starts_on_neighbor_line(self, ctx: &LintContext<'_>, index: usize) -> bool {
        let start = self.children[index].span.start;
        (index > 0 && same_line(ctx, self.children[index - 1].span.start, start))
            || self
                .children
                .get(index + 1)
                .is_some_and(|next| same_line(ctx, start, next.span.start))
    }

    /// Mirrors Stylelint's `isSharedLineComment(comment)`.
    #[must_use]
    fn comment_shares_line(self, ctx: &LintContext<'_>, ignored_next: Option<usize>) -> bool {
        let span = self.current().span;
        if self
            .previous_non_shared(ctx)
            .is_some_and(|prev| same_line(ctx, prev.span.end, span.start))
            || (self.index == 0
                && self
                    .opening_brace_end
                    .is_some_and(|start| same_line(ctx, start, span.start)))
        {
            return true;
        }
        (self.index + 1..self.children.len())
            .find(|&i| {
                !self.children[i].kind.is_comment() || !self.comment_starts_on_neighbor_line(ctx, i)
            })
            .is_some_and(|i| {
                Some(i) != ignored_next && same_line(ctx, span.end, self.children[i].span.start)
            })
    }

    /// Checks whether the whitespace gap before `span` matches `expect_empty` and reports with autofix.
    pub(super) fn check_gap(
        self,
        ctx: &mut LintContext<'_>,
        rule: &'static str,
        subject: &str,
        span: Span,
        expect_empty: bool,
    ) {
        let floor = self
            .previous()
            .map(|prev| prev.span.end)
            .or(self.opening_brace_end);
        let prefix = ctx.slice_range(floor.unwrap_or(0), span.start);
        let before = &prefix[prefix.trim_end_matches(is_whitespace).len()..];
        let has_empty = before.split_inclusive('\n').skip(1).any(|line| {
            line.strip_suffix('\n')
                .is_some_and(|line| line.trim_matches(['\r', '\t', ' ']).is_empty())
        });
        if expect_empty == has_empty {
            return;
        }
        let start = span.start as usize - before.len();
        let first_lf = before.find('\n');
        let first_break = first_lf.map(|lf| lf - usize::from(before[..lf].ends_with('\r')));
        let fix = if expect_empty {
            let at = start + first_break.unwrap_or(0);
            let text = self.newline.repeat(if first_lf.is_some() { 1 } else { 2 });
            Fix::single(byte_span(at, at), text)
        } else {
            let first_lf = first_lf.unwrap();
            let first_break = first_break.unwrap();
            let (offset, text) = if &before[first_break..=first_lf] == self.newline {
                (first_lf + 1, "")
            } else {
                (first_break, self.newline)
            };
            let end = start + before.rfind('\n').unwrap() + 1;
            Fix::single(byte_span(start + offset, end), text)
        }
        .with_node(self.container_span);
        let no = if expect_empty { "" } else { "no " };
        ctx.report_with_fix(
            rule,
            span,
            format!("Expected {no}empty line before {subject}"),
            fix,
        );
    }
}

/// Converts `usize` byte offsets into a [`Span`].
#[inline]
#[must_use]
fn byte_span(start: usize, end: usize) -> Span {
    Span {
        start: start as u32,
        end: end as u32,
    }
}

/// Returns `true` if there is no `\n` between `start` and `end`.
#[inline]
#[must_use]
fn same_line(ctx: &LintContext<'_>, start: u32, end: u32) -> bool {
    !ctx.slice_range(start, end).contains('\n')
}

/// Walks all statement and comment siblings across the stylesheet and nested blocks.
pub(super) fn walk_siblings<'a>(
    ast: &'a Stylesheet<'a>,
    ctx: &mut LintContext<'a>,
    mut visit: impl FnMut(Siblings<'a, '_>, &mut LintContext<'a>),
) {
    let newline = match ctx.source.find('\n') {
        Some(i) if ctx.source[..i].ends_with('\r') => "\r\n",
        _ => "\n",
    };
    walk_container(ast.statements, ast.span, None, ctx, newline, &mut visit);
}

/// Recursively walks a statement container and its interleaved comments.
fn walk_container<'a>(
    statements: &'a [Statement<'a>],
    span: Span,
    parent: Option<&'a Statement<'a>>,
    ctx: &mut LintContext<'a>,
    newline: &'static str,
    visit: &mut impl FnMut(Siblings<'a, '_>, &mut LintContext<'a>),
) {
    let braced = parent.is_some() && ctx.slice(span).starts_with('{');
    let body_start = span.start + u32::from(braced);
    let body_end = span.end - u32::from(braced && ctx.slice(span).ends_with('}'));
    let mut children = Vec::with_capacity(statements.len());
    let mut end = body_start;
    let push_comments = |start, end, children: &mut Vec<_>| {
        children.extend(
            ctx.comments_in_range(start, end)
                .iter()
                .map(|comment| Child {
                    kind: ChildKind::Comment(comment),
                    span: comment.span,
                }),
        );
    };
    for (i, statement) in statements.iter().enumerate() {
        let mut span = statement.span();
        push_comments(end, span.start, &mut children);
        let limit = statements
            .get(i + 1)
            .map_or(body_end, |next| next.span().start);
        span.end = statement_end(ctx, statement, span.end, limit);
        children.push(Child {
            kind: ChildKind::Statement(statement),
            span,
        });
        end = span.end;
    }
    push_comments(end, body_end, &mut children);
    for (index, child) in children.iter().enumerate() {
        if index > 0 || parent.is_some() {
            visit(
                Siblings {
                    children: &children,
                    index,
                    parent: parent.map(|parent| (parent, span)),
                    container_span: span,
                    opening_brace_end: braced.then_some(body_start),
                    newline,
                },
                ctx,
            );
        }
        if let ChildKind::Statement(statement) = child.kind {
            let mut visit_block = |block: &'a SimpleBlock<'a>| {
                walk_container(
                    block.statements,
                    block.span,
                    Some(statement),
                    ctx,
                    newline,
                    visit,
                );
            };
            match statement {
                Statement::QualifiedRule(node) => visit_block(&node.block),
                Statement::UnknownQualifiedRule(node) => visit_block(&node.block),
                Statement::KeyframeBlock(node) => visit_block(&node.block),
                Statement::LessConditionalQualifiedRule(node) => visit_block(&node.block),
                Statement::LessMixinDefinition(node) => visit_block(&node.block),
                Statement::AtRule(node) => node.block.iter().for_each(visit_block),
                Statement::UnknownSassAtRule(node) => node.block.iter().for_each(visit_block),
                Statement::SassIfAtRule(node) => {
                    visit_block(&node.if_clause.block);
                    for clause in node.else_if_clauses {
                        visit_block(&clause.block);
                    }
                    node.else_clause.iter().for_each(visit_block);
                }
                _ => {}
            }
        }
    }
}

/// Computes the end byte offset of `statement`, including its trailing `;` and any inline block
/// comments before `;`.
#[must_use]
fn statement_end(ctx: &LintContext<'_>, statement: &Statement<'_>, end: u32, limit: u32) -> u32 {
    let mut cursor = end;
    let accepts_comments_before_semicolon = matches!(
        statement,
        Statement::Declaration(_)
            | Statement::SassVariableDeclaration(_)
            | Statement::LessVariableDeclaration(_)
            | Statement::PostcssSimpleVarDeclaration(_)
    ) || matches!(statement, Statement::AtRule(at_rule) if at_rule.block.is_none());
    let mut comments = ctx.comments_in_range(end, limit).iter();
    loop {
        let gap = ctx.slice_range(cursor, limit);
        let rest = gap.trim_start_matches(is_whitespace);
        cursor += (gap.len() - rest.len()) as u32;
        if rest.starts_with(';') {
            return cursor + 1;
        }
        if !accepts_comments_before_semicolon {
            return end;
        }
        let Some(comment) = comments
            .next()
            .filter(|c| c.kind == CommentKind::Block && c.span.start == cursor)
        else {
            return end;
        };
        cursor = comment.span.end;
    }
}

#[cfg(test)]
mod tests {
    use super::NAME;
    use crate::tester::{FailCase, Tester, reject, reject_start};
    use serde_json::json;

    const EXPECTED: &str = "Expected empty line before comment";
    const REJECTED: &str = "Expected no empty line before comment";

    fn always_accept_base() -> Vec<&'static str> {
        vec![
            "/** comment */",
            "a { color: pink; /** comment */\ntop: 0; }",
            "a { /** shared-line comment */\n color: pink; }",
            "a,\n b { /** shared-line comment */\n color: pink; }",
            "a {} /** comment */",
            "a {}\n\n/** comment */",
            "a {}\r\n\r\n/** comment */",
            "a {}\n\r\n/** comment */",
            "a { color: pink;\n\n/** comment */\ntop: 0; }",
        ]
    }

    fn always_reject_base() -> Vec<FailCase<'static>> {
        vec![
            reject(
                "/** comment */\n/** comment */",
                "/** comment */\n\n/** comment */",
                EXPECTED,
                (2, 1, 2, 15),
            )
            .with_edit_info(0, (14, 15, "\n\n")),
            reject(
                "/** comment */\r\n/** comment */",
                "/** comment */\r\n\r\n/** comment */",
                EXPECTED,
                (2, 1, 2, 15),
            )
            .with_edit_info(0, (15, 16, "\n\r\n")),
            reject(
                "a { color: pink;\n/** comment */\ntop: 0; }",
                "a { color: pink;\n\n/** comment */\ntop: 0; }",
                EXPECTED,
                (2, 1, 2, 15),
            )
            .with_edit_info(0, (16, 17, "\n\n")),
            reject(
                "a { color: pink;\r\n/** comment */\r\ntop: 0; }",
                "a { color: pink;\r\n\r\n/** comment */\r\ntop: 0; }",
                EXPECTED,
                (2, 1, 2, 15),
            )
            .with_edit_info(0, (17, 18, "\n\r\n")),
        ]
    }

    #[test]
    fn always() {
        let mut pass = always_accept_base();
        pass.push("a {\n\n  /* comment */\n  color: pink;\n}");
        let mut fail = always_reject_base();
        fail.push(
            reject(
                "a {\n  /* comment */\n  color: pink;\n}",
                "a {\n\n  /* comment */\n  color: pink;\n}",
                EXPECTED,
                (2, 3, 2, 16),
            )
            .with_edit_info(0, (3, 4, "\n\n")),
        );
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn always_except_first_nested() {
        let mut pass = always_accept_base();
        pass.extend([
            "a {\n  /* comment */\n  color: pink;\n}",
            "a { /* shared-line comment */\n  /* comment */\n  color: pink;\n}",
        ]);
        let mut fail = always_reject_base();
        fail.extend([
            reject_start(
                "a {\n\n  /* comment */\n  color: pink;\n}",
                "a {\n  /* comment */\n  color: pink;\n}",
                REJECTED,
                (3, 3),
            )
            .with_edit_info(0, (4, 5, "")),
            reject_start(
                "a { /* shared-line comment */\n\n  /* comment */\n  color: pink;\n}",
                "a { /* shared-line comment */\n  /* comment */\n  color: pink;\n}",
                REJECTED,
                (3, 3),
            )
            .with_edit_info(0, (30, 31, "")),
        ]);
        Tester::new(
            NAME,
            json!(["always", { "except": ["first-nested"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn always_ignore_stylelint_commands() {
        let mut pass = always_accept_base();
        pass.push("a {\ncolor: pink;\n/* stylelint-disable something */\ntop: 0;\n}");
        let fail = always_reject_base();
        Tester::new(
            NAME,
            json!(["always", { "ignore": ["stylelint-commands"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn always_ignore_comments() {
        let mut pass = always_accept_base();
        pass.extend([
            "a {\ncolor: pink;\n/*ignore-at-start*/\ntop: 0;\n}",
            "a {\ncolor: pink;\n/*at-end-ignore*/\ntop: 0;\n}",
            "a {\ncolor: pink;\n/*string-ignored-comment*/\ntop: 0;\n}",
            "a {\ncolor: pink;\n/* ignore-at-start */\ntop: 0;\n}",
            "a {\ncolor: pink;\n/* at-end-ignore */\ntop: 0;\n}",
            "a {\ncolor: pink;\n/* string-ignored-comment */\ntop: 0;\n}",
        ]);
        let fail = always_reject_base();
        Tester::new(
            NAME,
            json!(["always", { "ignoreComments": ["/^ignore/", "/ignore$/", "string-ignored-comment"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn always_ignore_after_comment() {
        let pass = &[
            "/* a */\n/* b */\n/* c */\nbody {\n}",
            "a { color: pink;\n\n/** comment */\n/** comment */\ntop: 0; }",
        ];
        let fail = [reject(
            "a { color: pink;\n/** comment */\n/** comment */\ntop: 0; }",
            "a { color: pink;\n\n/** comment */\n/** comment */\ntop: 0; }",
            EXPECTED,
            (2, 1, 2, 15),
        )
        .with_edit_info(0, (16, 17, "\n\n"))];
        Tester::new(
            NAME,
            json!(["always", { "ignore": ["after-comment"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn never() {
        let pass = &[
            "\n\n/** comment */",
            "\r\n\r\n/** comment */",
            "a { color: pink; /** comment */\ntop: 0; }",
            "a {} /** comment */",
            "a { color: pink;\n/** comment */\n\ntop: 0; }",
            "a { color: pink;\r\n/** comment */\r\n\r\ntop: 0; }",
        ];
        let fail = [
            reject(
                "/** comment */\n\n/** comment */",
                "/** comment */\n/** comment */",
                REJECTED,
                (3, 1, 3, 15),
            )
            .with_edit_info(0, (15, 16, "")),
            reject(
                "a {}\n\n\n/** comment */",
                "a {}\n/** comment */",
                REJECTED,
                (4, 1, 4, 15),
            )
            .with_edit_info(0, (5, 7, "")),
            reject(
                "a {}\r\n\r\n\r\n/** comment */",
                "a {}\r\n/** comment */",
                REJECTED,
                (4, 1, 4, 15),
            )
            .with_edit_info(0, (6, 10, "")),
            reject(
                "a { color: pink;\n\n/** comment */\ntop: 0; }",
                "a { color: pink;\n/** comment */\ntop: 0; }",
                REJECTED,
                (3, 1, 3, 15),
            )
            .with_edit_info(0, (17, 18, "")),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn scss_always() {
        let pass = &[
            "a { color: pink;\n// comment\ntop: 0; }",
            "// first line\n// second line\na { color: pink; }",
        ];
        Tester::new(NAME, json!(["always"]), pass, [])
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn sugarss_never() {
        let pass = &["a\n  color: pink\n\n  // single-line comment\n  top: 0"];
        Tester::new(NAME, json!(["never"]), pass, [])
            .with_custom_syntax("sugarss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn less_always_and_never() {
        Tester::new(
            NAME,
            json!(["always"]),
            [
                "a { color: pink;\n// comment\ntop: 0; }",
                "// first line\n// second line\na { color: pink; }",
            ],
            [],
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();

        Tester::new(
            NAME,
            json!(["never"]),
            ["a { color: pink;\n\n// comment\ntop: 0; }"],
            [],
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn shared_line_and_whitespace_edge_cases() {
        Tester::new(
            NAME,
            json!(["always"]),
            ["a,\n/* selector */\nb { color:\n/* value */\n pink; }"],
            [reject(
                "a {}\n/* not a configuration comment */",
                "a {}\n\n/* not a configuration comment */",
                EXPECTED,
                (2, 1, 2, 34),
            )],
        )
        .with_fix(true)
        .test();

        Tester::new(
            NAME,
            json!(["always", { "ignore": ["after-comment"] }]),
            [],
            [reject_start(
                "a {} /* trailing */\n/* comment */\nb {}",
                "a {} /* trailing */\n\n/* comment */\nb {}",
                EXPECTED,
                (2, 1),
            )],
        )
        .with_fix(true)
        .test();

        Tester::new(
            NAME,
            json!(["never"]),
            [],
            [reject_start(
                "a {} \r\n\t\r\n\r\n  /** comment */",
                "a {} \r\n  /** comment */",
                REJECTED,
                (4, 3),
            )],
        )
        .with_fix(true)
        .test();
    }
}
