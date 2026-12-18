//! Shared container/child model and sorting helpers for the `stylelint-order` rules.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

use oxc_css_parser::{
    Span,
    ast::{AtRule, SassIfAtRule, Statement},
};
use regex::Regex;
use serde_json::Value;

use super::shorthand_data::SHORTHAND_DATA;
use crate::{
    context::LintContext,
    diagnostic::Fix,
    utils::{at_rule_prelude_span, ident_span},
};

/// Kind of a PostCSS-compatible child node as seen by stylelint-order.
#[derive(Clone, Copy)]
pub enum ChildKind<'a> {
    Comment,
    Declaration {
        prop: &'a str,
        is_custom: bool,
        is_dollar: bool,
        is_standard: bool,
    },
    AtVariable,
    LessMixin,
    Rule {
        selector: &'a str,
    },
    AtRule {
        name: &'a str,
        params: &'a str,
        has_block: bool,
    },
    Other,
}

impl ChildKind<'_> {
    #[inline]
    #[must_use]
    pub fn is_comment(self) -> bool {
        matches!(self, Self::Comment)
    }

    #[inline]
    #[must_use]
    pub fn is_property(self) -> bool {
        matches!(
            self,
            Self::Declaration {
                is_custom: false,
                is_standard: true,
                ..
            }
        )
    }
}

/// One direct child of a container, with the whitespace that precedes it.
pub struct Child<'a> {
    pub kind: ChildKind<'a>,
    /// PostCSS-like warning range of the node (includes the trailing semicolon).
    pub report_span: Span,
    /// Start of the leading whitespace.
    pub leading_start: u32,
    /// Whitespace before the node (`raws.before`).
    pub leading: &'a str,
    /// The node text, without the trailing semicolon.
    pub core: &'a str,
    /// Whether the source had a semicolon after this node.
    pub has_semicolon: bool,
    /// Whether PostCSS stringifies a trailing semicolon after this node kind.
    pub semicolon_node: bool,
}

/// A rule or at-rule block whose direct children stylelint-order inspects.
pub struct Container<'a> {
    pub at_rule_name: Option<&'a str>,
    pub inner_start: u32,
    pub inner_end: u32,
    pub inner: &'a str,
    pub children: Vec<Child<'a>>,
    pub after: &'a str,
    pub newline: &'static str,
    /// PostCSS `container.raws.semicolon`.
    pub original_semicolon: bool,
}

impl Container<'_> {
    /// Rebuilds the inner block text for the given child order, or `None` if unchanged.
    #[must_use]
    pub fn reordered_inner(
        &self,
        order: &[usize],
        force_trailing_semicolon: bool,
    ) -> Option<String> {
        let trailing_semicolon = force_trailing_semicolon || self.original_semicolon;
        let mut out = String::with_capacity(self.inner.len());
        let last_position = order.len().saturating_sub(1);
        for (position, &index) in order.iter().enumerate() {
            let Some(child) = self.children.get(index) else {
                continue;
            };
            out.push_str(child.leading);
            out.push_str(child.core);
            if child.semicolon_node && (position != last_position || trailing_semicolon) {
                out.push(';');
            }
        }
        out.push_str(self.after);
        if out == self.inner {
            return None;
        }
        Some(out)
    }

    #[must_use]
    pub fn fix_inner(&self, inner: String) -> Fix {
        Fix::single(
            Span {
                start: self.inner_start,
                end: self.inner_end,
            },
            inner,
        )
    }

    /// Returns the index of the child before `index`, skipping shared-line comments as
    /// stylelint-order's `checkNodeForEmptyLines` does.
    #[must_use]
    pub fn previous_non_shared_comment(&self, index: usize) -> Option<usize> {
        let previous = index.checked_sub(1)?;
        if matches!(self.children[previous].kind, ChildKind::Comment)
            && !self.children[previous].leading.contains('\n')
        {
            return index.checked_sub(2);
        }
        Some(previous)
    }
}

/// Detects the newline sequence from the first line break of `source`.
#[must_use]
pub fn detect_newline(source: &str) -> &'static str {
    match source.find('\n') {
        Some(index) if source[..index].ends_with('\r') => "\r\n",
        _ => "\n",
    }
}

