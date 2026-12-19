//! Shared PostCSS-like node tree for the `stylelint-scss`/`stylelint-less` rules.

use oxc_css_parser::{
    Span,
    ast::{AtRule, ComponentValue, Declaration, SassIfAtRule, SimpleBlock, Statement},
    token::{Comment, CommentKind},
};

use crate::{context::LintContext, utils::ident_span};

#[derive(Clone, Copy)]
pub enum NodeKind<'a> {
    Root,
    Rule {
        selector: &'a str,
        selector_span: Span,
    },
    AtRule {
        name: &'a str,
        name_span: Span,
        params: &'a str,
        params_span: Span,
        after_name: &'a str,
        has_block: bool,
        is_variable: bool,
        is_mixin: bool,
        is_function: bool,
    },
    Declaration {
        prop: &'a str,
        prop_span: Span,
        value: &'a str,
        value_span: Span,
        between: &'a str,
    },
    Comment {
        text: &'a str,
        kind: CommentKind,
    },
    Other,
}

pub struct Node<'a> {
    pub kind: NodeKind<'a>,
    /// Full source text of the node (PostCSS `toString()`).
    pub text: &'a str,
    pub start: u32,
    pub end: u32,
    pub range: Span,
    pub before: &'a str,
    pub before_start: u32,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub block_between: &'a str,
    pub open_brace: Option<u32>,
    pub close_brace: Option<u32>,
    pub inner_start: u32,
    pub inner_end: u32,
    pub after: &'a str,
    pub has_semicolon: bool,
    pub semicolon_node: bool,
    pub original_semicolon: bool,
    pub is_empty_block: bool,
}

impl<'a> Node<'a> {
    #[inline]
    #[must_use]
    pub fn is_rule(&self) -> bool {
        matches!(self.kind, NodeKind::Rule { .. })
    }

    #[inline]
    #[must_use]
    pub fn is_at_rule(&self) -> bool {
        matches!(self.kind, NodeKind::AtRule { .. })
    }

    #[inline]
    #[must_use]
    pub fn is_declaration(&self) -> bool {
        matches!(self.kind, NodeKind::Declaration { .. })
    }

    #[inline]
    #[must_use]
    pub fn is_comment(&self) -> bool {
        matches!(self.kind, NodeKind::Comment { .. })
    }

    #[inline]
    #[must_use]
    pub fn is_line_comment(&self) -> bool {
        matches!(
            self.kind,
            NodeKind::Comment {
                kind: CommentKind::Line,
                ..
            }
        )
    }

    #[must_use]
    pub fn at_rule(&self) -> Option<AtRuleView<'a>> {
        match self.kind {
            NodeKind::AtRule {
                name,
                name_span,
                params,
                params_span,
                after_name,
                has_block,
                is_variable,
                is_mixin,
                is_function,
            } => Some(AtRuleView {
                name,
                name_span,
                params,
                params_span,
                after_name,
                has_block,
                is_variable,
                is_mixin,
                is_function,
            }),
            _ => None,
        }
    }

    #[must_use]
    pub fn decl(&self) -> Option<DeclView<'a>> {
        match self.kind {
            NodeKind::Declaration {
                prop,
                prop_span,
                value,
                value_span,
                between,
            } => Some(DeclView {
                prop,
                prop_span,
                value,
                value_span,
                between,
            }),
            _ => None,
        }
    }

    #[must_use]
    pub fn rule_selector(&self) -> Option<(&'a str, Span)> {
        match self.kind {
            NodeKind::Rule {
                selector,
                selector_span,
            } => Some((selector, selector_span)),
            _ => None,
        }
    }
}

pub struct AtRuleView<'a> {
    pub name: &'a str,
    pub name_span: Span,
    pub params: &'a str,
    pub params_span: Span,
    pub after_name: &'a str,
    pub has_block: bool,
    pub is_variable: bool,
    pub is_mixin: bool,
    pub is_function: bool,
}

pub struct DeclView<'a> {
    pub prop: &'a str,
    pub prop_span: Span,
    pub value: &'a str,
    pub value_span: Span,
    pub between: &'a str,
}

pub struct FunctionCall<'a> {
    pub name: &'a str,
    pub name_start: u32,
    pub open_paren: u32,
    pub close_paren: u32,
}

pub struct Argument<'a> {
    pub key: Option<&'a str>,
    pub start: u32,
    pub end: u32,
}

