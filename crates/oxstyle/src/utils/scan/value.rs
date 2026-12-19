//! Value tokenizer and value-level scanners (functions, URLs, units, ratios, font families).

use super::{skip::*, unsorted::*};
use crate::utils::{
    decl_value_span,
    text::{skip_comment, skip_quoted},
};
use oxc_css_parser::{Span, ast::Declaration};

/// Lexical category assigned by [`tokenize_value`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueTokenKind {
    /// Identifier-like text, including names starting with `$` or `@`.
    Ident,
    /// Number without a unit or percent sign.
    Number,
    /// Number immediately followed by `%`.
    Percentage,
    /// Number immediately followed by an identifier-like unit.
    Dimension {
        /// Byte length of the numeric prefix, including any sign and exponent.
        num_len: usize,
    },
    /// Quoted string, including its opening quote and closing quote if present.
    String,
    /// Function name plus the opening `(`, not its arguments.
    Function,
    /// A `,` separator.
    Comma,
    /// A `/` outside a block comment or string.
    Slash,
    /// A `:` separator.
    Colon,
    /// A closing `)`.
    CloseParen,
    /// One otherwise unclassified character, such as a standalone `(`.
    Other,
}

/// A token borrowed from a raw declaration value or other CSS fragment.
#[derive(Debug, Clone, Copy)]
pub struct ValueToken<'a> {
    /// Lexical category of the token.
    pub kind: ValueTokenKind,
    /// Exact source text covered by `span`, without unescaping or normalization.
    pub raw: &'a str,
    /// Byte range of `raw` in the full source.
    pub span: Span,
}

/// Tokenizes the supplied value span in source order, skipping ASCII whitespace
/// and block comments. Function arguments are separate tokens in the same list.
///
/// The end is clamped to `source.len()`; an empty or reversed range yields no
/// tokens. Use UTF-8 character boundaries for the effective range.
///
/// ```ignore
/// use oxc_css_parser::Span;
/// use oxstyle::utils::scan::tokenize_value;
///
/// let source = "x: var(--x)";
/// let tokens = tokenize_value(source, Span { start: 3, end: 11 });
/// let raw: Vec<_> = tokens.iter().map(|token| token.raw).collect();
/// assert_eq!(raw, ["var(", "--x", ")"]);
/// assert_eq!(tokens[0].span.start, 3);
/// ```
pub fn tokenize_value<'a>(source: &'a str, span: Span) -> Vec<ValueToken<'a>> {
    value_tokens(source, span).collect()
}

/// A streaming tokenizer over a value span, yielding [`ValueToken`]s without
/// building an intermediate `Vec`.
#[derive(Debug, Clone)]
pub struct ValueTokens<'a> {
    source: &'a str,
    bytes: &'a [u8],
    slice: &'a [u8],
    i: usize,
    end_idx: usize,
}

/// Lazily tokenizes `span` in `source` in source order, skipping ASCII whitespace
/// and block comments. The end is clamped to `source.len()`; an empty or reversed
/// range yields no tokens.
///
/// This is the allocation-free counterpart of [`tokenize_value`].
#[must_use]
pub fn value_tokens<'a>(source: &'a str, span: Span) -> ValueTokens<'a> {
    let bytes = source.as_bytes();
    let end_idx = (span.end as usize).min(bytes.len());
    ValueTokens {
        source,
        bytes,
        slice: &bytes[..end_idx],
        i: span.start as usize,
        end_idx,
    }
}