/// Collects every rule and at-rule block in document order.
#[must_use]
pub fn collect_containers<'a>(ctx: &LintContext<'a>) -> Vec<Container<'a>> {
    let source = ctx.source;
    let comments = ctx.comments;
    let newline = detect_newline(source);
    let mut out = Vec::new();
    walk_statements(
        source,
        comments,
        newline,
        ctx.stylesheet.statements,
        &mut out,
    );
    out
}

fn walk_statements<'a>(
    source: &'a str,
    comments: &'a [oxc_css_parser::token::Comment<'a>],
    newline: &'static str,
    statements: &'a [Statement<'a>],
    out: &mut Vec<Container<'a>>,
) {
    for statement in statements {
        match statement {
            Statement::QualifiedRule(rule) => {
                push_container(source, comments, newline, None, rule.span, &rule.block, out);
                walk_statements(source, comments, newline, rule.block.statements, out);
            }
            Statement::UnknownQualifiedRule(rule) => {
                push_container(source, comments, newline, None, rule.span, &rule.block, out);
                walk_statements(source, comments, newline, rule.block.statements, out);
            }
            Statement::KeyframeBlock(block) => {
                push_container(
                    source,
                    comments,
                    newline,
                    None,
                    block.span,
                    &block.block,
                    out,
                );
                walk_statements(source, comments, newline, block.block.statements, out);
            }
            Statement::AtRule(at_rule) => {
                if let Some(block) = &at_rule.block {
                    push_container(
                        source,
                        comments,
                        newline,
                        Some(at_rule.name.name),
                        at_rule.span,
                        block,
                        out,
                    );
                    walk_statements(source, comments, newline, block.statements, out);
                }
            }
            Statement::LessConditionalQualifiedRule(rule) => {
                push_container(source, comments, newline, None, rule.span, &rule.block, out);
                walk_statements(source, comments, newline, rule.block.statements, out);
            }
            Statement::LessMixinDefinition(mixin) => {
                push_container(
                    source,
                    comments,
                    newline,
                    None,
                    mixin.span,
                    &mixin.block,
                    out,
                );
                walk_statements(source, comments, newline, mixin.block.statements, out);
            }
            Statement::UnknownSassAtRule(rule) => {
                if let Some(block) = &rule.block {
                    let name = source
                        .get(rule.name.span().start as usize..rule.name.span().end as usize)
                        .unwrap_or("");
                    push_container(source, comments, newline, Some(name), rule.span, block, out);
                    walk_statements(source, comments, newline, block.statements, out);
                }
            }
            Statement::SassIfAtRule(sass_if) => {
                let mut visit_block =
                    |name: &'a str, block: &'a oxc_css_parser::ast::SimpleBlock<'a>| {
                        push_container(
                            source,
                            comments,
                            newline,
                            Some(name),
                            block.span,
                            block,
                            out,
                        );
                        walk_statements(source, comments, newline, block.statements, out);
                    };
                visit_block("if", &sass_if.if_clause.block);
                for clause in sass_if.else_if_clauses {
                    visit_block("if", &clause.block);
                }
                if let Some(block) = &sass_if.else_clause {
                    visit_block("else", block);
                }
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn push_container<'a>(
    source: &'a str,
    comments: &'a [oxc_css_parser::token::Comment<'a>],
    newline: &'static str,
    at_rule_name: Option<&'a str>,
    _full_span: Span,
    block: &'a oxc_css_parser::ast::SimpleBlock<'a>,
    out: &mut Vec<Container<'a>>,
) {
    let block_slice = source
        .get(block.span.start as usize..block.span.end as usize)
        .unwrap_or("");
    if !block_slice.starts_with('{') || !block_slice.ends_with('}') {
        return;
    }
    let inner_start = block.span.start + 1;
    let inner_end = block.span.end - 1;
    let inner = source
        .get(inner_start as usize..inner_end as usize)
        .unwrap_or("");
    let mut children = Vec::with_capacity(block.statements.len());
    let mut cursor = inner_start;
    let body_limit = inner_end;
    for (i, statement) in block.statements.iter().enumerate() {
        let statement_start = statement.span().start;
        if statement_start > cursor {
            push_comments(
                source,
                comments,
                cursor,
                statement_start,
                &mut children,
                &mut cursor,
            );
        }
        let statement_start = statement.span().start.max(cursor);
        if statement_start > body_limit {
            break;
        }
        let limit = block
            .statements
            .get(i + 1)
            .map_or(body_limit, |next| next.span().start.min(body_limit));
        let semicolon_node = statement_semicolon_node(statement);
        let core_end = statement_end(
            source,
            comments,
            statement.span().end,
            limit,
            semicolon_node,
        );
        let core_end = core_end.min(body_limit).max(statement_start);
        let leading_start = cursor;
        let leading = source
            .get(leading_start as usize..statement_start as usize)
            .unwrap_or("");
        let raw_core = source
            .get(statement_start as usize..core_end as usize)
            .unwrap_or("");
        let has_semicolon = semicolon_node && raw_core.ends_with(';');
        let core = if has_semicolon {
            &raw_core[..raw_core.len() - 1]
        } else {
            raw_core
        };
        children.push(Child {
            kind: classify_statement(source, comments, statement),
            report_span: Span {
                start: statement_start,
                end: core_end,
            },
            leading_start,
            leading,
            core,
            has_semicolon,
            semicolon_node,
        });
        cursor = core_end;
    }
    if cursor < body_limit {
        push_comments(
            source,
            comments,
            cursor,
            body_limit,
            &mut children,
            &mut cursor,
        );
    }
    let after = source
        .get(cursor as usize..body_limit as usize)
        .unwrap_or("");
    let original_semicolon = children
        .iter()
        .rev()
        .find(|child| !child.kind.is_comment())
        .is_some_and(|child| child.semicolon_node && child.has_semicolon);
    out.push(Container {
        at_rule_name,
        inner_start,
        inner_end,
        inner,
        children,
        after,
        newline,
        original_semicolon,
    });
}

fn push_comments<'a>(
    source: &'a str,
    comments: &'a [oxc_css_parser::token::Comment<'a>],
    start: u32,
    end: u32,
    children: &mut Vec<Child<'a>>,
    cursor: &mut u32,
) {
    if start >= end {
        return;
    }
    for comment in comments_in_range(comments, start, end) {
        let span = comment.span;
        if span.start < *cursor || span.end > end {
            continue;
        }
        let leading_start = *cursor;
        let leading = source
            .get(leading_start as usize..span.start as usize)
            .unwrap_or("");
        let core = source
            .get(span.start as usize..span.end as usize)
            .unwrap_or("");
        children.push(Child {
            kind: ChildKind::Comment,
            report_span: span,
            leading_start,
            leading,
            core,
            has_semicolon: false,
            semicolon_node: false,
        });
        *cursor = span.end;
    }
}