pub fn function_calls<'a>(source: &'a str, span: Span) -> Vec<FunctionCall<'a>> {
    let bytes = source.as_bytes();
    let mut calls: Vec<FunctionCall<'a>> = Vec::new();
    let start = (span.start as usize).min(bytes.len());
    let end = (span.end as usize).min(bytes.len());
    let mut i = start;
    let mut quote: Option<u8> = None;
    while i < end {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            quote = Some(b);
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < end && bytes[i + 1] == b'*' {
            if let Some(rel) = source[i + 2..end].find("*/") {
                i += 2 + rel + 2;
                continue;
            }
            break;
        }
        if b == b'/' && i + 1 < end && bytes[i + 1] == b'/' {
            break;
        }
        let is_name_start =
            b.is_ascii_alphabetic() || matches!(b, b'_' | b'-' | b'$' | b'#' | b'%');
        if is_name_start {
            let name_start = i;
            i += 1;
            while i < end {
                let c = bytes[i];
                if c.is_ascii_alphanumeric()
                    || matches!(c, b'_' | b'-' | b'$' | b'.' | b'#' | b'{' | b'}' | b'%')
                {
                    i += 1;
                } else {
                    break;
                }
            }
            if i < end
                && bytes[i] == b'('
                && let Some(close) = matching_paren(source, i, end)
            {
                calls.push(FunctionCall {
                    name: &source[name_start..i],
                    name_start: name_start as u32,
                    open_paren: i as u32,
                    close_paren: close as u32,
                });
                i += 1;
                continue;
            }
            if i == name_start {
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    calls
}

fn matching_paren(source: &str, open: usize, end: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    let mut quote: Option<u8> = None;
    while i < end {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'/' if i + 1 < end && bytes[i + 1] == b'*' => {
                let rel = source[i + 2..end].find("*/")?;
                i += 2 + rel + 2;
                continue;
            }
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

pub fn parse_arguments<'a>(source: &'a str, open: u32, close: u32) -> Vec<Argument<'a>> {
    let bytes = source.as_bytes();
    let start = (open as usize + 1).min(bytes.len());
    let end = (close as usize).min(bytes.len());
    let mut args = Vec::new();
    let mut segment_start = start;
    let mut depth = 0usize;
    let mut quote = None;
    let mut i = start;
    while i <= end {
        let at_end = i == end;
        let byte = if at_end { 0 } else { bytes[i] };
        if at_end || (byte == b',' && depth == 0 && quote.is_none()) {
            let raw_seg = &source[segment_start..i];
            let trimmed = raw_seg.trim();
            if !trimmed.is_empty() {
                let lead = raw_seg.len() - raw_seg.trim_start().len();
                let abs_start = segment_start + lead;
                let abs_end = abs_start + trimmed.len();
                let key = top_level_colon(trimmed).map(|colon| trimmed[..colon].trim());
                args.push(Argument {
                    key,
                    start: abs_start as u32,
                    end: abs_end as u32,
                });
            }
            segment_start = i + 1;
            i += 1;
            continue;
        }
        if let Some(q) = quote {
            if byte == q && !(i > start && bytes[i - 1] == b'\\') {
                quote = None;
            }
        } else if byte == b'"' || byte == b'\'' {
            quote = Some(byte);
        } else if byte == b'(' || byte == b'[' {
            depth += 1;
        } else if byte == b')' || byte == b']' {
            depth = depth.saturating_sub(1);
        }
        i += 1;
    }
    args
}

fn top_level_colon(value: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut quote = None;
    let bytes = value.as_bytes();
    for (i, &byte) in bytes.iter().enumerate() {
        if let Some(q) = quote {
            if byte == q {
                quote = None;
            }
            continue;
        }
        match byte {
            b'"' | b'\'' => quote = Some(byte),
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b':' if depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

pub fn is_standard_syntax_property_scss(property: &str) -> bool {
    if property.starts_with('$') || property.starts_with('@') {
        return false;
    }
    if property.ends_with("+_") || property.ends_with('+') {
        return false;
    }
    !crate::utils::has_interpolation(property)
}

/// `parseNestedPropRoot(propertyString).propName.value`.
pub fn parse_nested_prop_name(property_string: &str) -> Option<String> {
    let chars: Vec<char> = property_string.chars().collect();
    let mut stack = vec!["normal"];
    let mut i = 0;
    while i < chars.len() {
        let character = chars[i];
        let prev = i.checked_sub(1).map(|idx| chars[idx]);
        if character == '"' || character == '\'' {
            let mode = *stack.last().unwrap_or(&"normal");
            let string_mode = if character == '"' {
                "string:\""
            } else {
                "string:'"
            };
            if !mode.starts_with("string:") {
                stack.push(string_mode);
                i += 1;
                continue;
            }
            if mode == string_mode && prev != Some('\\') {
                stack.pop();
            }
            i += 1;
            continue;
        }
        if character == '{' {
            stack.push("interpolation");
            i += 1;
            continue;
        }
        if character == '}' {
            stack.pop();
            i += 1;
            continue;
        }
        if stack.last().copied() == Some("normal") && character == ':' && prev != Some('\\') {
            let property_name: String = chars[..i].iter().collect();
            let raw_value: String = chars[i + 1..].iter().collect();
            if !raw_value.is_empty() {
                let value = raw_value.trim();
                let ws_before = raw_value.len() - raw_value.trim_start().len();
                let starts_decl = value
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | '$' | '\'' | '"'));
                if ws_before == 0 && !starts_decl {
                    return None;
                }
            }
            return Some(property_name.trim().to_string());
        }
        i += 1;
    }
    None
}

pub fn newline(source: &str) -> &'static str {
    if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

/// `whitespaceChecker("space", expectation, ...).before` violation test.
pub fn space_before_violation(source: &str, index: usize, always: bool) -> bool {
    if index == 0 || index > source.len() {
        return false;
    }
    let bytes = source.as_bytes();
    let prev = bytes[index - 1];
    if always {
        if prev == b' ' {
            return index >= 2 && crate::utils::is_js_whitespace(bytes[index - 2] as char);
        }
        true
    } else {
        crate::utils::is_js_whitespace(prev as char)
    }
}

pub struct Tree<'a> {
    pub source: &'a str,
    pub nodes: Vec<Node<'a>>,
}

impl Tree<'_> {
    #[inline]
    #[must_use]
    pub fn parent(&self, id: usize) -> Option<usize> {
        self.nodes[id].parent
    }

    #[must_use]
    pub fn parent_is_root(&self, id: usize) -> bool {
        self.nodes[id].parent == Some(0)
    }

    #[must_use]
    pub fn is_inside_at_rule_named(&self, id: usize, name: &str) -> bool {
        let mut current = self.nodes[id].parent;
        while let Some(id) = current {
            if let Some(rule) = self.nodes[id].at_rule()
                && rule.name == name
            {
                return true;
            }
            current = self.nodes[id].parent;
        }
        false
    }

    #[must_use]
    pub fn prev_sibling(&self, id: usize) -> Option<usize> {
        let parent = self.nodes[id].parent?;
        let siblings = &self.nodes[parent].children;
        let pos = siblings.iter().position(|&child| child == id)?;
        pos.checked_sub(1).map(|index| siblings[index])
    }

    #[must_use]
    pub fn next_sibling(&self, id: usize) -> Option<usize> {
        let parent = self.nodes[id].parent?;
        let siblings = &self.nodes[parent].children;
        let pos = siblings.iter().position(|&child| child == id)?;
        siblings.get(pos + 1).copied()
    }

    #[must_use]
    pub fn node_text(&self, id: usize) -> &str {
        self.nodes[id].text
    }

    #[must_use]
    pub fn word_span(&self, id: usize, word: &str) -> Span {
        let node = &self.nodes[id];
        if let Some(offset) = node.text.find(word) {
            let start = node.start + offset as u32;
            Span {
                start,
                end: start + word.len() as u32,
            }
        } else {
            node.range
        }
    }

    #[must_use]
    pub fn index_span(&self, id: usize, index: usize, end_index: Option<usize>) -> Span {
        let node = &self.nodes[id];
        let start = node.start + u32::try_from(index).unwrap_or(u32::MAX);
        let end = match end_index {
            Some(end) => node.start + u32::try_from(end).unwrap_or(u32::MAX),
            None => node.range.end,
        };
        Span {
            start,
            end: end.max(start),
        }
    }
}

/// Builds the node tree for the current stylesheet.
#[must_use]
pub fn tree<'a>(ctx: &LintContext<'a>) -> Tree<'a> {
    build_tree(ctx)
}