impl<'a> Iterator for ValueTokens<'a> {
    type Item = ValueToken<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let bytes = self.bytes;
        let end_idx = self.end_idx;
        while self.i < end_idx {
            let i = self.i;
            let b = bytes[i];
            if b.is_ascii_whitespace() {
                self.i = i + 1;
                continue;
            }
            if b == b'/' && i + 1 < end_idx && bytes[i + 1] == b'*' {
                self.i = skip_comment(self.slice, i);
                continue;
            }
            if b == b'"' || b == b'\'' {
                let tok_start = i;
                let end = skip_quoted(self.slice, i);
                self.i = end;
                return Some(ValueToken {
                    kind: ValueTokenKind::String,
                    raw: &self.source[tok_start..end],
                    span: Span {
                        start: tok_start as u32,
                        end: end as u32,
                    },
                });
            }
            if let Some(kind) = match b {
                b',' => Some(ValueTokenKind::Comma),
                b'/' => Some(ValueTokenKind::Slash),
                b':' => Some(ValueTokenKind::Colon),
                b')' => Some(ValueTokenKind::CloseParen),
                _ => None,
            } {
                self.i = i + 1;
                return Some(ValueToken {
                    kind,
                    raw: &self.source[i..i + 1],
                    span: Span {
                        start: i as u32,
                        end: (i + 1) as u32,
                    },
                });
            }
            if is_number_start(bytes, i, end_idx) {
                let tok_start = i;
                let mut i = i;
                if bytes[i] == b'+' || bytes[i] == b'-' {
                    i += 1;
                }
                while i < end_idx && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i < end_idx
                    && bytes[i] == b'.'
                    && i + 1 < end_idx
                    && bytes[i + 1].is_ascii_digit()
                {
                    i += 1;
                    while i < end_idx && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                if i < end_idx && (bytes[i] == b'e' || bytes[i] == b'E') {
                    let mut exp_i = i + 1;
                    if exp_i < end_idx && (bytes[exp_i] == b'+' || bytes[exp_i] == b'-') {
                        exp_i += 1;
                    }
                    if exp_i < end_idx && bytes[exp_i].is_ascii_digit() {
                        i = exp_i;
                        while i < end_idx && bytes[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                }
                let num_end = i;
                let num_len = num_end - tok_start;
                let kind = if i < end_idx && bytes[i] == b'%' {
                    i += 1;
                    ValueTokenKind::Percentage
                } else if i < end_idx && starts_dimension_unit(bytes, i, end_idx) {
                    while i < end_idx && is_ident_char_byte(bytes[i]) {
                        i += 1;
                    }
                    ValueTokenKind::Dimension { num_len }
                } else {
                    ValueTokenKind::Number
                };
                self.i = i;
                return Some(ValueToken {
                    kind,
                    raw: &self.source[tok_start..i],
                    span: Span {
                        start: tok_start as u32,
                        end: i as u32,
                    },
                });
            }
            if is_ident_start_byte(b) || b == b'-' || b == b'$' || b == b'@' {
                let tok_start = i;
                let mut i = i + 1;
                while i < end_idx && is_ident_char_byte(bytes[i]) {
                    i += 1;
                }
                let kind = if i < end_idx && bytes[i] == b'(' {
                    i += 1;
                    ValueTokenKind::Function
                } else {
                    ValueTokenKind::Ident
                };
                self.i = i;
                return Some(ValueToken {
                    kind,
                    raw: &self.source[tok_start..i],
                    span: Span {
                        start: tok_start as u32,
                        end: i as u32,
                    },
                });
            }
            let ch_len = self.source[i..end_idx]
                .chars()
                .next()
                .map(|c| c.len_utf8())
                .unwrap_or(1);
            self.i = i + ch_len;
            return Some(ValueToken {
                kind: ValueTokenKind::Other,
                raw: &self.source[i..i + ch_len],
                span: Span {
                    start: i as u32,
                    end: (i + ch_len) as u32,
                },
            });
        }
        None
    }
}

const VALUE_TOKEN_INLINE_CAPACITY: usize = 32;

const EMPTY_VALUE_TOKEN: ValueToken<'static> = ValueToken {
    kind: ValueTokenKind::Other,
    raw: "",
    span: Span { start: 0, end: 0 },
};

/// Whether a number followed by this byte starts a CSS dimension token: a name-start
/// byte, an escape, `--`, or `-` followed by a name-start byte.
const fn starts_dimension_unit(bytes: &[u8], i: usize, end: usize) -> bool {
    if i >= end {
        return false;
    }
    let b = bytes[i];
    if b == b'-' {
        if i + 1 >= end {
            return false;
        }
        let next = bytes[i + 1];
        return next == b'-' || next == b'\\' || is_ident_start_byte(next);
    }
    b == b'\\' || is_ident_start_byte(b)
}

/// A small inline buffer for collected [`ValueToken`]s. Values with at most
/// [`Self::INLINE_CAPACITY`] tokens avoid a heap allocation; longer token lists
/// spill into a `Vec`.
pub struct ValueTokenBuffer<'a> {
    inline: [ValueToken<'a>; VALUE_TOKEN_INLINE_CAPACITY],
    len: usize,
    spill: Vec<ValueToken<'a>>,
}

impl<'a> ValueTokenBuffer<'a> {
    /// Number of tokens stored inline on the stack before spilling.
    pub const INLINE_CAPACITY: usize = VALUE_TOKEN_INLINE_CAPACITY;

    /// Creates an empty buffer.
    #[must_use]
    pub fn new() -> Self {
        Self {
            inline: [EMPTY_VALUE_TOKEN; VALUE_TOKEN_INLINE_CAPACITY],
            len: 0,
            spill: Vec::new(),
        }
    }

    /// Replaces the buffer contents with `tokens`.
    pub fn fill(&mut self, tokens: impl Iterator<Item = ValueToken<'a>>) {
        self.len = 0;
        self.spill.clear();
        for token in tokens {
            if !self.spill.is_empty() {
                self.spill.push(token);
            } else if self.len < Self::INLINE_CAPACITY {
                self.inline[self.len] = token;
                self.len += 1;
            } else {
                self.spill.extend_from_slice(&self.inline[..self.len]);
                self.spill.push(token);
                self.len = 0;
            }
        }
    }

    /// Returns the collected tokens as a slice.
    #[must_use]
    pub fn as_slice(&self) -> &[ValueToken<'a>] {
        if self.spill.is_empty() {
            &self.inline[..self.len]
        } else {
            &self.spill
        }
    }
}

pub(super) fn is_number_start(bytes: &[u8], i: usize, end: usize) -> bool {
    let b = bytes[i];
    if b.is_ascii_digit() {
        return true;
    }
    if b == b'.' && i + 1 < end && bytes[i + 1].is_ascii_digit() {
        return true;
    }
    if (b == b'+' || b == b'-') && i + 1 < end {
        let next = bytes[i + 1];
        if next.is_ascii_digit() {
            return true;
        }
        if next == b'.' && i + 2 < end && bytes[i + 2].is_ascii_digit() {
            return true;
        }
    }
    false
}

/// Parsed top-level or function-argument CSS value node.
#[derive(Debug, Clone)]
pub enum ValNode<'a> {
    /// Identifier, keyword, number, or quoted string token.
    Word {
        /// Token text slice.
        value: &'a str,
        /// Byte offset of `value` relative to the `base_offset` passed to [`parse_value_nodes`].
        offset: usize,
    },
    /// Punctuation separator token (`,`, `/`, or `:`).
    Div {
        /// Separator slice.
        value: &'a str,
    },
    /// Function call node (`name(...)`) or parenthesized group (`(...)` with empty `name`).
    Function {
        /// Function name slice (empty for bare parenthesized groups).
        name: &'a str,
        /// Parsed nodes inside the parentheses, including [`ValNode::Div`] separators.
        args: Vec<ValNode<'a>>,
    },
}