fn comments_in_range<'a>(
    comments: &'a [oxc_css_parser::token::Comment<'a>],
    start: u32,
    end: u32,
) -> &'a [oxc_css_parser::token::Comment<'a>] {
    let start_idx = comments.partition_point(|comment| comment.span.start < start);
    let end_idx = comments.partition_point(|comment| comment.span.end <= end);
    if start_idx < end_idx {
        &comments[start_idx..end_idx]
    } else {
        &[]
    }
}

fn statement_semicolon_node(statement: &Statement<'_>) -> bool {
    match statement {
        Statement::Declaration(_)
        | Statement::SassVariableDeclaration(_)
        | Statement::PostcssSimpleVarDeclaration(_)
        | Statement::LessVariableDeclaration(_)
        | Statement::LessMixinCall(_) => true,
        Statement::AtRule(at_rule) => at_rule.block.is_none(),
        Statement::UnknownSassAtRule(rule) => rule.block.is_none(),
        _ => false,
    }
}

/// Computes the end offset of a statement, including its trailing `;` and inline comments.
fn statement_end(
    source: &str,
    comments: &[oxc_css_parser::token::Comment<'_>],
    end: u32,
    limit: u32,
    semicolon_node: bool,
) -> u32 {
    let mut cursor = end;
    let accepts_comments_before_semicolon = semicolon_node;
    let mut inline_comments = comments_in_range(comments, end, limit).iter();
    loop {
        let gap = source.get(cursor as usize..limit as usize).unwrap_or("");
        let rest = gap.trim_start_matches(is_whitespace);
        cursor += (gap.len() - rest.len()) as u32;
        if rest.starts_with(';') {
            return cursor + 1;
        }
        if !accepts_comments_before_semicolon {
            return end;
        }
        let Some(comment) = inline_comments.next().filter(|comment| {
            comment.kind == oxc_css_parser::token::CommentKind::Block
                && comment.span.start == cursor
        }) else {
            return end;
        };
        cursor = comment.span.end;
    }
}

#[inline]
fn is_whitespace(c: char) -> bool {
    c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\x0c'
}

fn classify_statement<'a>(
    source: &'a str,
    comments: &'a [oxc_css_parser::token::Comment<'a>],
    statement: &'a Statement<'a>,
) -> ChildKind<'a> {
    match statement {
        Statement::Declaration(declaration) => {
            let span = ident_span(&declaration.name);
            let prop = source
                .get(span.start as usize..span.end as usize)
                .unwrap_or("");
            declaration_kind(prop)
        }
        Statement::SassVariableDeclaration(declaration) => {
            let prop = source
                .get(declaration.span.start as usize..declaration.colon_span.start as usize)
                .unwrap_or("")
                .trim();
            ChildKind::Declaration {
                prop,
                is_custom: false,
                is_dollar: true,
                is_standard: false,
            }
        }
        Statement::PostcssSimpleVarDeclaration(_) => ChildKind::Declaration {
            prop: "$var",
            is_custom: false,
            is_dollar: true,
            is_standard: false,
        },
        Statement::LessVariableDeclaration(_) => ChildKind::AtVariable,
        Statement::LessMixinCall(_) => ChildKind::LessMixin,
        Statement::QualifiedRule(rule) => ChildKind::Rule {
            selector: source
                .get(rule.selector.span.start as usize..rule.selector.span.end as usize)
                .unwrap_or(""),
        },
        Statement::UnknownQualifiedRule(rule) => ChildKind::Rule {
            selector: source
                .get(rule.prelude.span.start as usize..rule.prelude.span.end as usize)
                .unwrap_or(""),
        },
        Statement::KeyframeBlock(block) => ChildKind::Rule {
            selector: source
                .get(block.span.start as usize..block.block.span.start as usize)
                .unwrap_or("")
                .trim(),
        },
        Statement::LessConditionalQualifiedRule(rule) => ChildKind::Rule {
            selector: source
                .get(rule.selector.span.start as usize..rule.selector.span.end as usize)
                .unwrap_or(""),
        },
        Statement::LessMixinDefinition(definition) => ChildKind::Rule {
            selector: source
                .get(definition.span.start as usize..definition.block.span.start as usize)
                .unwrap_or("")
                .trim(),
        },
        Statement::AtRule(at_rule) => at_rule_kind(source, comments, at_rule),
        Statement::UnknownSassAtRule(rule) => {
            let name_span = ident_span(&rule.name);
            let name = source
                .get(name_span.start as usize..name_span.end as usize)
                .unwrap_or("");
            let params = source
                .get(name_span.end as usize..rule.span.end as usize)
                .unwrap_or("")
                .trim();
            ChildKind::AtRule {
                name,
                params,
                has_block: rule
                    .block
                    .as_ref()
                    .is_some_and(|block| block_has_nodes(source, comments, block)),
            }
        }
        Statement::SassIfAtRule(sass_if) => ChildKind::AtRule {
            name: "if",
            params: source
                .get(sass_if.span.start as usize..sass_if.if_clause.block.span.start as usize)
                .unwrap_or("")
                .trim(),
            has_block: sass_if_has_block(source, comments, sass_if),
        },
        _ => ChildKind::Other,
    }
}