/// Builds the node tree for the current stylesheet.
#[must_use]
pub fn build_tree<'a>(ctx: &LintContext<'a>) -> Tree<'a> {
    let source = ctx.source;
    let mut nodes = Vec::new();
    nodes.push(Node {
        kind: NodeKind::Root,
        text: source,
        start: 0,
        end: source.len() as u32,
        range: Span {
            start: 0,
            end: source.len() as u32,
        },
        before: "",
        before_start: 0,
        parent: None,
        children: Vec::new(),
        block_between: "",
        open_brace: None,
        close_brace: None,
        inner_start: 0,
        inner_end: source.len() as u32,
        after: "",
        has_semicolon: false,
        semicolon_node: false,
        original_semicolon: false,
        is_empty_block: false,
    });
    build_container(
        &mut nodes,
        source,
        ctx.comments,
        0,
        ctx.stylesheet.statements,
        0,
        source.len() as u32,
    );
    Tree { source, nodes }
}

fn build_container<'a>(
    nodes: &mut Vec<Node<'a>>,
    source: &'a str,
    comments: &'a [Comment<'a>],
    parent_id: usize,
    statements: &'a [Statement<'a>],
    inner_start: u32,
    inner_end: u32,
) {
    let mut cursor = inner_start;
    let mut child_ids = Vec::new();

    for (index, statement) in statements.iter().enumerate() {
        let raw_start = statement.span().start;
        if raw_start > inner_end {
            break;
        }
        if raw_start > cursor {
            push_comments_range(
                nodes,
                source,
                comments,
                parent_id,
                cursor,
                raw_start,
                &mut child_ids,
                &mut cursor,
            );
        }
        if raw_start.max(cursor) > inner_end {
            break;
        }
        let limit = statements
            .get(index + 1)
            .map_or(inner_end, |next| next.span().start.min(inner_end));

        if let Statement::SassIfAtRule(sass_if) = statement {
            let chain_end = sass_if.span.end.min(inner_end);
            push_sass_if(nodes, source, comments, parent_id, sass_if, &mut child_ids);
            cursor = chain_end;
            continue;
        }

        let id = push_statement(nodes, source, comments, parent_id, statement, limit);
        child_ids.push(id);
        cursor = nodes[id].range.end.max(raw_start).min(inner_end);
    }

    if cursor < inner_end {
        push_comments_range(
            nodes,
            source,
            comments,
            parent_id,
            cursor,
            inner_end,
            &mut child_ids,
            &mut cursor,
        );
    }

    let after = source
        .get(cursor.min(inner_end) as usize..inner_end as usize)
        .unwrap_or("");
    nodes[parent_id].children = child_ids;
    nodes[parent_id].inner_start = inner_start;
    nodes[parent_id].inner_end = inner_end;
    nodes[parent_id].after = after;
    nodes[parent_id].original_semicolon = nodes[parent_id]
        .children
        .iter()
        .rev()
        .map(|&id| &nodes[id])
        .find(|node| !node.is_comment())
        .is_some_and(|node| node.semicolon_node && node.has_semicolon);
}