impl ValNode<'_> {
    /// Returns `true` if this node is a comma separator (`,`).
    #[inline]
    #[must_use]
    pub fn is_comma(&self) -> bool {
        matches!(self, Self::Div { value: "," })
    }

    /// Returns `true` if this node is a `--*` dashed identifier word.
    #[inline]
    #[must_use]
    pub fn is_dashed_ident(&self) -> bool {
        matches!(self, Self::Word { value, .. } if value.starts_with("--"))
    }
}

/// Parses a CSS value string into [`ValNode`] items (words, separators, and function calls).
#[must_use]
pub fn parse_value_nodes<'a>(s: &'a str, base_offset: usize) -> Vec<ValNode<'a>> {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut nodes = Vec::new();
    let mut i = 0;

    while i < len {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i = skip_comment(bytes, i);
            continue;
        }
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'\'' || bytes[i] == b'"' {
            let start = i;
            i = skip_quoted(bytes, i);
            nodes.push(ValNode::Word {
                value: &s[start..i],
                offset: base_offset + start,
            });
            continue;
        }
        if matches!(bytes[i], b',' | b'/' | b':') {
            nodes.push(ValNode::Div {
                value: &s[i..i + 1],
            });
            i += 1;
            continue;
        }
        if bytes[i] == b'(' {
            let close = skip_parens(s, i);
            let inner_end = if close > i + 1 && bytes[close - 1] == b')' {
                close - 1
            } else {
                close
            };
            let args = parse_value_nodes(&s[i + 1..inner_end], base_offset + i + 1);
            nodes.push(ValNode::Function { name: "", args });
            i = close;
            continue;
        }

        let word_start = i;
        while i < len {
            if bytes[i] == b'\\' {
                i = skip_escape(s, i);
                continue;
            }
            if bytes[i].is_ascii_whitespace()
                || matches!(bytes[i], b',' | b'/' | b':' | b'(' | b')' | b'\'' | b'"')
                || (i + 1 < len && bytes[i] == b'/' && matches!(bytes[i + 1], b'*' | b'/'))
            {
                break;
            }
            i += 1;
        }
        let word = &s[word_start..i];
        if i < len && bytes[i] == b'(' {
            let close = skip_parens(s, i);
            let inner_end = if close > i + 1 && bytes[close - 1] == b')' {
                close - 1
            } else {
                close
            };
            let args = parse_value_nodes(&s[i + 1..inner_end], base_offset + i + 1);
            nodes.push(ValNode::Function { name: word, args });
            i = close;
        } else if !word.is_empty() {
            nodes.push(ValNode::Word {
                value: word,
                offset: base_offset + word_start,
            });
        } else if i < len {
            i += 1;
        }
    }

    nodes
}

/// One node or function-boundary event emitted by [`walk_declaration_value_nodes`].
#[derive(Debug)]
pub enum ValueNodeEvent<'a> {
    /// A word node with byte offsets `start..end` in the declaration value slice.
    Word {
        /// Start byte offset of the word.
        start: usize,
        /// End byte offset of the word.
        end: usize,
    },
    /// A function node before its children are visited. Returning `false` from
    /// the visitor skips its whole subtree.
    FunctionStart {
        /// Function name slice, empty for unnamed parenthesized groups.
        name: &'a str,
    },
    /// A function node after its children have been visited.
    FunctionEnd {
        /// Function name slice, empty for unnamed parenthesized groups.
        name: &'a str,
        /// Start byte offset of the full function expression.
        full_start: usize,
        /// End byte offset of the full function expression.
        full_end: usize,
    },
}

/// Walks the declaration value node stream in `postcss-value-parser` pre-order
/// without allocating a node tree.
///
/// The visitor returns whether to descend into a function on
/// [`ValueNodeEvent::FunctionStart`]; the return value is ignored for other
/// events. `FunctionEnd` is only emitted for functions that were descended into.
pub fn walk_declaration_value_nodes<'a>(
    s: &'a str,
    mut visit: impl FnMut(ValueNodeEvent<'a>) -> bool,
) {
    let bytes = s.as_bytes();
    walk_declaration_value_slice(s, bytes, 0, bytes.len(), false, true, &mut visit);
}