fn declaration_kind(prop: &str) -> ChildKind<'_> {
    let is_custom = prop.starts_with("--");
    let is_dollar = prop.starts_with('$');
    let is_standard = is_standard_syntax_property(prop);
    ChildKind::Declaration {
        prop,
        is_custom,
        is_dollar,
        is_standard,
    }
}

fn at_rule_kind<'a>(
    source: &'a str,
    comments: &'a [oxc_css_parser::token::Comment<'a>],
    at_rule: &'a AtRule<'a>,
) -> ChildKind<'a> {
    let params = at_rule_prelude_span(source, at_rule)
        .and_then(|span| source.get(span.start as usize..span.end as usize))
        .unwrap_or("");
    ChildKind::AtRule {
        name: at_rule.name.name,
        params,
        has_block: at_rule
            .block
            .as_ref()
            .is_some_and(|block| block_has_nodes(source, comments, block)),
    }
}

fn block_has_nodes(
    source: &str,
    comments: &[oxc_css_parser::token::Comment<'_>],
    block: &oxc_css_parser::ast::SimpleBlock<'_>,
) -> bool {
    let Some(block_slice) = source.get(block.span.start as usize..block.span.end as usize) else {
        return !block.statements.is_empty();
    };
    if !block_slice.starts_with('{') || !block_slice.ends_with('}') {
        return !block.statements.is_empty();
    }
    if !block.statements.is_empty() {
        return true;
    }
    !comments_in_range(comments, block.span.start + 1, block.span.end - 1).is_empty()
}

fn sass_if_has_block(
    source: &str,
    comments: &[oxc_css_parser::token::Comment<'_>],
    sass_if: &SassIfAtRule<'_>,
) -> bool {
    block_has_nodes(source, comments, &sass_if.if_clause.block)
        || sass_if
            .else_if_clauses
            .iter()
            .any(|clause| block_has_nodes(source, comments, &clause.block))
        || sass_if
            .else_clause
            .as_ref()
            .is_some_and(|block| block_has_nodes(source, comments, block))
}

/// Returns `true` for a standard CSS property name (not `$var`, `@var`, or interpolation).
#[inline]
#[must_use]
pub fn is_standard_syntax_property(property: &str) -> bool {
    if property.starts_with('$') || property.starts_with('@') {
        return false;
    }
    !has_js_interpolation(property)
}

fn has_js_interpolation(s: &str) -> bool {
    for (open, close) in [("#{", '}'), ("@{", '}'), ("$(", ')')] {
        let mut rest = s;
        while let Some(start) = rest.find(open) {
            let after = &rest[start + open.len()..];
            let Some(end) = after.find(close) else {
                break;
            };
            let body = &after[..end];
            if !body.is_empty() && !body.contains('\n') {
                return true;
            }
            rest = &after[end + close.len_utf8()..];
        }
    }
    false
}

/// `vendor.prefix(prop)` from stylelint-order: the leading `-vendor-`, or `""`.
#[inline]
#[must_use]
pub fn vendor_prefix(prop: &str) -> &str {
    crate::utils::vendor_prefix(prop).unwrap_or("")
}

/// `vendor.unprefixed(prop)` from stylelint-order.
#[inline]
#[must_use]
pub fn vendor_unprefixed(prop: &str) -> &str {
    crate::utils::unprefixed(prop)
}

static SHORTHANDS: LazyLock<HashMap<&'static str, &'static [&'static str]>> =
    LazyLock::new(|| SHORTHAND_DATA.iter().copied().collect());

/// Whether `a` is a shorthand whose longhands include `b`.
#[must_use]
pub fn is_shorthand(a: &str, b: &str) -> bool {
    fn search(a: &str, b: &str, depth: u8) -> bool {
        if depth > 32 {
            return false;
        }
        let Some(longhands) = SHORTHANDS.get(a) else {
            return false;
        };
        if longhands.contains(&b) {
            return true;
        }
        longhands
            .iter()
            .any(|longhand| search(longhand, b, depth + 1))
    }
    search(a, b, 0)
}

/// ASCII-lowercases `value`, borrowing it when it is already lowercase.
#[inline]
pub fn ascii_lowercase_cow(value: &str) -> Cow<'_, str> {
    if value.bytes().any(|byte| byte.is_ascii_uppercase()) {
        Cow::Owned(value.to_ascii_lowercase())
    } else {
        Cow::Borrowed(value)
    }
}

/// `vendor.unprefixed(prop).toLowerCase()` with the `osx-` hack used by order rules.
#[must_use]
pub fn normalized_property_name(prop: &str) -> Cow<'_, str> {
    let lower = ascii_lowercase_cow(vendor_unprefixed(prop));
    if let Some(rest) = lower.strip_prefix("osx-") {
        Cow::Owned(rest.to_owned())
    } else {
        lower
    }
}

/// `checkAlphabeticalOrder` from stylelint-order.
#[must_use]
pub fn check_alphabetical_order(
    first_prop_name: &str,
    first_unprefixed_name: &str,
    second_prop_name: &str,
    second_unprefixed_name: &str,
) -> bool {
    let first_prop_name = ascii_lowercase_cow(first_prop_name);
    let second_prop_name = ascii_lowercase_cow(second_prop_name);
    let first_unprefixed = ascii_lowercase_cow(first_unprefixed_name);
    let second_unprefixed = ascii_lowercase_cow(second_unprefixed_name);

    if is_shorthand(first_unprefixed.as_ref(), second_unprefixed.as_ref()) {
        return true;
    }
    if is_shorthand(second_unprefixed.as_ref(), first_unprefixed.as_ref()) {
        return false;
    }
    if first_unprefixed == second_unprefixed {
        if vendor_prefix(first_prop_name.as_ref()).is_empty()
            && !vendor_prefix(second_prop_name.as_ref()).is_empty()
        {
            return false;
        }
        return true;
    }
    first_unprefixed < second_unprefixed
}

/// Adds an empty line to `before` following `addEmptyLineBefore`.
#[must_use]
pub fn add_empty_line_before(before: &str, newline: &str) -> String {
    if !before.contains('\n') {
        format!("{newline}{newline}{before}")
    } else if before.starts_with('\n') || before.starts_with("\r\n") {
        format!("{newline}{before}")
    } else if before.ends_with('\n') {
        format!("{before}{newline}")
    } else if let Some(index) = before.find('\n') {
        let insert = if index > 0 && before.as_bytes()[index - 1] == b'\r' {
            index - 1
        } else {
            index
        };
        format!("{}{}{}", &before[..insert], newline, &before[insert..])
    } else {
        format!("{newline}{newline}{before}")
    }
}

static EMPTY_LINES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:\r?\n\s*\r?\n)+").expect("valid regex"));