#[allow(clippy::too_many_arguments)]
fn push_comments_range<'a>(
    nodes: &mut Vec<Node<'a>>,
    source: &'a str,
    comments: &'a [Comment<'a>],
    parent_id: usize,
    start: u32,
    end: u32,
    child_ids: &mut Vec<usize>,
    cursor: &mut u32,
) {
    if start >= end {
        return;
    }
    let start_idx = comments.partition_point(|comment| comment.span.start < *cursor);
    let end_idx = comments.partition_point(|comment| comment.span.end <= end);
    if start_idx >= end_idx {
        return;
    }
    for comment in &comments[start_idx..end_idx] {
        let span = comment.span;
        if span.start < *cursor || span.end > end {
            continue;
        }
        let before_start = scan_back_whitespace(source, span.start, *cursor);
        let before = source
            .get(before_start as usize..span.start as usize)
            .unwrap_or("");
        let raw = source
            .get(span.start as usize..span.end as usize)
            .unwrap_or("");
        let id = nodes.len();
        nodes.push(Node {
            kind: NodeKind::Comment {
                text: comment.content,
                kind: comment.kind,
            },
            text: raw,
            start: span.start,
            end: span.end,
            range: span,
            before,
            before_start,
            parent: Some(parent_id),
            children: Vec::new(),
            block_between: "",
            open_brace: None,
            close_brace: None,
            inner_start: span.end,
            inner_end: span.end,
            after: "",
            has_semicolon: false,
            semicolon_node: false,
            original_semicolon: false,
            is_empty_block: false,
        });
        child_ids.push(id);
        *cursor = span.end;
    }
}

fn scan_back_whitespace(source: &str, start: u32, lower_bound: u32) -> u32 {
    let bytes = source.as_bytes();
    let mut pos = start.min(bytes.len() as u32) as usize;
    let lower = lower_bound.min(pos as u32) as usize;
    while pos > lower && bytes[pos - 1].is_ascii_whitespace() {
        pos -= 1;
    }
    pos as u32
}

fn scan_semicolon(source: &str, from: u32, limit: u32) -> Option<u32> {
    let bytes = source.as_bytes();
    let mut pos = from as usize;
    let limit = (limit as usize).min(bytes.len());
    while pos < limit {
        match bytes[pos] {
            b' ' | b'\t' | b'\n' | b'\r' | 0x0c => pos += 1,
            b'/' if pos + 1 < limit && bytes[pos + 1] == b'*' => {
                let rest = &source[pos + 2..limit];
                let end = rest.find("*/")?;
                pos = pos + 2 + end + 2;
            }
            b';' => return Some(pos as u32),
            _ => return None,
        }
    }
    None
}

fn nested_declaration_block<'a>(decl: &'a Declaration<'a>) -> Option<&'a SimpleBlock<'a>> {
    match decl.value.last() {
        Some(ComponentValue::SassNestingDeclaration(nesting)) => Some(&nesting.block),
        _ => None,
    }
}

fn statement_has_block(statement: &Statement<'_>) -> bool {
    match statement {
        Statement::QualifiedRule(_)
        | Statement::UnknownQualifiedRule(_)
        | Statement::KeyframeBlock(_)
        | Statement::LessConditionalQualifiedRule(_)
        | Statement::LessMixinDefinition(_) => true,
        Statement::Declaration(decl) => nested_declaration_block(decl).is_some(),
        Statement::AtRule(at_rule) => at_rule.block.is_some(),
        Statement::UnknownSassAtRule(rule) => rule.block.is_some(),
        Statement::SassIfAtRule(_) => true,
        _ => false,
    }
}

fn statement_semicolon_node(statement: &Statement<'_>) -> bool {
    matches!(
        statement,
        Statement::Declaration(_)
            | Statement::SassVariableDeclaration(_)
            | Statement::PostcssSimpleVarDeclaration(_)
            | Statement::LessVariableDeclaration(_)
            | Statement::LessMixinCall(_)
    ) || matches!(statement, Statement::AtRule(at_rule) if at_rule.block.is_none())
        || matches!(statement, Statement::UnknownSassAtRule(rule) if rule.block.is_none())
}

fn statement_block<'a>(
    statement: &'a Statement<'a>,
) -> Option<&'a oxc_css_parser::ast::SimpleBlock<'a>> {
    match statement {
        Statement::QualifiedRule(rule) => Some(&rule.block),
        Statement::UnknownQualifiedRule(rule) => Some(&rule.block),
        Statement::KeyframeBlock(block) => Some(&block.block),
        Statement::LessConditionalQualifiedRule(rule) => Some(&rule.block),
        Statement::LessMixinDefinition(mixin) => Some(&mixin.block),
        Statement::Declaration(decl) => nested_declaration_block(decl),
        Statement::AtRule(at_rule) => at_rule.block.as_ref(),
        Statement::UnknownSassAtRule(rule) => rule.block.as_ref(),
        _ => None,
    }
}