fn walk_declaration_value_slice<'a>(
    s: &'a str,
    bytes: &[u8],
    mut i: usize,
    limit: usize,
    stop_at_close_paren: bool,
    enabled: bool,
    visit: &mut impl FnMut(ValueNodeEvent<'a>) -> bool,
) -> usize {
    while i < limit {
        let b = bytes[i];
        if stop_at_close_paren && b == b')' {
            return i + 1;
        }
        if b.is_ascii_whitespace() || matches!(b, b',' | b'/' | b':') {
            if b == b'/' && i + 1 < limit && bytes[i + 1] == b'*' {
                i = skip_comment(&bytes[..limit], i);
                continue;
            }
            if b == b'/' && i + 1 < limit && bytes[i + 1] == b'/' {
                i += 2;
                while i < limit && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            i += 1;
            continue;
        }
        if b == b'\'' || b == b'"' {
            i = skip_quoted(&bytes[..limit], i);
            continue;
        }
        if b == b'(' {
            let full_start = i;
            let descend = enabled && visit(ValueNodeEvent::FunctionStart { name: "" });
            let next_i = walk_declaration_value_slice(s, bytes, i + 1, limit, true, descend, visit);
            if descend {
                visit(ValueNodeEvent::FunctionEnd {
                    name: "",
                    full_start,
                    full_end: next_i,
                });
            }
            i = next_i;
            continue;
        }

        let word_start = i;
        while i < limit {
            let c = bytes[i];
            if c == b'\\' {
                i = skip_escape_bounded(s, i, limit);
                continue;
            }
            if (c == b'#' || c == b'@') && i + 1 < limit && bytes[i + 1] == b'{' {
                i += 2;
                let mut depth = 1usize;
                while i < limit && depth > 0 {
                    match bytes[i] {
                        b'{' => depth += 1,
                        b'}' => depth -= 1,
                        b'\\' => {
                            i = skip_escape_bounded(s, i, limit);
                            continue;
                        }
                        _ => {}
                    }
                    i += 1;
                }
                continue;
            }
            if c.is_ascii_whitespace()
                || matches!(c, b',' | b'/' | b':' | b'(' | b')' | b'\'' | b'"')
            {
                break;
            }
            i += 1;
        }
        let word_end = i;
        if i < limit && bytes[i] == b'(' {
            let func_name = &s[word_start..word_end];
            let is_url = func_name.len() >= 3
                && func_name.as_bytes()[func_name.len() - 3..].eq_ignore_ascii_case(b"url");
            let descend = enabled && visit(ValueNodeEvent::FunctionStart { name: func_name });
            let next_i = if is_url {
                let (child, next_i) = scan_url_value_args(s, bytes, i + 1, limit);
                if descend && let Some((start, end)) = child {
                    visit(ValueNodeEvent::Word { start, end });
                }
                next_i
            } else {
                walk_declaration_value_slice(s, bytes, i + 1, limit, true, descend, visit)
            };
            if descend {
                visit(ValueNodeEvent::FunctionEnd {
                    name: func_name,
                    full_start: word_start,
                    full_end: next_i,
                });
            }
            i = next_i;
        } else if word_end > word_start {
            if enabled {
                visit(ValueNodeEvent::Word {
                    start: word_start,
                    end: word_end,
                });
            }
        } else {
            i += 1;
        }
    }
    i
}

fn scan_url_value_args(
    s: &str,
    bytes: &[u8],
    mut i: usize,
    limit: usize,
) -> (Option<(usize, usize)>, usize) {
    while i < limit && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i < limit && (bytes[i] == b'\'' || bytes[i] == b'"') {
        i = skip_quoted(&bytes[..limit], i);
        while i < limit && bytes[i] != b')' {
            i += 1;
        }
        let end = if i < limit && bytes[i] == b')' {
            i + 1
        } else {
            i
        };
        return (None, end);
    }
    let arg_start = i;
    while i < limit && bytes[i] != b')' {
        if bytes[i] == b'\\' {
            i = skip_escape_bounded(s, i, limit);
            continue;
        }
        i += 1;
    }
    let mut arg_end = i;
    while arg_end > arg_start && bytes[arg_end - 1].is_ascii_whitespace() {
        arg_end -= 1;
    }
    let next_i = if i < limit && bytes[i] == b')' {
        i + 1
    } else {
        i
    };
    let child = (arg_end > arg_start).then_some((arg_start, arg_end));
    (child, next_i)
}

/// Calls `f(arg_start, arg_end)` for every `url(...)` function argument in `raw`,
/// skipping top-level comments and string literals and ignoring hyphenated names
/// such as `some-url(...)`.
pub fn for_each_declaration_url_argument(raw: &str, mut f: impl FnMut(usize, usize)) {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        match bytes[i] {
            b'\\' => {
                i = skip_escape(raw, i);
            }
            b'"' | b'\'' => {
                i = skip_quoted(bytes, i);
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i = skip_comment(bytes, i);
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b if b.is_ascii_alphabetic() || matches!(b, b'_' | b'-') || b >= 0x80 => {
                let start = i;
                while i < len
                    && (bytes[i].is_ascii_alphanumeric()
                        || matches!(bytes[i], b'_' | b'-')
                        || bytes[i] >= 0x80)
                {
                    i += 1;
                }
                if raw[start..i].eq_ignore_ascii_case("url") && i < len && bytes[i] == b'(' {
                    let arg_start = i + 1;
                    let mut j = arg_start;
                    let mut depth = 1usize;
                    while j < len {
                        match bytes[j] {
                            b'\\' => j = skip_escape(raw, j),
                            b'"' | b'\'' => j = skip_quoted(bytes, j),
                            b'(' => {
                                depth += 1;
                                j += 1;
                            }
                            b')' => {
                                depth -= 1;
                                if depth == 0 {
                                    f(arg_start, j);
                                    j += 1;
                                    break;
                                }
                                j += 1;
                            }
                            _ => j += 1,
                        }
                    }
                    i = j;
                }
            }
            _ => {
                i += 1;
            }
        }
    }
}

/// Calls `f(scheme, arg_span)` for every standard-syntax `url(...)` argument in `decl_raw`
/// that has an explicit URL scheme (`data:` or `<scheme>://`).
pub fn for_each_declaration_url_scheme(
    decl_raw: &str,
    decl_start: u32,
    mut f: impl FnMut(&str, Span),
) {
    for_each_declaration_url_argument(decl_raw, |start, end| {
        let trimmed = decl_raw[start..end].trim();
        if !crate::utils::syntax::is_standard_syntax_url(trimmed) {
            return;
        }
        let unquoted = trimmed.trim_matches(['\'', '"']);
        let Some(scheme) = crate::utils::syntax::get_scheme_from_url(unquoted) else {
            return;
        };
        let span = Span {
            start: decl_start + start as u32,
            end: decl_start + end as u32,
        };
        f(&scheme, span);
    });
}

/// Calls `f(function_name, name_span)` for every standard-syntax function call in `decl`'s value.
pub fn for_each_declaration_function<'a>(
    source: &'a str,
    decl: &Declaration<'_>,
    mut f: impl FnMut(&'a str, Span),
) {
    let Some(value_span) = decl_value_span(source, decl) else {
        return;
    };
    if !source[value_span.start as usize..value_span.end as usize].contains('(') {
        return;
    }
    for token in value_tokens(source, value_span) {
        if token.kind != ValueTokenKind::Function {
            continue;
        }
        let name = token.raw.strip_suffix('(').unwrap_or(token.raw);
        if name.is_empty()
            || name.starts_with("#{")
            || name.starts_with("${")
            || name.starts_with('`')
        {
            continue;
        }
        let span = Span {
            start: token.span.start,
            end: token.span.start + name.len() as u32,
        };
        f(name, span);
    }
}

/// Calls `f(unit, unit_span)` for every standard dimension or percentage token in `tokens`,
/// skipping `url(...)` and any function matching `ignore_functions`.
pub fn for_each_value_token_unit<'a>(
    mut tokens: ValueTokens<'a>,
    ignore_functions: &[crate::utils::OptionMatcher],
    extend_closing_delims: bool,
    mut f: impl FnMut(&'a str, Span),
) {
    let mut depth = 0usize;
    let mut skip_from: Option<usize> = None;

    while let Some(token) = tokens.next() {
        match token.kind {
            ValueTokenKind::Function => {
                depth += 1;
                if skip_from.is_none() {
                    let raw_name = token.raw.strip_suffix('(').unwrap_or(token.raw);
                    let skip = raw_name.eq_ignore_ascii_case("url")
                        || (!ignore_functions.is_empty()
                            && crate::utils::options_matches(
                                ignore_functions,
                                &raw_name.to_ascii_lowercase(),
                            ));
                    if skip {
                        skip_from = Some(depth);
                    }
                }
            }
            ValueTokenKind::CloseParen => {
                depth = depth.saturating_sub(1);
                if skip_from.is_some_and(|from| depth < from) {
                    skip_from = None;
                }
            }
            _ if token.raw == "(" => {
                depth += 1;
            }
            _ if skip_from.is_some() => {}
            ValueTokenKind::Dimension { num_len } => {
                if !crate::utils::is_standard_syntax_value(token.raw) {
                    continue;
                }
                let mut end = token.span.end;
                if extend_closing_delims {
                    for next in tokens.clone() {
                        if next.span.start != end || !matches!(next.raw, "}" | "]") {
                            break;
                        }
                        end = next.span.end;
                    }
                }
                f(
                    &token.raw[num_len..],
                    Span {
                        start: token.span.start + num_len as u32,
                        end,
                    },
                );
            }
            ValueTokenKind::Percentage => {
                if !crate::utils::is_standard_syntax_value(token.raw) {
                    continue;
                }
                f(
                    "%",
                    Span {
                        start: token.span.end - 1,
                        end: token.span.end,
                    },
                );
            }
            _ => {}
        }
    }
}

/// Strips a trailing IE CSS hack suffix (`\0`, `\9`, etc.) from a unit slice.
#[inline]
#[must_use]
pub(super) fn strip_hack_unit(unit: &str) -> &str {
    if let Some(backslash_pos) = unit.rfind('\\') {
        let suffix = &unit[backslash_pos + 1..];
        if !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) {
            return &unit[..backslash_pos];
        }
    }
    unit
}