/// Removes empty lines from `before` following `removeEmptyLinesBefore`.
#[must_use]
pub fn remove_empty_lines_before(before: &str, newline: &str) -> String {
    EMPTY_LINES.replace_all(before, newline).into_owned()
}

/// The fix for adding or removing an empty line before `child`.
#[must_use]
pub fn empty_line_fix(child: &Child<'_>, expect_empty: bool, newline: &str) -> Fix {
    let replacement = if expect_empty {
        add_empty_line_before(child.leading, newline)
    } else {
        remove_empty_lines_before(child.leading, newline)
    };
    Fix::single(
        Span {
            start: child.leading_start,
            end: child.report_span.start,
        },
        replacement,
    )
    .with_node(child.report_span)
}

/// Compiles a stylelint-order string/regex configuration value.
///
/// Accepts `/pattern/flags` literals (JSON cannot carry a JS `RegExp`) and plain
/// pattern strings, which are compiled as regexes like `new RegExp(string)`.
#[must_use]
pub fn compile_pattern(value: &Value) -> Option<(Regex, String)> {
    let raw = value.as_str()?;
    let regex = parse_slash_regex(raw).or_else(|| Regex::new(raw).ok())?;
    Some((regex, raw.to_owned()))
}

fn parse_slash_regex(raw: &str) -> Option<Regex> {
    let rest = raw.strip_prefix('/')?;
    let last_slash = rest.rfind('/')?;
    let pattern = &rest[..last_slash];
    let flags = &rest[last_slash + 1..];
    if !flags
        .bytes()
        .all(|flag| matches!(flag, b'd' | b'g' | b'i' | b'm' | b's' | b'u' | b'v' | b'y'))
    {
        return None;
    }
    let mut builder = regex::RegexBuilder::new(pattern);
    builder.case_insensitive(flags.contains('i'));
    builder.multi_line(flags.contains('m'));
    builder.dot_matches_new_line(flags.contains('s'));
    builder.build().ok()
}