fn push_statement<'a>(
    nodes: &mut Vec<Node<'a>>,
    source: &'a str,
    comments: &'a [Comment<'a>],
    parent_id: usize,
    statement: &'a Statement<'a>,
    limit: u32,
) -> usize {
    let span = statement.span();
    let start = span.start;
    let has_block = statement_has_block(statement);
    let semicolon_node = statement_semicolon_node(statement);
    let mut range_end = span.end;
    let mut has_semicolon = false;
    if !has_block
        && semicolon_node
        && let Some(pos) = scan_semicolon(source, span.end, limit)
    {
        range_end = pos + 1;
        has_semicolon = true;
    }
    let text_end = span.end;
    let text = source.get(start as usize..text_end as usize).unwrap_or("");
    let before_start = scan_back_whitespace(source, start, 0);
    let before = source
        .get(before_start as usize..start as usize)
        .unwrap_or("");

    let mut node = Node {
        kind: classify_statement(source, statement),
        text,
        start,
        end: text_end,
        range: Span {
            start,
            end: range_end,
        },
        before,
        before_start,
        parent: Some(parent_id),
        children: Vec::new(),
        block_between: "",
        open_brace: None,
        close_brace: None,
        inner_start: text_end,
        inner_end: text_end,
        after: "",
        has_semicolon,
        semicolon_node,
        original_semicolon: false,
        is_empty_block: false,
    };

    if let Some(block) = statement_block(statement) {
        node.open_brace = Some(block.span.start);
        node.close_brace = Some(block.span.end.saturating_sub(1));
        node.inner_start = block.span.start + 1;
        node.inner_end = block.span.end.saturating_sub(1);
        node.is_empty_block = block.statements.is_empty();
    }

    match statement {
        Statement::Declaration(decl) => fill_declaration_fields(source, decl, &mut node),
        Statement::SassVariableDeclaration(decl) => {
            fill_sass_variable_fields(source, decl, &mut node);
        }
        Statement::PostcssSimpleVarDeclaration(decl) => {
            fill_postcss_var_fields(source, decl, &mut node);
        }
        Statement::LessVariableDeclaration(decl) => {
            fill_less_variable_fields(source, decl, &mut node);
        }
        Statement::AtRule(at_rule) => fill_at_rule_fields(source, at_rule, &mut node),
        Statement::UnknownSassAtRule(rule) => {
            fill_unknown_sass_at_rule_fields(source, rule, &mut node);
        }
        _ => fill_rule_fields(source, statement, &mut node),
    }

    let id = nodes.len();
    nodes.push(node);
    if let Some(block) = statement_block(statement) {
        build_container(
            nodes,
            source,
            comments,
            id,
            block.statements,
            block.span.start + 1,
            block.span.end.saturating_sub(1),
        );
    }
    id
}

fn fill_rule_fields<'a>(source: &'a str, statement: &'a Statement<'a>, node: &mut Node<'a>) {
    let selector_span = match statement {
        Statement::QualifiedRule(rule) => rule.selector.span,
        Statement::UnknownQualifiedRule(rule) => rule.prelude.span,
        Statement::KeyframeBlock(block) => Span {
            start: block.span.start,
            end: block.block.span.start,
        },
        Statement::LessConditionalQualifiedRule(rule) => rule.selector.span,
        Statement::LessMixinDefinition(mixin) => Span {
            start: mixin.span.start,
            end: mixin.block.span.start,
        },
        _ => node.range,
    };
    let selector = source
        .get(selector_span.start as usize..selector_span.end as usize)
        .unwrap_or("")
        .trim();
    node.kind = NodeKind::Rule {
        selector,
        selector_span,
    };
    if let Some(open) = node.open_brace {
        let between_start = selector_span.end.min(open);
        node.block_between = source
            .get(between_start as usize..open as usize)
            .unwrap_or("");
    }
}

fn fill_declaration_fields<'a>(source: &'a str, decl: &'a Declaration<'a>, node: &mut Node<'a>) {
    let prop_span = Span {
        start: decl.span.start,
        end: decl.colon_span.start,
    };
    let prop_raw = source
        .get(prop_span.start as usize..prop_span.end as usize)
        .unwrap_or("")
        .trim_end();
    let prop_span = Span {
        start: prop_span.start,
        end: prop_span.start + prop_raw.len() as u32,
    };
    let value_end = nested_declaration_block(decl)
        .map_or_else(|| decl.span.end.min(node.end), |block| block.span.start);
    let raw_value = source
        .get(decl.colon_span.end as usize..value_end as usize)
        .unwrap_or("");
    let trimmed_value = raw_value.trim();
    let leading = raw_value.len() - raw_value.trim_start().len();
    let value_start = decl.colon_span.end + leading as u32;
    let value_span = Span {
        start: value_start,
        end: value_start + trimmed_value.len() as u32,
    };
    let between = source
        .get(prop_span.end as usize..value_span.start as usize)
        .unwrap_or("");
    node.kind = NodeKind::Declaration {
        prop: prop_raw,
        prop_span,
        value: trimmed_value,
        value_span,
        between,
    };
}