/// Extends a dimension token span across a trailing IE CSS hack suffix (`\0`, `\9`, etc.).
#[inline]
#[must_use]
pub(super) fn extend_hack_span(source: &str, max_end: u32, span: Span) -> Span {
    let bytes = source.as_bytes();
    let end = span.end as usize;
    let limit = max_end as usize;
    if end + 1 < limit && bytes[end] == b'\\' && bytes[end + 1].is_ascii_digit() {
        let mut new_end = end + 2;
        while new_end < limit && bytes[new_end].is_ascii_digit() {
            new_end += 1;
        }
        return Span {
            start: span.start,
            end: new_end as u32,
        };
    }
    span
}

/// Calls `f(prop_name, configured_units, unit, token_span)` for every standard dimension or
/// percentage token in `decl` when `decl`'s property matches an entry in `entries`.
pub fn for_each_declaration_property_unit<'a>(
    source: &'a str,
    decl: &'a Declaration<'a>,
    entries: &'a [(crate::utils::OptionMatcher, Vec<String>)],
    ignore_inside_function: bool,
    mut f: impl FnMut(&'a str, &'a [String], &'a str, Span),
) {
    let Some(prop) = crate::utils::ident_name(&decl.name) else {
        return;
    };
    let Some(units) = entries
        .iter()
        .find_map(|(matcher, units)| matcher.is_match(prop).then_some(units.as_slice()))
    else {
        return;
    };
    let Some(value_span) = decl_value_span(source, decl) else {
        return;
    };
    let mut depth = 0usize;
    let mut skip_from: Option<usize> = None;

    for token in value_tokens(source, value_span) {
        match token.kind {
            ValueTokenKind::Function => {
                depth += 1;
                if skip_from.is_none() {
                    let name = token.raw.strip_suffix('(').unwrap_or(token.raw);
                    if name.eq_ignore_ascii_case("url") || ignore_inside_function {
                        skip_from = Some(depth);
                    }
                }
            }
            _ if token.raw == "(" => {
                depth += 1;
                if skip_from.is_none() && ignore_inside_function {
                    skip_from = Some(depth);
                }
            }
            ValueTokenKind::CloseParen => {
                depth = depth.saturating_sub(1);
                if skip_from.is_some_and(|from| depth < from) {
                    skip_from = None;
                }
            }
            _ if skip_from.is_some() => {}
            ValueTokenKind::Dimension { num_len } => {
                let span = extend_hack_span(source, value_span.end, token.span);
                let raw = &source[span.start as usize..span.end as usize];
                if !crate::utils::is_standard_syntax_value(raw) {
                    continue;
                }
                let unit = strip_hack_unit(&raw[num_len..]);
                if !unit.is_empty() {
                    f(prop, units, unit, span);
                }
            }
            ValueTokenKind::Percentage => {
                f(prop, units, "%", token.span);
            }
            _ => {}
        }
    }
}