/// Returns `true` if any child's leading whitespace or the block trailing text contains `${`.
#[must_use]
pub fn has_styled_interpolation(container: &Container<'_>) -> bool {
    container.after.contains("${")
        || container
            .children
            .iter()
            .any(|child| child.leading.contains("${"))
}

/// `isAllowedToProcess(node)` from postcss-sorting.
#[must_use]
pub fn is_allowed_to_process(container: &Container<'_>) -> bool {
    is_allowed_ignoring_interpolation(container) && !has_styled_interpolation(container)
}

/// `isAllowedToProcess(node, { ignoreInterpolations: true })`.
#[must_use]
pub fn is_allowed_ignoring_interpolation(container: &Container<'_>) -> bool {
    if let Some(name) = container.at_rule_name
        && matches!(
            name.to_ascii_lowercase().as_str(),
            "function" | "if" | "else" | "for" | "each" | "while"
        )
    {
        return false;
    }
    !container.children.is_empty()
}

/// `isRuleWithNodes`: the container has at least one child (comments included).
#[inline]
#[must_use]
pub fn has_children(container: &Container<'_>) -> bool {
    !container.children.is_empty()
}

/// `unspecifiedPropertiesPosition` for postcss-sorting's properties-order sorter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortUnspecified {
    Top,
    Bottom,
    BottomAlphabetical,
}