fn fill_sass_variable_fields<'a>(
    source: &'a str,
    decl: &'a oxc_css_parser::ast::SassVariableDeclaration<'a>,
    node: &mut Node<'a>,
) {
    let prop_span = Span {
        start: decl.span.start,
        end: decl.colon_span.start,
    };
    let prop_raw = source
        .get(prop_span.start as usize..prop_span.end as usize)
        .unwrap_or("")
        .trim_end();
    let prop_span = Span {
        start: prop_span.start,
        end: prop_span.start + prop_raw.len() as u32,
    };
    let raw_value = source
        .get(decl.colon_span.end as usize..decl.span.end as usize)
        .unwrap_or("");
    let trimmed_value = raw_value.trim();
    let leading = raw_value.len() - raw_value.trim_start().len();
    let value_start = decl.colon_span.end + leading as u32;
    let value_span = Span {
        start: value_start,
        end: value_start + trimmed_value.len() as u32,
    };
    let between = source
        .get(prop_span.end as usize..value_span.start as usize)
        .unwrap_or("");
    node.kind = NodeKind::Declaration {
        prop: prop_raw,
        prop_span,
        value: trimmed_value,
        value_span,
        between,
    };
}

fn fill_postcss_var_fields<'a>(
    source: &'a str,
    decl: &'a oxc_css_parser::ast::PostcssSimpleVarDeclaration<'a>,
    node: &mut Node<'a>,
) {
    let prop_span = Span {
        start: decl.span.start,
        end: decl.colon_span.start,
    };
    let prop_raw = source
        .get(prop_span.start as usize..prop_span.end as usize)
        .unwrap_or("")
        .trim_end();
    let prop_span = Span {
        start: prop_span.start,
        end: prop_span.start + prop_raw.len() as u32,
    };
    let raw_value = source
        .get(decl.colon_span.end as usize..decl.span.end as usize)
        .unwrap_or("");
    let trimmed_value = raw_value.trim();
    let leading = raw_value.len() - raw_value.trim_start().len();
    let value_start = decl.colon_span.end + leading as u32;
    let value_span = Span {
        start: value_start,
        end: value_start + trimmed_value.len() as u32,
    };
    let between = source
        .get(prop_span.end as usize..value_span.start as usize)
        .unwrap_or("");
    node.kind = NodeKind::Declaration {
        prop: prop_raw,
        prop_span,
        value: trimmed_value,
        value_span,
        between,
    };
}

fn fill_less_variable_fields<'a>(
    source: &'a str,
    decl: &'a oxc_css_parser::ast::LessVariableDeclaration<'a>,
    node: &mut Node<'a>,
) {
    let node_start = node.start;
    let name_start = node_start.saturating_add(1);
    let colon = decl.colon_span;
    let name = source
        .get(name_start as usize..colon.start as usize)
        .unwrap_or("")
        .trim();
    let name_span = Span {
        start: name_start,
        end: name_start + name.len() as u32,
    };
    let raw_value = source
        .get(colon.end as usize..decl.span.end as usize)
        .unwrap_or("");
    let params = raw_value.trim();
    let leading = raw_value.len() - raw_value.trim_start().len();
    let params_start = colon.end + leading as u32;
    let params_span = Span {
        start: params_start,
        end: params_start + params.len() as u32,
    };
    let after_name = source
        .get(name_span.end as usize..params_span.start as usize)
        .unwrap_or("");
    node.kind = NodeKind::AtRule {
        name,
        name_span,
        params,
        params_span,
        after_name,
        has_block: false,
        is_variable: true,
        is_mixin: false,
        is_function: false,
    };
}

fn trim_segment(segment: &str) -> (&str, usize) {
    let trimmed = segment.trim();
    let lead = segment.len() - segment.trim_start().len();
    (trimmed, lead)
}

fn fill_at_rule_fields<'a>(source: &'a str, at_rule: &'a AtRule<'a>, node: &mut Node<'a>) {
    let name_span = at_rule.name.span;
    let name = source
        .get(name_span.start as usize..name_span.end as usize)
        .unwrap_or(at_rule.name.name);
    let (params, params_start, params_end, after_name, between) =
        if let Some(block) = &at_rule.block {
            let segment = source
                .get(name_span.end as usize..block.span.start as usize)
                .unwrap_or("");
            let (trimmed, lead) = trim_segment(segment);
            let params_start = name_span.end + lead as u32;
            let params_end = params_start + trimmed.len() as u32;
            let after = if trimmed.is_empty() {
                ""
            } else {
                source
                    .get(name_span.end as usize..params_start as usize)
                    .unwrap_or("")
            };
            let between = source
                .get(params_end as usize..block.span.start as usize)
                .unwrap_or("");
            (trimmed, params_start, params_end, after, between)
        } else {
            let semi = scan_semicolon(source, node.end, node.range.end + 1);
            let between_limit = semi.unwrap_or(node.end);
            let segment = source
                .get(name_span.end as usize..node.end as usize)
                .unwrap_or("");
            let (trimmed, lead) = trim_segment(segment);
            let params_start = name_span.end + lead as u32;
            let params_end = params_start + trimmed.len() as u32;
            let after = if trimmed.is_empty() {
                ""
            } else {
                source
                    .get(name_span.end as usize..params_start as usize)
                    .unwrap_or("")
            };
            let between = source
                .get(params_end as usize..between_limit as usize)
                .unwrap_or("");
            (trimmed, params_start, params_end, after, between)
        };
    node.kind = NodeKind::AtRule {
        name,
        name_span,
        params,
        params_span: Span {
            start: params_start,
            end: params_end,
        },
        after_name,
        has_block: at_rule.block.is_some(),
        is_variable: false,
        is_mixin: false,
        is_function: false,
    };
    node.block_between = between;
}