/// Scans `source[start..end]` and calls `f(fn_start, fn_end, fn_name)` for each
/// function call `<ident>(` starting on a clean word boundary outside comments
/// and strings.
pub fn for_each_function_call_in_range<'a>(
    source: &'a str,
    start: usize,
    end: usize,
    mut f: impl FnMut(usize, usize, &'a str),
) {
    let end = end.min(source.len());
    if start >= end {
        return;
    }
    let bytes = source.as_bytes();
    let mut i = start;
    while i < end {
        let b = bytes[i];
        if b == b'\\' {
            i = (i + 2).min(end);
            continue;
        }
        if let Some(next) = skip_comment_or_string_bounded(bytes, i, start, end) {
            i = next;
            continue;
        }
        if is_css_ident_start(b) && (i == start || !is_word_prefix_char(bytes[i - 1])) {
            let fn_start = i;
            let mut fn_end = i + 1;
            while fn_end < end && is_css_ident_char(bytes[fn_end]) {
                fn_end += 1;
            }
            if fn_end < end && bytes[fn_end] == b'(' {
                f(fn_start, fn_end, &source[fn_start..fn_end]);
            }
            i = fn_end;
            continue;
        }
        i += 1;
    }
}

/// Checks Stylelint's `isStandardSyntaxColorFunction(node)`: returns `false` if any
/// top-level argument token inside the function call starts with `#` (hex color or
/// SCSS `#{...}` interpolation), starts with `$` (Sass variable), or contains `.$`
/// (SCSS module-namespaced variable, e.g. `rgba(module.$color, 0.5)`).
#[must_use]
pub fn is_standard_syntax_color_function(bytes: &[u8], args_start: usize, limit: usize) -> bool {
    let mut pos = args_start;
    let mut paren_depth: usize = 0;
    while pos < limit {
        let b = bytes[pos];
        if b == b'\\' {
            pos = (pos + 2).min(limit);
            continue;
        }
        if let Some(next) = skip_comment_or_string_bounded(bytes, pos, args_start, limit) {
            pos = next;
            continue;
        }
        if b == b'(' {
            paren_depth += 1;
            pos += 1;
            continue;
        }
        if b == b')' {
            if paren_depth == 0 {
                return true;
            }
            paren_depth -= 1;
            pos += 1;
            continue;
        }
        if paren_depth == 0 && (b == b'#' || b == b'$') {
            return false;
        }
        pos += 1;
    }
    true
}

/// If `tokens` forms a single balanced CSS function call (`[Function, ..., CloseParen]`),
/// returns the function name without the trailing `(`.
#[must_use]
pub fn single_function_name<'a>(tokens: &[crate::utils::ValueToken<'a>]) -> Option<&'a str> {
    use crate::utils::ValueTokenKind;

    let first = tokens.first()?;
    if first.kind != ValueTokenKind::Function {
        return None;
    }
    let name = &first.raw[..first.raw.len() - 1];
    if tokens.len() == 1 {
        return Some(name);
    }
    let mut depth = 0usize;
    for (idx, tok) in tokens.iter().enumerate() {
        match tok.kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::Other if tok.raw == "(" => depth += 1,
            ValueTokenKind::CloseParen => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return (idx + 1 == tokens.len()).then_some(name);
                }
            }
            _ => {}
        }
    }
    None
}