/// Mode of the postcss-sorting declaration sorter.
#[derive(Clone, Copy)]
pub enum PropertySortMode<'a> {
    Alphabetical,
    Ordered {
        flat_order: &'a [String],
        unspecified: SortUnspecified,
    },
}

#[derive(Clone)]
struct SortDeclaration<'a> {
    child_index: usize,
    unprefixed_name: Cow<'a, str>,
    is_decl: bool,
    has_vendor_prefix: bool,
    order_data: Option<usize>,
    unspecified: SortUnspecified,
    initial_index: f64,
}

fn compare_declarations_alphabetically(
    a: &SortDeclaration<'_>,
    b: &SortDeclaration<'_>,
) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    if is_shorthand(a.unprefixed_name.as_ref(), b.unprefixed_name.as_ref()) {
        return Ordering::Less;
    }
    if is_shorthand(b.unprefixed_name.as_ref(), a.unprefixed_name.as_ref()) {
        return Ordering::Greater;
    }
    if a.unprefixed_name == b.unprefixed_name {
        if a.is_decl && b.is_decl {
            if !a.has_vendor_prefix && b.has_vendor_prefix {
                return Ordering::Greater;
            }
            if a.has_vendor_prefix && !b.has_vendor_prefix {
                return Ordering::Less;
            }
        }
        return a
            .initial_index
            .partial_cmp(&b.initial_index)
            .unwrap_or(Ordering::Equal);
    }
    if a.unprefixed_name <= b.unprefixed_name {
        Ordering::Less
    } else {
        Ordering::Greater
    }
}

fn compare_ordered_declarations(
    a: &SortDeclaration<'_>,
    b: &SortDeclaration<'_>,
) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    if a.is_decl && b.is_decl && a.unprefixed_name == b.unprefixed_name {
        if !a.has_vendor_prefix && b.has_vendor_prefix {
            return Ordering::Greater;
        }
        if a.has_vendor_prefix && !b.has_vendor_prefix {
            return Ordering::Less;
        }
    }
    if let (Some(a_order), Some(b_order)) = (a.order_data, b.order_data)
        && a_order != b_order
    {
        return a_order.cmp(&b_order);
    }
    if a.unspecified == SortUnspecified::Bottom
        || a.unspecified == SortUnspecified::BottomAlphabetical
        || b.unspecified == SortUnspecified::BottomAlphabetical
    {
        if a.order_data.is_some() && b.order_data.is_none() {
            return Ordering::Less;
        }
        if a.order_data.is_none() && b.order_data.is_some() {
            return Ordering::Greater;
        }
    }
    if a.unspecified == SortUnspecified::Top {
        if a.order_data.is_some() && b.order_data.is_none() {
            return Ordering::Greater;
        }
        if a.order_data.is_none() && b.order_data.is_some() {
            return Ordering::Less;
        }
    }
    if a.unspecified == SortUnspecified::BottomAlphabetical
        && a.order_data.is_none()
        && b.order_data.is_none()
    {
        return compare_declarations_alphabetically(a, b);
    }
    a.initial_index
        .partial_cmp(&b.initial_index)
        .unwrap_or(Ordering::Equal)
}