fn fill_unknown_sass_at_rule_fields<'a>(
    source: &'a str,
    rule: &'a oxc_css_parser::ast::UnknownSassAtRule<'a>,
    node: &mut Node<'a>,
) {
    let name_span = ident_span(&rule.name);
    let name = source
        .get(name_span.start as usize..name_span.end as usize)
        .unwrap_or("");
    let (params, params_start, params_end, after_name, between) = if let Some(block) = &rule.block {
        let segment = source
            .get(name_span.end as usize..block.span.start as usize)
            .unwrap_or("");
        let (trimmed, lead) = trim_segment(segment);
        let params_start = name_span.end + lead as u32;
        let params_end = params_start + trimmed.len() as u32;
        let after = if trimmed.is_empty() {
            ""
        } else {
            source
                .get(name_span.end as usize..params_start as usize)
                .unwrap_or("")
        };
        let between = source
            .get(params_end as usize..block.span.start as usize)
            .unwrap_or("");
        (trimmed, params_start, params_end, after, between)
    } else {
        let semi = scan_semicolon(source, node.end, node.range.end + 1);
        let between_limit = semi.unwrap_or(node.end);
        let segment = source
            .get(name_span.end as usize..node.end as usize)
            .unwrap_or("");
        let (trimmed, lead) = trim_segment(segment);
        let params_start = name_span.end + lead as u32;
        let params_end = params_start + trimmed.len() as u32;
        let after = if trimmed.is_empty() {
            ""
        } else {
            source
                .get(name_span.end as usize..params_start as usize)
                .unwrap_or("")
        };
        let between = source
            .get(params_end as usize..between_limit as usize)
            .unwrap_or("");
        (trimmed, params_start, params_end, after, between)
    };
    node.kind = NodeKind::AtRule {
        name,
        name_span,
        params,
        params_span: Span {
            start: params_start,
            end: params_end,
        },
        after_name,
        has_block: rule.block.is_some(),
        is_variable: false,
        is_mixin: false,
        is_function: false,
    };
    node.block_between = between;
}

fn classify_statement<'a>(source: &'a str, statement: &'a Statement<'a>) -> NodeKind<'a> {
    match statement {
        Statement::Declaration(_)
        | Statement::SassVariableDeclaration(_)
        | Statement::PostcssSimpleVarDeclaration(_) => NodeKind::Declaration {
            prop: "",
            prop_span: Span { start: 0, end: 0 },
            value: "",
            value_span: Span { start: 0, end: 0 },
            between: "",
        },
        Statement::AtRule(at_rule) => NodeKind::AtRule {
            name: source
                .get(at_rule.name.span.start as usize..at_rule.name.span.end as usize)
                .unwrap_or(at_rule.name.name),
            name_span: at_rule.name.span,
            params: "",
            params_span: Span {
                start: at_rule.name.span.end,
                end: at_rule.name.span.end,
            },
            after_name: "",
            has_block: at_rule.block.is_some(),
            is_variable: false,
            is_mixin: false,
            is_function: false,
        },
        Statement::UnknownSassAtRule(rule) => {
            let name_span = ident_span(&rule.name);
            let name = source
                .get(name_span.start as usize..name_span.end as usize)
                .unwrap_or("");
            NodeKind::AtRule {
                name,
                name_span,
                params: "",
                params_span: Span {
                    start: name_span.end,
                    end: name_span.end,
                },
                after_name: "",
                has_block: rule.block.is_some(),
                is_variable: false,
                is_mixin: false,
                is_function: false,
            }
        }
        Statement::LessVariableDeclaration(_) => NodeKind::AtRule {
            name: "",
            name_span: Span { start: 0, end: 0 },
            params: "",
            params_span: Span { start: 0, end: 0 },
            after_name: "",
            has_block: false,
            is_variable: true,
            is_mixin: false,
            is_function: false,
        },
        Statement::LessMixinCall(_) => NodeKind::AtRule {
            name: "mixin",
            name_span: Span { start: 0, end: 0 },
            params: "",
            params_span: Span { start: 0, end: 0 },
            after_name: "",
            has_block: false,
            is_variable: false,
            is_mixin: true,
            is_function: false,
        },
        Statement::QualifiedRule(rule) => NodeKind::Rule {
            selector: source
                .get(rule.selector.span.start as usize..rule.selector.span.end as usize)
                .unwrap_or("")
                .trim(),
            selector_span: rule.selector.span,
        },
        Statement::UnknownQualifiedRule(rule) => NodeKind::Rule {
            selector: source
                .get(rule.prelude.span.start as usize..rule.prelude.span.end as usize)
                .unwrap_or("")
                .trim(),
            selector_span: rule.prelude.span,
        },
        Statement::KeyframeBlock(block) => NodeKind::Rule {
            selector: source
                .get(block.span.start as usize..block.block.span.start as usize)
                .unwrap_or("")
                .trim(),
            selector_span: Span {
                start: block.span.start,
                end: block.block.span.start,
            },
        },
        Statement::LessConditionalQualifiedRule(rule) => NodeKind::Rule {
            selector: source
                .get(rule.selector.span.start as usize..rule.selector.span.end as usize)
                .unwrap_or("")
                .trim(),
            selector_span: rule.selector.span,
        },
        Statement::LessMixinDefinition(mixin) => NodeKind::Rule {
            selector: source
                .get(mixin.span.start as usize..mixin.block.span.start as usize)
                .unwrap_or("")
                .trim(),
            selector_span: Span {
                start: mixin.span.start,
                end: mixin.block.span.start,
            },
        },
        _ => NodeKind::Other,
    }
}