/// Splits `tokens` around a single top-level `/` if one is present and both sides are non-empty.
#[must_use]
pub fn split_ratio_tokens<'a>(
    tokens: &'a [crate::utils::ValueToken<'a>],
) -> Option<(
    &'a [crate::utils::ValueToken<'a>],
    &'a [crate::utils::ValueToken<'a>],
)> {
    use crate::utils::ValueTokenKind;

    let mut depth = 0usize;
    let mut slash_idx = None;
    for (idx, tok) in tokens.iter().enumerate() {
        match tok.kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::Other if tok.raw == "(" => depth += 1,
            ValueTokenKind::CloseParen => depth = depth.saturating_sub(1),
            ValueTokenKind::Slash if depth == 0 => {
                if slash_idx.is_some() {
                    return None;
                }
                slash_idx = Some(idx);
            }
            _ => {}
        }
    }
    let idx = slash_idx?;
    let left = &tokens[..idx];
    let right = &tokens[idx + 1..];
    (!left.is_empty() && !right.is_empty()).then_some((left, right))
}

/// Returns `true` if `tokens` is a valid `<ratio>` operand (a number, `env()`, or a CSS math function).
#[must_use]
pub fn is_math_or_env_ratio_operand(tokens: &[crate::utils::ValueToken<'_>]) -> bool {
    use crate::utils::{ValueTokenKind, is_math_function};

    matches!(tokens, [tok] if tok.kind == ValueTokenKind::Number)
        || single_function_name(tokens)
            .is_some_and(|name| name.eq_ignore_ascii_case("env") || is_math_function(name))
}

/// Returns `true` if `haystack` contains `needle_lower` (matched ASCII case-insensitively).
#[inline]
#[must_use]
pub fn contains_ascii_case_insensitive(haystack: &str, needle_lower: &[u8]) -> bool {
    haystack
        .as_bytes()
        .windows(needle_lower.len())
        .any(|w| w.eq_ignore_ascii_case(needle_lower))
}

pub(super) const GENERIC_FONT_FAMILY_KEYWORDS: &[&str] = &[
    "inherit",
    "initial",
    "revert",
    "revert-layer",
    "unset",
    "serif",
    "sans-serif",
    "cursive",
    "fantasy",
    "monospace",
    "system-ui",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
    "math",
    "emoji",
    "fangsong",
];

/// Returns `true` if `name` matches a standard CSS generic font-family or CSS-wide keyword
/// (ASCII case-insensitively).
#[inline]
#[must_use]
pub fn is_generic_font_family_keyword(name: &str) -> bool {
    GENERIC_FONT_FAMILY_KEYWORDS
        .iter()
        .any(|kw| kw.eq_ignore_ascii_case(name))
}

/// Splits a slice of [`ValueToken`]s by top-level commas (`depth == 0`).
#[must_use]
pub fn split_value_tokens_by_comma<'t, 'a>(
    tokens: &'t [ValueToken<'a>],
) -> Vec<&'t [ValueToken<'a>]> {
    let mut groups = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    for (idx, tok) in tokens.iter().enumerate() {
        match tok.kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::CloseParen => depth = depth.saturating_sub(1),
            ValueTokenKind::Comma if depth == 0 => {
                groups.push(&tokens[start..idx]);
                start = idx + 1;
            }
            _ if tok.raw == "(" => depth += 1,
            _ => {}
        }
    }
    groups.push(&tokens[start..]);
    groups
}