/// postcss-sorting's `sortNodeProperties` for a container.
///
/// Returns the new inner block text, or `None` when the container is skipped,
/// has no sortable declarations, or the order does not change.
#[must_use]
pub fn sort_properties<'a>(
    container: &'a Container<'_>,
    mode: PropertySortMode<'_>,
) -> Option<String> {
    if !is_allowed_ignoring_interpolation(container) || !is_allowed_to_process(container) {
        return None;
    }
    let expected_order: Option<HashMap<&str, usize>> = match mode {
        PropertySortMode::Alphabetical => None,
        PropertySortMode::Ordered { flat_order, .. } => {
            let mut map = HashMap::with_capacity(flat_order.len());
            for (index, property) in flat_order.iter().enumerate() {
                map.insert(property.as_str(), index);
            }
            Some(map)
        }
    };
    let unspecified = match mode {
        PropertySortMode::Alphabetical => SortUnspecified::Bottom,
        PropertySortMode::Ordered { unspecified, .. } => unspecified,
    };

    let mut declarations: Vec<SortDeclaration<'a>> = Vec::new();
    let mut processed = vec![false; container.children.len()];
    let mut found_any = false;

    for (index, child) in container.children.iter().enumerate() {
        let ChildKind::Declaration {
            prop,
            is_custom: false,
            is_standard: true,
            ..
        } = child.kind
        else {
            continue;
        };
        found_any = true;
        let normalized: Cow<'a, str> = normalized_property_name(prop);
        let order_data = expected_order
            .as_ref()
            .and_then(|map| map.get(normalized.as_ref()).copied());
        let base = SortDeclaration {
            child_index: index,
            unprefixed_name: normalized,
            is_decl: true,
            has_vendor_prefix: !vendor_prefix(prop).is_empty(),
            order_data,
            unspecified,
            initial_index: index as f64,
        };

        let mut comments_before = Vec::new();
        let mut before_index = index;
        let mut before_count = 0usize;
        while before_index > 0 {
            before_index -= 1;
            let candidate = &container.children[before_index];
            if !candidate.kind.is_comment() {
                break;
            }
            if candidate.leading.is_empty()
                || (!candidate.leading.contains('\n') && before_index > 0)
            {
                break;
            }
            before_count += 1;
            let mut comment = base.clone();
            comment.child_index = before_index;
            comment.is_decl = false;
            comment.has_vendor_prefix = false;
            comment.initial_index = index as f64 - 0.0001 * before_count as f64;
            processed[before_index] = true;
            comments_before.push(comment);
        }
        comments_before.reverse();

        let mut comments_after = Vec::new();
        let mut after_index = index;
        let mut after_count = 0usize;
        while after_index + 1 < container.children.len() {
            after_index += 1;
            let candidate = &container.children[after_index];
            if !candidate.kind.is_comment() {
                break;
            }
            if candidate.leading.is_empty() || candidate.leading.contains('\n') {
                break;
            }
            after_count += 1;
            let mut comment = base.clone();
            comment.child_index = after_index;
            comment.is_decl = false;
            comment.has_vendor_prefix = false;
            comment.initial_index = index as f64 + 0.0001 * after_count as f64;
            processed[after_index] = true;
            comments_after.push(comment);
        }
        processed[index] = true;
        declarations.extend(comments_before);
        declarations.push(base);
        declarations.extend(comments_after);
    }

    if !found_any {
        return None;
    }

    match mode {
        PropertySortMode::Alphabetical => {
            declarations.sort_by(compare_declarations_alphabetically);
        }
        PropertySortMode::Ordered { .. } => {
            declarations.sort_by(compare_ordered_declarations);
        }
    }

    let mut order = Vec::with_capacity(container.children.len());
    let mut inserted = false;
    for (index, is_processed) in processed.iter().enumerate() {
        if *is_processed {
            if !inserted {
                inserted = true;
                order.extend(declarations.iter().map(|item| item.child_index));
            }
        } else {
            order.push(index);
        }
    }
    container.reordered_inner(&order, false)
}