fn push_sass_if<'a>(
    nodes: &mut Vec<Node<'a>>,
    source: &'a str,
    comments: &'a [Comment<'a>],
    parent_id: usize,
    sass_if: &'a SassIfAtRule<'a>,
    child_ids: &mut Vec<usize>,
) {
    let chain_start = sass_if.span.start;
    let if_block = &sass_if.if_clause.block;
    let condition_start = sass_if
        .if_clause
        .condition
        .span()
        .start
        .min(if_block.span.start);
    let name_span = Span {
        start: chain_start.saturating_add(1),
        end: chain_start.saturating_add(3),
    };
    let if_id = push_sass_branch(
        nodes,
        source,
        comments,
        parent_id,
        chain_start,
        name_span,
        "if",
        condition_start,
        if_block,
    );
    child_ids.push(if_id);

    let mut prev_end = if_block.span.end;
    for clause in sass_if.else_if_clauses {
        let block = &clause.block;
        let cond_start = clause.condition.span().start.min(block.span.start);
        let else_start = find_else_start(source, prev_end, cond_start).unwrap_or(prev_end);
        let name_span = Span {
            start: else_start.saturating_add(1),
            end: else_start.saturating_add(5),
        };
        let id = push_sass_branch(
            nodes,
            source,
            comments,
            parent_id,
            else_start,
            name_span,
            "else",
            name_span.end,
            block,
        );
        child_ids.push(id);
        prev_end = block.span.end;
    }
    if let Some(block) = &sass_if.else_clause {
        let else_start = find_else_start(source, prev_end, block.span.start).unwrap_or(prev_end);
        let name_span = Span {
            start: else_start.saturating_add(1),
            end: else_start.saturating_add(5),
        };
        let id = push_sass_branch(
            nodes,
            source,
            comments,
            parent_id,
            else_start,
            name_span,
            "else",
            name_span.end,
            block,
        );
        child_ids.push(id);
    }
}

fn find_else_start(source: &str, from: u32, before: u32) -> Option<u32> {
    let slice = source.get(from as usize..before as usize)?;
    slice.rfind("@else").map(|offset| from + offset as u32)
}

#[allow(clippy::too_many_arguments)]
fn push_sass_branch<'a>(
    nodes: &mut Vec<Node<'a>>,
    source: &'a str,
    comments: &'a [Comment<'a>],
    parent_id: usize,
    node_start: u32,
    name_span: Span,
    name: &'a str,
    params_anchor: u32,
    block: &'a oxc_css_parser::ast::SimpleBlock<'a>,
) -> usize {
    let block_start = block.span.start;
    let segment = source
        .get(params_anchor as usize..block_start as usize)
        .unwrap_or("");
    let trimmed = segment.trim();
    let (params_start, params_end, after_name, between) = if trimmed.is_empty() {
        let after = "";
        let between = source
            .get(name_span.end as usize..block.span.start as usize)
            .unwrap_or("");
        (params_anchor, params_anchor, after, between)
    } else {
        let lead = segment.len() - segment.trim_start().len();
        let params_start = params_anchor + lead as u32;
        let params_end = params_start + trimmed.len() as u32;
        let after = source
            .get(name_span.end as usize..params_start as usize)
            .unwrap_or("");
        let between = source
            .get(params_end as usize..block.span.start as usize)
            .unwrap_or("");
        (params_start, params_end, after, between)
    };
    let text_end = block.span.end;
    let text = source
        .get(node_start as usize..text_end as usize)
        .unwrap_or("");
    let before_start = scan_back_whitespace(source, node_start, 0);
    let before = source
        .get(before_start as usize..node_start as usize)
        .unwrap_or("");
    let id = nodes.len();
    nodes.push(Node {
        kind: NodeKind::AtRule {
            name,
            name_span,
            params: trimmed,
            params_span: Span {
                start: params_start,
                end: params_end,
            },
            after_name,
            has_block: true,
            is_variable: false,
            is_mixin: false,
            is_function: false,
        },
        text,
        start: node_start,
        end: text_end,
        range: Span {
            start: node_start,
            end: text_end,
        },
        before,
        before_start,
        parent: Some(parent_id),
        children: Vec::new(),
        block_between: between,
        open_brace: Some(block.span.start),
        close_brace: Some(block.span.end.saturating_sub(1)),
        inner_start: block.span.start + 1,
        inner_end: block.span.end.saturating_sub(1),
        after: "",
        has_semicolon: false,
        semicolon_node: false,
        original_semicolon: false,
        is_empty_block: block.statements.is_empty(),
    });
    build_container(
        nodes,
        source,
        comments,
        id,
        block.statements,
        block.span.start + 1,
        block.span.end.saturating_sub(1),
    );
    id
}