/// Joins a slice of [`ValueToken`]s into a single string, inserting a single space
/// between tokens that were separated by whitespace or comments in the source.
#[must_use]
pub fn join_value_token_group(group: &[ValueToken<'_>]) -> String {
    let mut joined = String::new();
    for (idx, tok) in group.iter().enumerate() {
        if idx > 0 && tok.span.start > group[idx - 1].span.end {
            joined.push(' ');
        }
        joined.push_str(tok.raw);
    }
    joined
}

/// Tokenizes the font-family portion of a standard `font-family` or `font` shorthand declaration.
#[must_use]
pub fn font_family_tokens_from_declaration<'a>(
    source: &'a str,
    decl: &Declaration<'a>,
) -> Option<Vec<ValueToken<'a>>> {
    let prop = crate::utils::ident_name(&decl.name)?;
    let is_shorthand = prop.eq_ignore_ascii_case("font");
    if !is_shorthand && !prop.eq_ignore_ascii_case("font-family") {
        return None;
    }
    let mut val_span = crate::utils::decl_value_span(source, decl)?;
    let raw_val = &source[val_span.start as usize..val_span.end as usize];
    if !crate::utils::is_standard_syntax_value(raw_val) {
        return None;
    }
    if is_shorthand {
        let offset = crate::utils::font_size_end(raw_val)?;
        let mut start = val_span.start as usize + offset;
        while source
            .as_bytes()
            .get(start)
            .is_some_and(u8::is_ascii_whitespace)
        {
            start += 1;
        }
        val_span.start = start as u32;
    }
    Some(crate::utils::tokenize_value(source, val_span))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sp(start: u32, end: u32) -> Span {
        Span { start, end }
    }

    fn whole(s: &str) -> Span {
        sp(0, s.len() as u32)
    }

    fn tokens(src: &str, span: Span) -> Vec<(ValueTokenKind, &str)> {
        tokenize_value(src, span)
            .into_iter()
            .map(|t| {
                assert_eq!(t.span.slice(src), t.raw);
                (t.kind, t.raw)
            })
            .collect()
    }

    #[test]
    fn tokenize_value_kinds() {
        use ValueTokenKind::*;
        let dim = |n| Dimension { num_len: n };
        let cases: Vec<(&str, Vec<(ValueTokenKind, &str)>)> = vec![
            ("", vec![]),
            (" \t\r\n ", vec![]),
            (
                "1px solid red",
                vec![(dim(1), "1px"), (Ident, "solid"), (Ident, "red")],
            ),
            (
                "10% .5em -2 +3.5e-2px 1e3 1e 1E+2",
                vec![
                    (Percentage, "10%"),
                    (dim(2), ".5em"),
                    (Number, "-2"),
                    (dim(7), "+3.5e-2px"),
                    (Number, "1e3"),
                    (dim(1), "1e"),
                    (Number, "1E+2"),
                ],
            ),
            (
                "10--foo 1-bar",
                vec![(dim(2), "10--foo"), (dim(1), "1-bar")],
            ),
            (
                "1.foo -.5 +.5%",
                vec![
                    (Number, "1"),
                    (Other, "."),
                    (Ident, "foo"),
                    (Number, "-.5"),
                    (Percentage, "+.5%"),
                ],
            ),
            (
                "rgba(0, 0, 0, .5)",
                vec![
                    (Function, "rgba("),
                    (Number, "0"),
                    (Comma, ","),
                    (Number, "0"),
                    (Comma, ","),
                    (Number, "0"),
                    (Comma, ","),
                    (Number, ".5"),
                    (CloseParen, ")"),
                ],
            ),
            (
                "url(a.png)",
                vec![
                    (Function, "url("),
                    (Ident, "a"),
                    (Other, "."),
                    (Ident, "png"),
                    (CloseParen, ")"),
                ],
            ),
            (
                "url( 'a b.png' )",
                vec![(Function, "url("), (String, "'a b.png'"), (CloseParen, ")")],
            ),
            (
                "calc((1px + 2px) * 3)",
                vec![
                    (Function, "calc("),
                    (Other, "("),
                    (dim(1), "1px"),
                    (Other, "+"),
                    (dim(1), "2px"),
                    (CloseParen, ")"),
                    (Other, "*"),
                    (Number, "3"),
                    (CloseParen, ")"),
                ],
            ),
            (
                "var(--x, fallback)",
                vec![
                    (Function, "var("),
                    (Ident, "--x"),
                    (Comma, ","),
                    (Ident, "fallback"),
                    (CloseParen, ")"),
                ],
            ),
            (
                "'a\\'b' \"c\\\"d\" 'x\"y'",
                vec![
                    (String, "'a\\'b'"),
                    (String, "\"c\\\"d\""),
                    (String, "'x\"y'"),
                ],
            ),
            ("'abc", vec![(String, "'abc")]),
            ("a /* b, c */ d /* open", vec![(Ident, "a"), (Ident, "d")]),
            (
                "1/2 a:b",
                vec![
                    (Number, "1"),
                    (Slash, "/"),
                    (Number, "2"),
                    (Ident, "a"),
                    (Colon, ":"),
                    (Ident, "b"),
                ],
            ),
            (
                "red !important",
                vec![(Ident, "red"), (Other, "!"), (Ident, "important")],
            ),
            (
                "$var @var -webkit-box --custom _u a - b",
                vec![
                    (Ident, "$var"),
                    (Ident, "@var"),
                    (Ident, "-webkit-box"),
                    (Ident, "--custom"),
                    (Ident, "_u"),
                    (Ident, "a"),
                    (Ident, "-"),
                    (Ident, "b"),
                ],
            ),
            (
                "#{$a} @{b}",
                vec![
                    (Other, "#"),
                    (Other, "{"),
                    (Ident, "$a"),
                    (Other, "}"),
                    (Ident, "@"),
                    (Other, "{"),
                    (Ident, "b"),
                    (Other, "}"),
                ],
            ),
            (
                "#fff #0f0",
                vec![(Other, "#"), (Ident, "fff"), (Other, "#"), (dim(1), "0f0")],
            ),
            (
                "Ünïcode 1€ 'ü'",
                vec![(Ident, "Ünïcode"), (dim(1), "1€"), (String, "'ü'")],
            ),
        ];
        for (src, expected) in cases {
            assert_eq!(tokens(src, whole(src)), expected, "{src:?}");
        }
    }

    #[test]
    fn tokenize_value_spans() {
        let src = "1px solid red";
        let got: Vec<_> = tokenize_value(src, whole(src))
            .iter()
            .map(|t| (t.span.start, t.span.end))
            .collect();
        assert_eq!(got, [(0, 3), (4, 9), (10, 13)]);
        assert_eq!(tokens(")", whole(")")), [(ValueTokenKind::CloseParen, ")")]);

        let src = "a\r\nb";
        let got: Vec<_> = tokenize_value(src, whole(src))
            .iter()
            .map(|t| (t.span.start, t.span.end))
            .collect();
        assert_eq!(got, [(0, 1), (3, 4)]);

        let src = "color: 1px red;";
        let got: Vec<_> = tokenize_value(src, sp(7, 14))
            .iter()
            .map(|t| (t.span.start, t.span.end, t.raw))
            .collect();
        assert_eq!(got, [(7, 10, "1px"), (11, 14, "red")]);
        let got: Vec<_> = tokenize_value(src, sp(7, 100))
            .iter()
            .map(|t| t.raw)
            .collect();
        assert_eq!(got, ["1px", "red", ";"]);
        assert!(tokenize_value(src, sp(7, 7)).is_empty());
        assert!(tokenize_value(src, sp(9, 3)).is_empty());
        assert!(tokenize_value(src, sp(50, 60)).is_empty());
        assert_eq!(tokens("12345", sp(0, 2)), [(ValueTokenKind::Number, "12")]);
        assert_eq!(tokens("'abc'", sp(0, 3)), [(ValueTokenKind::String, "'ab")]);
    }
}
