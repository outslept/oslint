//! Scans raw stylesheet text for at-rule preludes, value tokens, whitespace gaps,
//! declarations, and selector items without requiring a valid AST.
//!
//! Spans and offsets are zero-based UTF-8 byte positions in the original source;
//! span ends are exclusive. These are lexical scans, not CSS grammar validators.

use crate::utils::{
    at_rule_prelude_span, decl_value_span, is_valid_hex,
    reference::{LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, in_set_ignore_case},
    text::{skip_comment, skip_quoted, trim_subslice},
};
use oxc_css_parser::{
    Span,
    ast::{AtRule, Declaration, QualifiedRule, Statement},
    token::Comment,
};

#[inline]
fn skip_comment_or_string(bytes: &[u8], i: usize, end: usize) -> Option<usize> {
    let slice = &bytes[..end];
    match slice[i] {
        b'/' if slice.get(i + 1) == Some(&b'*') => Some(skip_comment(slice, i)),
        b'"' | b'\'' => Some(skip_quoted(slice, i)),
        _ => None,
    }
}

/// Skips a `/* ... */` block comment or a `// ...` single-line comment (when not
/// preceded by `:`, preserving unquoted `url(http://...)`).
#[inline]
fn skip_any_comment(bytes: &[u8], i: usize, end: usize) -> Option<usize> {
    if bytes.get(i) != Some(&b'/') || i + 1 >= end {
        return None;
    }
    match bytes[i + 1] {
        b'*' => Some(skip_comment(&bytes[..end], i)),
        b'/' if i == 0 || bytes[i - 1] != b':' => {
            let mut pos = i + 2;
            while pos < end && bytes[pos] != b'\n' {
                pos += 1;
            }
            Some(pos)
        }
        _ => None,
    }
}

/// If `bytes[open]` is `{`, finds the matching `}` within `..end` and returns the
/// byte index immediately after `}`.
#[inline]
fn skip_interpolation_brace(bytes: &[u8], open: usize, end: usize) -> Option<usize> {
    if open >= end || bytes[open] != b'{' {
        return None;
    }
    let close = find_matching_brace(bytes, open + 1, end);
    (close < end).then_some(close + 1)
}

/// Finds the matching `}` for a block body starting at `start` (immediately after `{`).
#[must_use]
fn find_matching_brace(bytes: &[u8], start: usize, end: usize) -> usize {
    let mut pos = start;
    let mut depth: usize = 1;
    while pos < end {
        if let Some(next) =
            skip_any_comment(bytes, pos, end).or_else(|| skip_comment_or_string(bytes, pos, end))
        {
            pos = next;
            continue;
        }
        match bytes[pos] {
            b'\\' => pos = (pos + 2).min(end),
            b'{' => {
                depth += 1;
                pos += 1;
            }
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return pos;
                }
                pos += 1;
            }
            _ => pos += 1,
        }
    }
    end
}

/// Skips whitespace, `/* ... */` block comments, and `// ...` line comments
/// starting from `pos` up to `end`.
#[must_use]
fn skip_ws_and_comments_in_range(bytes: &[u8], mut pos: usize, end: usize) -> usize {
    while pos < end {
        if bytes[pos].is_ascii_whitespace() {
            pos += 1;
        } else if let Some(next) = skip_any_comment(bytes, pos, end) {
            pos = next;
        } else {
            break;
        }
    }
    pos
}

const fn is_ident_start_byte(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

const fn is_ident_char_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b >= 0x80
}

const fn is_ascii_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// Finds nonempty preludes for `target_name` (without `@`), ignoring ASCII case.
///
/// Returns `(span, raw_text)` pairs in source order, with surrounding ASCII
/// whitespace removed and internal comments retained. The scan stops a prelude
/// at a top-level `{`, `;`, `}`, or end of input, so even `@import url(foo.css`
/// yields `url(foo.css` when the target is `import`.
pub fn scan_at_rule_preludes<'a>(source: &'a str, target_name: &str) -> Vec<(Span, &'a str)> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut results = Vec::new();
    let mut i = 0usize;

    while i < len {
        if let Some(next) =
            skip_any_comment(bytes, i, len).or_else(|| skip_comment_or_string(bytes, i, len))
        {
            i = next;
            continue;
        }
        if bytes[i] == b'@' {
            let name_start = i + 1;
            let mut name_end = name_start;
            while name_end < len && is_ascii_ident_char(bytes[name_end]) {
                name_end += 1;
            }
            let name = &source[name_start..name_end];
            if name.eq_ignore_ascii_case(target_name) {
                let prelude_scan_start = name_end;
                let mut j = prelude_scan_start;
                let mut paren_depth = 0usize;
                let mut bracket_depth = 0usize;
                while j < len {
                    if let Some(next) = skip_comment_or_string(bytes, j, len) {
                        j = next;
                        continue;
                    }
                    let cj = bytes[j];
                    if cj == b'{'
                        && j > prelude_scan_start
                        && matches!(bytes[j - 1], b'#' | b'@')
                        && let Some(end) = skip_interpolation_brace(bytes, j, len)
                    {
                        j = end;
                        continue;
                    }
                    match cj {
                        b'(' => paren_depth += 1,
                        b')' => paren_depth = paren_depth.saturating_sub(1),
                        b'[' => bracket_depth += 1,
                        b']' => bracket_depth = bracket_depth.saturating_sub(1),
                        b'{' | b';' | b'}' if paren_depth == 0 && bracket_depth == 0 => break,
                        _ => {}
                    }
                    j += 1;
                }
                let (p_start, p_end, trimmed) = trim_subslice(source, prelude_scan_start, j);
                if p_start < p_end {
                    results.push((
                        Span {
                            start: p_start as u32,
                            end: p_end as u32,
                        },
                        trimmed,
                    ));
                }
                i = j;
                continue;
            }
            i = name_end.max(i + 1);
            continue;
        }
        i += 1;
    }
    results
}

/// Lexical category assigned by [`tokenize_value`].
#[derive(Debug, Clone, PartialEq, Eq)]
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
#[derive(Debug, Clone)]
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
/// ```
/// use oxc_css_parser::Span;
/// use oslint::utils::scan::tokenize_value;
///
/// let source = "x: var(--x)";
/// let tokens = tokenize_value(source, Span { start: 3, end: 11 });
/// let raw: Vec<_> = tokens.iter().map(|token| token.raw).collect();
/// assert_eq!(raw, ["var(", "--x", ")"]);
/// assert_eq!(tokens[0].span.start, 3);
/// ```
pub fn tokenize_value<'a>(source: &'a str, span: Span) -> Vec<ValueToken<'a>> {
    let start_idx = span.start as usize;
    let end_idx = (span.end as usize).min(source.len());
    if start_idx >= end_idx {
        return Vec::new();
    }
    let bytes = source.as_bytes();
    let slice = &bytes[..end_idx];
    let mut i = start_idx;
    let mut tokens = Vec::new();

    while i < end_idx {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < end_idx && bytes[i + 1] == b'*' {
            i = skip_comment(slice, i);
            continue;
        }
        if b == b'"' || b == b'\'' {
            let tok_start = i;
            i = skip_quoted(slice, i);
            tokens.push(ValueToken {
                kind: ValueTokenKind::String,
                raw: &source[tok_start..i],
                span: Span {
                    start: tok_start as u32,
                    end: i as u32,
                },
            });
            continue;
        }
        if let Some(kind) = match b {
            b',' => Some(ValueTokenKind::Comma),
            b'/' => Some(ValueTokenKind::Slash),
            b':' => Some(ValueTokenKind::Colon),
            b')' => Some(ValueTokenKind::CloseParen),
            _ => None,
        } {
            tokens.push(ValueToken {
                kind,
                raw: &source[i..i + 1],
                span: Span {
                    start: i as u32,
                    end: (i + 1) as u32,
                },
            });
            i += 1;
            continue;
        }
        if is_number_start(bytes, i, end_idx) {
            let tok_start = i;
            if bytes[i] == b'+' || bytes[i] == b'-' {
                i += 1;
            }
            while i < end_idx && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i < end_idx && bytes[i] == b'.' && i + 1 < end_idx && bytes[i + 1].is_ascii_digit() {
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
            } else if i < end_idx && is_ident_start_byte(bytes[i]) {
                while i < end_idx && is_ident_char_byte(bytes[i]) {
                    i += 1;
                }
                ValueTokenKind::Dimension { num_len }
            } else {
                ValueTokenKind::Number
            };
            tokens.push(ValueToken {
                kind,
                raw: &source[tok_start..i],
                span: Span {
                    start: tok_start as u32,
                    end: i as u32,
                },
            });
            continue;
        }
        if is_ident_start_byte(b) || b == b'-' || b == b'$' || b == b'@' {
            let tok_start = i;
            i += 1;
            while i < end_idx && is_ident_char_byte(bytes[i]) {
                i += 1;
            }
            let kind = if i < end_idx && bytes[i] == b'(' {
                i += 1;
                ValueTokenKind::Function
            } else {
                ValueTokenKind::Ident
            };
            tokens.push(ValueToken {
                kind,
                raw: &source[tok_start..i],
                span: Span {
                    start: tok_start as u32,
                    end: i as u32,
                },
            });
            continue;
        }
        let ch_len = source[i..end_idx]
            .chars()
            .next()
            .map(|c| c.len_utf8())
            .unwrap_or(1);
        tokens.push(ValueToken {
            kind: ValueTokenKind::Other,
            raw: &source[i..i + ch_len],
            span: Span {
                start: i as u32,
                end: (i + ch_len) as u32,
            },
        });
        i += ch_len;
    }
    tokens
}

fn is_number_start(bytes: &[u8], i: usize, end: usize) -> bool {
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

/// Whitespace and lexical context immediately before a node, from [`analyze_preceding_gap`].
#[derive(Debug, Clone)]
pub struct PreceedingGapInfo {
    /// No bytes other than ASCII whitespace precede the node.
    pub is_first_in_file: bool,
    /// The last non-whitespace byte before the node is `{`.
    pub is_first_nested: bool,
    /// A supplied comment ends at `gap_start` and does not follow a `}` after trimming whitespace.
    pub after_comment: bool,
    /// Number of LF bytes in the gap; CRLF counts once and a lone CR does not count.
    pub newline_count: usize,
    /// Leading word of the preceding semicolon-terminated statement, if found (e.g. `color`
    /// or `@import`); otherwise empty.
    pub prev_statement_head: String,
    /// The last non-whitespace byte before the node is `}`.
    pub prev_was_block: bool,
    /// Byte offset where the final run of spaces and tabs starts.
    pub indent_start: u32,
    /// Byte offset where the full run of ASCII whitespace starts.
    pub gap_start: u32,
    /// Spaces and tabs immediately before the node, possibly empty even when there is a gap.
    pub indent_slice: String,
}

/// Scans backward from `node_start` to describe the whitespace gap and preceding text.
///
/// `node_start` is a byte offset on a UTF-8 character boundary, clamped to the end
/// of `source`. Supply comments from the same source sorted by ascending span end.
/// With `"a {}\r\n\r\nb {}"` at offset `8`, the gap starts at `4`, the indent
/// starts at `8`, and the newline count is `2`.
pub fn analyze_preceding_gap(
    source: &str,
    comments: &[Comment<'_>],
    node_start: u32,
) -> PreceedingGapInfo {
    let start = (node_start as usize).min(source.len());
    let bytes = source.as_bytes();
    let mut indent_start = start;
    while indent_start > 0 && (bytes[indent_start - 1] == b' ' || bytes[indent_start - 1] == b'\t')
    {
        indent_start -= 1;
    }
    let indent_slice = source[indent_start..start].to_string();
    let mut gap_start = start;
    let mut newline_count = 0usize;
    while gap_start > 0 && bytes[gap_start - 1].is_ascii_whitespace() {
        gap_start -= 1;
        if bytes[gap_start] == b'\n' {
            newline_count += 1;
        }
    }
    if gap_start == 0 {
        return PreceedingGapInfo {
            is_first_in_file: true,
            is_first_nested: false,
            after_comment: false,
            newline_count,
            prev_statement_head: String::new(),
            prev_was_block: false,
            indent_start: indent_start as u32,
            gap_start: 0,
            indent_slice,
        };
    }
    let gap_start_u32 = gap_start as u32;
    let idx = comments.partition_point(|c| c.span.end < gap_start_u32);
    let after_comment = comments.get(idx).is_some_and(|c| {
        if c.span.end != gap_start_u32 {
            return false;
        }
        let before = source.get(..c.span.start as usize).unwrap_or("").trim_end();
        let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);
        before.as_bytes().last() != Some(&b'}') || line_start == before.len()
    });
    let last_char = bytes[gap_start - 1];
    let is_first_nested = last_char == b'{';
    let prev_was_block = last_char == b'}';
    let mut prev_statement_head = String::new();
    if last_char == b';' {
        let mut scan = gap_start - 1;
        let mut paren_depth = 0usize;
        while scan > 0 {
            let b = bytes[scan - 1];
            if b == b')' {
                paren_depth += 1;
            } else if b == b'(' {
                paren_depth = paren_depth.saturating_sub(1);
            } else if paren_depth == 0 && (b == b';' || b == b'{' || b == b'}') {
                break;
            }
            scan -= 1;
        }
        let stmt_slice = source[scan..gap_start - 1].trim();
        prev_statement_head = stmt_slice
            .split(|c: char| c.is_ascii_whitespace() || c == ':' || c == '(')
            .next()
            .unwrap_or("")
            .to_string();
    }
    PreceedingGapInfo {
        is_first_in_file: false,
        is_first_nested,
        after_comment,
        newline_count,
        prev_statement_head,
        prev_was_block,
        indent_start: indent_start as u32,
        gap_start: gap_start_u32,
        indent_slice,
    }
}

/// A declaration-like statement found by [`scan_direct_declarations`].
#[derive(Debug, Clone)]
pub struct ScannedDecl<'a> {
    /// Trimmed property text before the first colon, as written in the source.
    pub prop: &'a str,
    /// Whether the trimmed value ends with `!important` (ASCII case-insensitive).
    /// Whitespace between `!` and `important` is not recognized.
    pub important: bool,
    /// Byte range of the trimmed declaration, including its semicolon if present
    /// but excluding leading block comments.
    pub span: Span,
}

/// Finds declaration-like statements directly inside a brace-delimited block.
///
/// `block_span` includes both braces; its interior must lie on UTF-8 character
/// boundaries. Returns matches in source order, skipping nested blocks and
/// statements beginning with `@`. The final declaration can omit its semicolon.
pub fn scan_direct_declarations<'a>(source: &'a str, block_span: Span) -> Vec<ScannedDecl<'a>> {
    let start = (block_span.start as usize + 1).min(source.len());
    let end = (block_span.end as usize)
        .saturating_sub(1)
        .min(source.len());
    if start >= end {
        return Vec::new();
    }
    let bytes = source.as_bytes();
    let mut i = start;
    let mut stmt_start = start;
    let mut brace_depth = 0usize;
    let mut paren_depth = 0usize;
    let mut decls = Vec::new();

    while i < end {
        if let Some(next) = skip_comment_or_string(bytes, i, end) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'(' => {
                paren_depth += 1;
                i += 1;
            }
            b')' => {
                paren_depth = paren_depth.saturating_sub(1);
                i += 1;
            }
            b'{' if paren_depth == 0 => {
                brace_depth += 1;
                i += 1;
            }
            b'}' if paren_depth == 0 => {
                brace_depth = brace_depth.saturating_sub(1);
                i += 1;
                if brace_depth == 0 {
                    stmt_start = i;
                }
            }
            b';' if brace_depth == 0 && paren_depth == 0 => {
                if let Some(d) = parse_scanned_decl(source, stmt_start, i + 1) {
                    decls.push(d);
                }
                i += 1;
                stmt_start = i;
            }
            _ => i += 1,
        }
    }
    if brace_depth == 0
        && paren_depth == 0
        && stmt_start < end
        && let Some(d) = parse_scanned_decl(source, stmt_start, end)
    {
        decls.push(d);
    }
    decls
}

fn parse_scanned_decl<'a>(source: &'a str, start: usize, end: usize) -> Option<ScannedDecl<'a>> {
    let (mut decl_start, mut decl_end, mut trimmed) = trim_subslice(source, start, end);
    loop {
        if trimmed.is_empty() {
            return None;
        }
        if !trimmed.starts_with("/*") {
            break;
        }
        let after_comment = skip_comment(&source.as_bytes()[..decl_end], decl_start);
        (decl_start, decl_end, trimmed) = trim_subslice(source, after_comment, decl_end);
    }
    if trimmed.starts_with('@') {
        return None;
    }
    let colon_pos = trimmed.find(':')?;
    let prop = trimmed[..colon_pos].trim();
    if prop.is_empty()
        || prop.contains(char::is_whitespace)
        || prop.contains('{')
        || prop.contains('}')
    {
        return None;
    }
    let val_part = trimmed[colon_pos + 1..].trim_end_matches(';').trim();
    let important = val_part.len() >= 10
        && val_part.as_bytes()[val_part.len() - 10..].eq_ignore_ascii_case(b"!important");
    Some(ScannedDecl {
        prop,
        important,
        span: Span {
            start: decl_start as u32,
            end: decl_end as u32,
        },
    })
}

/// Lexical category of an item found by [`scan_selector_items`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectorItemKind {
    /// A bare identifier in the selector text.
    Type,
    /// A class name prefixed with `.`.
    Class,
    /// An ID name prefixed with `#`.
    Id,
    /// A single-colon pseudo that is not a recognized legacy pseudo-element.
    PseudoClass {
        /// Byte range of the leading colon alone.
        colon_span: Span,
    },
    /// A double-colon pseudo or a recognized legacy form such as `:before`.
    PseudoElement {
        /// Byte range of the leading colon(s) alone.
        colon_span: Span,
        /// Whether the pseudo-element was written with one colon.
        single_colon: bool,
    },
    /// A bracketed attribute selector, possibly missing its closing bracket.
    Attribute {
        /// Byte range of the attribute contents, excluding brackets.
        inner_span: Span,
    },
}

/// An item and its source range from a raw selector list.
#[derive(Debug, Clone)]
pub struct ScannedSelectorItem<'a> {
    /// Item category and any delimiter spans.
    pub kind: SelectorItemKind,
    /// Raw name without a `.`, `#`, or colon prefix; for an attribute, the entire
    /// untrimmed text inside the brackets.
    pub name: &'a str,
    /// Byte range including the prefix or brackets, but excluding pseudo arguments.
    pub span: Span,
}

/// Reads selector items in `list_span` in source order without building a selector tree.
///
/// The end is clamped to `source.len()`; an empty or reversed range yields no
/// items. Use UTF-8 character boundaries for the effective range. Combinators
/// are not emitted, and selector items inside parentheses are included in the
/// same list: `a:not(.b, #c)` yields the names `a`, `not`, `b`, and `c`.
pub fn scan_selector_items<'a>(source: &'a str, list_span: Span) -> Vec<ScannedSelectorItem<'a>> {
    let start = list_span.start as usize;
    let end = (list_span.end as usize).min(source.len());
    if start >= end {
        return Vec::new();
    }
    let bytes = source.as_bytes();
    let slice = &bytes[..end];
    let mut i = start;
    let mut items = Vec::new();

    while i < end {
        if let Some(next) = skip_comment_or_string(bytes, i, end) {
            i = next;
            continue;
        }
        let b = bytes[i];
        if b.is_ascii_whitespace()
            || matches!(
                b,
                b'>' | b'+' | b'~' | b',' | b'(' | b')' | b'*' | b'&' | b'|'
            )
        {
            i += 1;
            continue;
        }
        if b == b'[' {
            let attr_start = i;
            i += 1;
            let inner_start = i;
            while i < end && bytes[i] != b']' {
                i = match bytes[i] {
                    b'\\' => (i + 2).min(end),
                    b'"' | b'\'' => skip_quoted(slice, i),
                    _ => i + 1,
                };
            }
            let inner_end = i;
            if i < end && bytes[i] == b']' {
                i += 1;
            }
            items.push(ScannedSelectorItem {
                kind: SelectorItemKind::Attribute {
                    inner_span: Span {
                        start: inner_start as u32,
                        end: inner_end as u32,
                    },
                },
                name: &source[inner_start..inner_end],
                span: Span {
                    start: attr_start as u32,
                    end: i as u32,
                },
            });
            continue;
        }
        if b == b'.' || b == b'#' {
            let prefix = b;
            let tok_start = i;
            i += 1;
            let name_start = i;
            while i < end && is_ident_char_byte(bytes[i]) {
                i += 1;
            }
            if i > name_start {
                items.push(ScannedSelectorItem {
                    kind: if prefix == b'.' {
                        SelectorItemKind::Class
                    } else {
                        SelectorItemKind::Id
                    },
                    name: &source[name_start..i],
                    span: Span {
                        start: tok_start as u32,
                        end: i as u32,
                    },
                });
            }
            continue;
        }
        if b == b':' {
            let colon_start = i;
            i += 1;
            let is_double = i < end && bytes[i] == b':';
            if is_double {
                i += 1;
            }
            let colon_end = i;
            let name_start = i;
            while i < end && is_ident_char_byte(bytes[i]) {
                i += 1;
            }
            if i > name_start {
                let name = &source[name_start..i];
                let colon_span = Span {
                    start: colon_start as u32,
                    end: colon_end as u32,
                };
                let full_span = Span {
                    start: colon_start as u32,
                    end: i as u32,
                };
                if is_double || in_set_ignore_case(LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, name) {
                    items.push(ScannedSelectorItem {
                        kind: SelectorItemKind::PseudoElement {
                            colon_span,
                            single_colon: !is_double,
                        },
                        name,
                        span: full_span,
                    });
                } else {
                    items.push(ScannedSelectorItem {
                        kind: SelectorItemKind::PseudoClass { colon_span },
                        name,
                        span: full_span,
                    });
                }
            }
            continue;
        }
        if is_ident_start_byte(b) || b == b'-' {
            let tok_start = i;
            i += 1;
            while i < end && is_ident_char_byte(bytes[i]) {
                i += 1;
            }
            let name = &source[tok_start..i];
            items.push(ScannedSelectorItem {
                kind: SelectorItemKind::Type,
                name,
                span: Span {
                    start: tok_start as u32,
                    end: i as u32,
                },
            });
            continue;
        }
        i += 1;
    }
    items
}

/// A standard CSS at-rule found by [`for_each_standard_at_rule`].
#[derive(Debug, Clone, Copy)]
pub struct ScannedStandardAtRule<'a> {
    /// At-rule name without the leading `@` (e.g. `"media"`).
    pub name: &'a str,
    /// Full at-rule token including the leading `@` (e.g. `"@media"`).
    pub at_name: &'a str,
    /// Byte span of `at_name` (`@name`).
    pub span: Span,
    /// Prelude slice trimmed of leading and trailing whitespace and comments.
    pub prelude: &'a str,
    /// Byte span of the trimmed `prelude`.
    pub prelude_span: Span,
    /// Whether the at-rule is terminated by `{` (a block) rather than `;` or EOF.
    pub has_block: bool,
}

/// Scans `source` for standard CSS at-rules (matching Stylelint's
/// `isStandardSyntaxAtRule` filtering) and invokes `f` for each matched at-rule.
pub fn for_each_standard_at_rule<'a>(
    source: &'a str,
    mut f: impl FnMut(ScannedStandardAtRule<'a>),
) {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut pos = 0;
    let mut at_statement_start = true;

    while pos < len {
        // Whitespace preserves `at_statement_start`
        if matches!(bytes[pos], b' ' | b'\t' | b'\n' | b'\r' | 0x0C) {
            pos += 1;
            continue;
        }

        // Block comments preserve `at_statement_start`
        if bytes[pos] == b'/' && pos + 1 < len && bytes[pos + 1] == b'*' {
            pos = skip_comment(bytes, pos);
            continue;
        }

        // Strings are not statement starts
        if matches!(bytes[pos], b'"' | b'\'') {
            at_statement_start = false;
            pos = skip_quoted(bytes, pos);
            continue;
        }

        // Block braces and semicolons start a new statement context
        if matches!(bytes[pos], b'{' | b'}' | b';') {
            at_statement_start = true;
            pos += 1;
            continue;
        }

        // Skip top-level `#{...}` interpolation
        if bytes[pos] == b'#'
            && let Some(next) = skip_interpolation_brace(bytes, pos + 1, len)
        {
            at_statement_start = false;
            pos = next;
            continue;
        }

        if bytes[pos] == b'@' {
            if !at_statement_start {
                pos += 1;
                continue;
            }

            let at_start = pos;
            pos += 1;

            let name_start = pos;
            while pos < len && is_ident_char_byte(bytes[pos]) {
                pos += 1;
            }
            let name_end = pos;

            // Empty or interpolated at-rule name like `@#{var}`, `@{var}`, `@-webkit-#{$var}`
            if name_end == name_start
                || (pos + 1 < len
                    && matches!(bytes[pos], b'#' | b'@' | b'$')
                    && bytes[pos + 1] == b'{')
            {
                at_statement_start = false;
                continue;
            }

            // Look ahead past whitespace for Less variable assignment `@var: ...`
            let mut look = pos;
            while look < len && matches!(bytes[look], b' ' | b'\t') {
                look += 1;
            }
            if look < len && bytes[look] == b':' {
                at_statement_start = false;
                continue;
            }

            // Scan prelude until `;`, `{`, `}`, or EOF at paren_depth == 0,
            // tracking trimmed non-comment/non-whitespace bounds.
            let mut paren_depth = 0usize;
            let mut trimmed_start: Option<usize> = None;
            let mut trimmed_end = name_end;

            while pos < len {
                if matches!(bytes[pos], b' ' | b'\t' | b'\n' | b'\r' | 0x0C) {
                    pos += 1;
                    continue;
                }
                if bytes[pos] == b'/' && pos + 1 < len && bytes[pos + 1] == b'*' {
                    pos = skip_comment(bytes, pos);
                    continue;
                }
                if matches!(bytes[pos], b'"' | b'\'') {
                    let token_start = pos;
                    pos = skip_quoted(bytes, pos);
                    trimmed_start.get_or_insert(token_start);
                    trimmed_end = pos;
                    continue;
                }
                if matches!(bytes[pos], b'#' | b'@' | b'$')
                    && let Some(next) = skip_interpolation_brace(bytes, pos + 1, len)
                {
                    let token_start = pos;
                    pos = next;
                    trimmed_start.get_or_insert(token_start);
                    trimmed_end = pos;
                    continue;
                }
                if paren_depth == 0 && matches!(bytes[pos], b';' | b'{' | b'}') {
                    break;
                }

                let token_start = pos;
                if bytes[pos] == b'(' {
                    paren_depth += 1;
                } else if bytes[pos] == b')' {
                    paren_depth = paren_depth.saturating_sub(1);
                }
                pos += 1;
                trimmed_start.get_or_insert(token_start);
                trimmed_end = pos;
            }

            let has_block = pos < len && bytes[pos] == b'{';
            let (prelude_start, prelude_end) = match trimmed_start {
                Some(s) => (s, trimmed_end),
                None => (name_end, name_end),
            };
            let prelude = &source[prelude_start..prelude_end];

            // Match Stylelint's `isStandardSyntaxAtRule`:
            // 1. Ignore blockless at-rules with empty params (`!atRule.nodes && atRule.params === ''`, e.g. SCSS `@content;`)
            // 2. Ignore blockless Less mixin / detached ruleset calls (`!atRule.nodes && atRule.raws.afterName === '' && atRule.params[0] === '('`)
            if !has_block
                && (prelude.is_empty() || (prelude_start == name_end && prelude.starts_with('(')))
            {
                continue;
            }

            f(ScannedStandardAtRule {
                name: &source[name_start..name_end],
                at_name: &source[at_start..name_end],
                span: Span {
                    start: at_start as u32,
                    end: name_end as u32,
                },
                prelude,
                prelude_span: Span {
                    start: prelude_start as u32,
                    end: prelude_end as u32,
                },
                has_block,
            });

            continue;
        }

        at_statement_start = false;
        pos += 1;
    }
}

/// A standard-syntax declaration matched against an enclosing descriptor-bearing
/// at-rule by [`for_each_at_rule_descriptor_declaration`].
#[derive(Debug, Clone, Copy)]
pub struct ScannedAtRuleDescriptor<'a> {
    /// Name of the enclosing descriptor-bearing at-rule (without `@`).
    pub at_rule_name: &'a str,
    /// Known descriptors table for `at_rule_name`.
    pub descriptors: &'static [&'static str],
    /// Name of the immediately enclosing block if it is an at-rule (without `@`).
    pub parent_at_rule: Option<&'a str>,
    /// Declaration property/descriptor name.
    pub prop: &'a str,
    /// Byte span of `prop`.
    pub prop_span: Span,
    /// Trimmed declaration value slice.
    pub value: &'a str,
    /// Byte span of `value`.
    pub val_span: Span,
}

/// Represents an enclosing CSS block in the ancestry stack while scanning a
/// stylesheet for at-rule descriptors.
#[derive(Debug, Clone, Copy)]
enum DescriptorBlockKind<'a> {
    /// An at-rule block (e.g. `@page { ... }`) with its raw name without `@`.
    AtRule { name: &'a str },
    /// A qualified rule or non-at-rule block (e.g. `a { ... }`).
    QualifiedRule,
}

/// How a statement inside a block was terminated.
enum StmtTerminator {
    OpenBrace(usize),
    Semicolon(usize),
    End,
}

/// Scans `source` for standard-syntax declarations nested inside descriptor-bearing
/// at-rules (excluding at-rules in `NESTING_SUPPORTED_AT_KEYWORDS`) and invokes `f`
/// for each `(declaration, enclosing_at_rule)` pair.
pub fn for_each_at_rule_descriptor_declaration<'a>(
    source: &'a str,
    mut f: impl FnMut(ScannedAtRuleDescriptor<'a>),
) {
    if !source.contains('@') {
        return;
    }
    let mut ancestors = Vec::new();
    scan_descriptor_block(source, 0, source.len(), &mut ancestors, &mut f);
}

fn scan_descriptor_block<'a>(
    source: &'a str,
    start: usize,
    end: usize,
    ancestors: &mut Vec<DescriptorBlockKind<'a>>,
    f: &mut impl FnMut(ScannedAtRuleDescriptor<'a>),
) {
    let bytes = source.as_bytes();
    let mut pos = start;
    while pos < end {
        pos = skip_ws_and_comments_in_range(bytes, pos, end);
        if pos >= end {
            break;
        }
        let stmt_start = pos;
        let (stmt_end, terminator, first_colon) = scan_statement(bytes, stmt_start, end);
        match terminator {
            StmtTerminator::OpenBrace(open_brace) => {
                let close_brace = find_matching_brace(bytes, open_brace + 1, end);
                let header = source[stmt_start..open_brace].trim();
                let block_kind = match parse_standard_at_rule_name(header) {
                    Some(at_name) => DescriptorBlockKind::AtRule { name: at_name },
                    None => DescriptorBlockKind::QualifiedRule,
                };
                ancestors.push(block_kind);
                scan_descriptor_block(source, open_brace + 1, close_brace, ancestors, f);
                ancestors.pop();
                pos = (close_brace + 1).min(end);
            }
            StmtTerminator::Semicolon(semi_pos) => {
                emit_descriptor_decl(source, stmt_start, semi_pos, first_colon, ancestors, f);
                pos = semi_pos + 1;
            }
            StmtTerminator::End => {
                emit_descriptor_decl(source, stmt_start, stmt_end, first_colon, ancestors, f);
                pos = stmt_end;
            }
        }
    }
}

fn emit_descriptor_decl<'a>(
    source: &'a str,
    stmt_start: usize,
    stmt_end: usize,
    first_colon: Option<usize>,
    ancestors: &[DescriptorBlockKind<'a>],
    f: &mut impl FnMut(ScannedAtRuleDescriptor<'a>),
) {
    if ancestors.is_empty() {
        return;
    }
    let Some(colon_pos) = first_colon else {
        return;
    };
    let bytes = source.as_bytes();
    // Ignore statement-level at-rules (e.g. `@import url("foo:bar");`).
    if bytes.get(stmt_start) == Some(&b'@') {
        return;
    }
    let prop = trim_trailing_ws_and_comments(&source[stmt_start..colon_pos]);
    if !is_standard_decl_prop(prop) {
        return;
    }
    let val_start = skip_ws_and_comments_in_range(bytes, colon_pos + 1, stmt_end);
    let value = source[val_start..stmt_end].trim_end();
    if value.is_empty() {
        return;
    }
    let val_end = val_start + value.len();
    let prop_span = Span {
        start: u32::try_from(stmt_start).unwrap_or(u32::MAX),
        end: u32::try_from(stmt_start + prop.len()).unwrap_or(u32::MAX),
    };
    let val_span = Span {
        start: u32::try_from(val_start).unwrap_or(u32::MAX),
        end: u32::try_from(val_end).unwrap_or(u32::MAX),
    };
    let parent_at_rule = match ancestors.last().copied() {
        Some(DescriptorBlockKind::AtRule { name }) => Some(name),
        _ => None,
    };

    for ancestor in ancestors {
        let DescriptorBlockKind::AtRule { name: at_rule_name } = *ancestor else {
            continue;
        };
        if crate::utils::in_set_ignore_case(
            crate::utils::NESTING_SUPPORTED_AT_KEYWORDS,
            at_rule_name,
        ) {
            continue;
        }
        let Some(descriptors) = crate::utils::at_rule_descriptors(at_rule_name) else {
            continue;
        };
        f(ScannedAtRuleDescriptor {
            at_rule_name,
            descriptors,
            parent_at_rule,
            prop,
            prop_span,
            value,
            val_span,
        });
    }
}

/// Strips trailing ASCII whitespace and `/* ... */` comments between a
/// declaration's property name and `:`.
#[must_use]
fn trim_trailing_ws_and_comments(mut s: &str) -> &str {
    loop {
        s = s.trim_end_matches(|c: char| c.is_ascii_whitespace());
        if let Some(before_close) = s.strip_suffix("*/")
            && let Some(open_idx) = before_close.rfind("/*")
        {
            s = &before_close[..open_idx];
            continue;
        }
        return s;
    }
}

/// Extracts a standard-syntax at-rule name from a block header starting with `@`.
#[must_use]
fn parse_standard_at_rule_name(header: &str) -> Option<&str> {
    let rest = header.strip_prefix('@')?;
    if crate::utils::has_interpolation(header) {
        return None;
    }
    let name_len = rest.bytes().take_while(|&b| is_ascii_ident_char(b)).count();
    if name_len == 0 {
        return None;
    }
    let name = &rest[..name_len];
    let after_name = rest[name_len..].trim_start();
    // Ignore Less detached ruleset definitions such as `@foo: { ... };`.
    if after_name.starts_with(':') {
        return None;
    }
    Some(name)
}

/// Checks whether `prop` is a standard-syntax CSS property/descriptor identifier.
#[inline]
#[must_use]
fn is_standard_decl_prop(prop: &str) -> bool {
    !prop.is_empty()
        && !prop.starts_with('$')
        && !prop.starts_with('@')
        && !crate::utils::has_interpolation(prop)
        && prop.bytes().all(is_ascii_ident_char)
}

/// Scans from `start` up to `end` to find the end of the current statement (`{`,
/// `;`, or `end`) and records the position of the first top-level `:`.
#[must_use]
fn scan_statement(
    bytes: &[u8],
    start: usize,
    end: usize,
) -> (usize, StmtTerminator, Option<usize>) {
    let mut pos = start;
    let mut paren_depth: usize = 0;
    let mut first_colon: Option<usize> = None;
    while pos < end {
        if let Some(next) =
            skip_any_comment(bytes, pos, end).or_else(|| skip_comment_or_string(bytes, pos, end))
        {
            pos = next;
            continue;
        }
        if bytes[pos] == b'#'
            && let Some(next) = skip_interpolation_brace(bytes, pos + 1, end)
        {
            pos = next;
            continue;
        }
        match bytes[pos] {
            b'(' => {
                paren_depth += 1;
                pos += 1;
            }
            b')' => {
                paren_depth = paren_depth.saturating_sub(1);
                pos += 1;
            }
            b':' if paren_depth == 0 && first_colon.is_none() => {
                first_colon = Some(pos);
                pos += 1;
            }
            b'{' if paren_depth == 0 => {
                return (pos, StmtTerminator::OpenBrace(pos), first_colon);
            }
            b';' if paren_depth == 0 => {
                return (pos, StmtTerminator::Semicolon(pos), first_colon);
            }
            _ => pos += 1,
        }
    }
    (end, StmtTerminator::End, first_colon)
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

/// Statement item yielded by [`for_each_declaration_and_at_property`].
#[derive(Debug, Clone, Copy)]
pub enum CustomPropertyStmt<'a> {
    /// An `@property <params> { ... }` rule header.
    AtProperty {
        /// Trimmed prelude parameters slice after `@property`.
        params: &'a str,
        /// Byte offset of `params` in `source`.
        params_start: usize,
    },
    /// A standard or custom property declaration (`prop: value`).
    Declaration {
        /// Trimmed property name slice.
        prop: &'a str,
        /// Byte offset of `prop` in `source`.
        prop_start: usize,
        /// Trimmed declaration value slice.
        value: &'a str,
        /// Byte offset of `value` in `source`.
        value_start: usize,
    },
}

/// Advances past a backslash escape sequence starting at `i` in `s`.
#[inline]
#[must_use]
pub fn skip_escape(s: &str, i: usize) -> usize {
    let bytes = s.as_bytes();
    if i + 1 >= bytes.len() {
        return bytes.len();
    }
    let next_char_len = s[i + 1..].chars().next().map_or(1, char::len_utf8);
    i + 1 + next_char_len
}

/// Advances past a balanced parenthesized group starting at `(` at index `i`.
#[must_use]
pub fn skip_parens(s: &str, mut i: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut depth = 0usize;
    while i < len {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i = skip_comment(bytes, i);
            continue;
        }
        if bytes[i] == b'\'' || bytes[i] == b'"' {
            i = skip_quoted(bytes, i);
            continue;
        }
        if bytes[i] == b'(' {
            depth += 1;
        } else if bytes[i] == b')' {
            depth -= 1;
            if depth == 0 {
                return i + 1;
            }
        }
        i += 1;
    }
    len
}

/// Advances past a balanced brace block starting at `{` at index `i`.
#[must_use]
pub fn skip_braces(s: &str, mut i: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut depth = 0usize;
    while i < len {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i = skip_comment(bytes, i);
            continue;
        }
        if bytes[i] == b'\'' || bytes[i] == b'"' {
            i = skip_quoted(bytes, i);
            continue;
        }
        if bytes[i] == b'{' {
            depth += 1;
        } else if bytes[i] == b'}' {
            depth -= 1;
            if depth == 0 {
                return i + 1;
            }
        }
        i += 1;
    }
    len
}

/// Scans from `start` up to the first top-level `{`, `;`, or `}`, returning
/// `(stop_index, first_top_level_colon_index)`.
#[must_use]
pub fn scan_statement_head(source: &str, start: usize) -> (usize, Option<usize>) {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut j = start;
    let mut first_colon = None;
    while j < len {
        if bytes[j] == b'\\' {
            j = skip_escape(source, j);
            continue;
        }
        if j + 1 < len && bytes[j] == b'/' && bytes[j + 1] == b'*' {
            j = skip_comment(bytes, j);
            continue;
        }
        if bytes[j] == b'\'' || bytes[j] == b'"' {
            j = skip_quoted(bytes, j);
            continue;
        }
        if j + 1 < len && matches!(bytes[j], b'#' | b'@' | b'$') && bytes[j + 1] == b'{' {
            j = skip_braces(source, j + 1);
            continue;
        }
        if bytes[j] == b'(' {
            j = skip_parens(source, j);
            continue;
        }
        if bytes[j] == b':' && first_colon.is_none() {
            first_colon = Some(j);
        }
        if matches!(bytes[j], b'{' | b';' | b'}') {
            break;
        }
        j += 1;
    }
    (j, first_colon)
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

/// Scans `source` for `@property` rules and property declarations, invoking `f`
/// for each [`CustomPropertyStmt`] in source order.
pub fn for_each_declaration_and_at_property<'a, F>(source: &'a str, mut f: F)
where
    F: FnMut(CustomPropertyStmt<'a>),
{
    scan_declarations_and_at_property_in(source, 0, source.len(), &mut f);
}

fn scan_declarations_and_at_property_in<'a, F>(source: &'a str, start: usize, end: usize, f: &mut F)
where
    F: FnMut(CustomPropertyStmt<'a>),
{
    let bytes = source.as_bytes();
    let mut i = start;

    while i < end {
        if bytes[i].is_ascii_whitespace() || matches!(bytes[i], b';' | b'}') {
            i += 1;
            continue;
        }
        if i + 1 < end && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i = skip_comment(&bytes[..end], i);
            continue;
        }
        if i + 1 < end && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < end && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        let stmt_start = i;
        let (raw_j, first_colon) = scan_statement_head(source, stmt_start);
        let j = raw_j.min(end);

        if j < end && bytes[j] == b'{' {
            let head = &source[stmt_start..j];
            if let Some(after_at) = head.strip_prefix('@') {
                let name_end = after_at
                    .find(|c: char| c.is_ascii_whitespace() || c == '(' || c == '{')
                    .unwrap_or(after_at.len());
                let at_name = &after_at[..name_end];
                if at_name.eq_ignore_ascii_case("property") {
                    let raw_params_start = stmt_start + 1 + name_end;
                    let raw_params = &source[raw_params_start..j];
                    let lead_ws = raw_params.len() - raw_params.trim_start().len();
                    let params = raw_params.trim();
                    let params_start = raw_params_start + lead_ws;
                    f(CustomPropertyStmt::AtProperty {
                        params,
                        params_start,
                    });
                }
            }
            let close_brace = skip_braces(source, j).min(end);
            if j + 1 < close_brace {
                scan_declarations_and_at_property_in(
                    source,
                    j + 1,
                    close_brace.saturating_sub(1),
                    f,
                );
            }
            i = close_brace;
        } else {
            if let Some(colon_idx) = first_colon
                && colon_idx < j
            {
                let raw_prop = &source[stmt_start..colon_idx];
                let trimmed_start = raw_prop.trim_start();
                let prop_lead_ws = raw_prop.len() - trimmed_start.len();
                let prop = trim_trailing_ws_and_comments(trimmed_start);
                let prop_start = stmt_start + prop_lead_ws;

                if !prop.is_empty()
                    && !prop.starts_with('@')
                    && !prop.chars().any(char::is_whitespace)
                {
                    let raw_val = &source[colon_idx + 1..j];
                    let val_lead_ws = raw_val.len() - raw_val.trim_start().len();
                    let value = raw_val.trim();
                    let value_start = colon_idx + 1 + val_lead_ws;
                    f(CustomPropertyStmt::Declaration {
                        prop,
                        prop_start,
                        value,
                        value_start,
                    });
                }
            }
            i = if j < end { j + 1 } else { end };
        }
    }
}

/// Scans declaration values in `source` (including preprocessor variable declarations)
/// for valid 3-, 4-, 6-, and 8-digit hex color word tokens outside `url(...)` arguments,
/// invoking `on_hex(word, span)` for each match.
pub fn for_each_hex_color_in_declarations<'a>(
    source: &'a str,
    mut on_hex: impl FnMut(&'a str, Span),
) {
    if !source.contains('#') {
        return;
    }
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut pos = 0usize;
    let mut paren_depth = 0usize;
    let mut colon_pos: Option<usize> = None;
    let mut at_stmt_start = true;
    let mut is_at_rule_stmt = false;

    while pos < len {
        let b = bytes[pos];
        if b.is_ascii_whitespace() {
            pos += 1;
            continue;
        }
        if b == b'\\' {
            at_stmt_start = false;
            pos = (pos + 2).min(len);
            continue;
        }
        if let Some(next) =
            skip_any_comment(bytes, pos, len).or_else(|| skip_comment_or_string(bytes, pos, len))
        {
            if matches!(b, b'"' | b'\'') {
                at_stmt_start = false;
            }
            pos = next;
            continue;
        }
        if at_stmt_start && paren_depth == 0 {
            is_at_rule_stmt = b == b'@';
            at_stmt_start = false;
        }
        if b == b'(' {
            paren_depth += 1;
            pos += 1;
            continue;
        }
        if b == b')' {
            paren_depth = paren_depth.saturating_sub(1);
            pos += 1;
            continue;
        }
        if paren_depth == 0 {
            if b == b':' && colon_pos.is_none() && !is_at_rule_stmt {
                colon_pos = Some(pos);
                pos += 1;
                continue;
            }
            if b == b'{' {
                if pos > 0
                    && bytes[pos - 1] == b'#'
                    && let Some(next) = skip_interpolation_brace(bytes, pos, len)
                {
                    pos = next;
                    continue;
                }
                colon_pos = None;
                at_stmt_start = true;
                is_at_rule_stmt = false;
                pos += 1;
                continue;
            }
            if b == b';' || b == b'}' {
                if let Some(colon) = colon_pos {
                    scan_hex_colors_in_value_range(source, colon + 1, pos, &mut on_hex);
                }
                colon_pos = None;
                at_stmt_start = true;
                is_at_rule_stmt = false;
                pos += 1;
                continue;
            }
        }
        pos += 1;
    }

    if let Some(colon) = colon_pos {
        scan_hex_colors_in_value_range(source, colon + 1, len, &mut on_hex);
    }
}

fn scan_hex_colors_in_value_range<'a>(
    source: &'a str,
    val_start: usize,
    val_end: usize,
    on_hex: &mut impl FnMut(&'a str, Span),
) {
    let bytes = source.as_bytes();
    let mut i = val_start;
    while i < val_end {
        let b = bytes[i];
        if b.is_ascii_whitespace() || matches!(b, b',' | b':' | b'(' | b')' | b';') {
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < val_end && bytes[i + 1] == b'*' {
            i = skip_comment(&bytes[..val_end], i);
            continue;
        }
        if b == b'/'
            && i + 1 < val_end
            && bytes[i + 1] == b'/'
            && (i == val_start || bytes[i - 1] != b':')
        {
            i += 2;
            while i < val_end && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' {
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            i = skip_quoted(&bytes[..val_end], i);
            continue;
        }
        let word_start = i;
        while i < val_end {
            let cur = bytes[i];
            if cur == b'\\' {
                i = (i + 2).min(val_end);
                continue;
            }
            if cur == b'#'
                && i + 1 < val_end
                && bytes[i + 1] == b'{'
                && let Some(next) = skip_interpolation_brace(bytes, i + 1, val_end)
            {
                i = next;
                continue;
            }
            if cur.is_ascii_whitespace()
                || matches!(
                    cur,
                    b',' | b'/' | b'(' | b')' | b'{' | b'}' | b';' | b':' | b'"' | b'\''
                )
            {
                break;
            }
            i += 1;
        }
        let word_end = i;
        if word_start == word_end {
            i += 1;
            continue;
        }
        let word = &source[word_start..word_end];
        if word_end < val_end && bytes[word_end] == b'(' {
            if word.eq_ignore_ascii_case("url") {
                i = find_matching_paren_in_range(bytes, word_end, val_end)
                    .map_or(val_end, |close| close + 1);
            } else {
                i = word_end + 1;
            }
            continue;
        }
        if crate::utils::is_valid_hex(word) {
            on_hex(
                word,
                Span {
                    start: word_start as u32,
                    end: word_end as u32,
                },
            );
        }
    }
}

#[must_use]
fn find_matching_paren_in_range(bytes: &[u8], open_paren_pos: usize, len: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut pos = open_paren_pos;
    while pos < len {
        let b = bytes[pos];
        if b == b'\\' {
            pos = (pos + 2).min(len);
            continue;
        }
        if b == b'/' && pos + 1 < len && bytes[pos + 1] == b'*' {
            pos = skip_comment(&bytes[..len], pos);
            continue;
        }
        if b == b'/'
            && pos + 1 < len
            && bytes[pos + 1] == b'/'
            && (pos == open_paren_pos || bytes[pos - 1] != b':')
        {
            pos += 2;
            while pos < len && bytes[pos] != b'\n' {
                pos += 1;
            }
            continue;
        }
        if b == b'"' || b == b'\'' {
            pos = skip_quoted(&bytes[..len], pos);
            continue;
        }
        if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(pos);
            }
        }
        pos += 1;
    }
    None
}

/// A parsed `postcss-value-parser` word or function node with byte offsets relative
/// to the declaration value slice.
#[derive(Debug, Clone)]
pub enum ValueNode {
    /// A `word` node with byte offsets `start..end` in the declaration value slice.
    Word {
        /// Start byte offset in the declaration value slice.
        start: usize,
        /// End byte offset in the declaration value slice.
        end: usize,
    },
    /// A `function` node (including unnamed parenthesized blocks) and its child nodes.
    Function {
        /// Start byte offset of the function name in the declaration value slice.
        name_start: usize,
        /// End byte offset of the function name in the declaration value slice.
        name_end: usize,
        /// Start byte offset of the full function expression in the declaration value slice.
        full_start: usize,
        /// End byte offset of the full function expression in the declaration value slice.
        full_end: usize,
        /// Child nodes inside the function's parentheses.
        children: Vec<ValueNode>,
    },
}

/// Parses a declaration value string into a tree of [`ValueNode`] items.
#[must_use]
pub fn parse_declaration_value_nodes(s: &str) -> Vec<ValueNode> {
    let bytes = s.as_bytes();
    let (nodes, _) = parse_declaration_value_slice(s, bytes, 0, bytes.len(), false);
    nodes
}

#[inline]
#[must_use]
fn skip_escape_bounded(s: &str, i: usize, limit: usize) -> usize {
    if i + 1 >= limit {
        return limit;
    }
    let next_char_len = s[i + 1..limit].chars().next().map_or(1, char::len_utf8);
    (i + 1 + next_char_len).min(limit)
}

fn parse_declaration_value_slice(
    s: &str,
    bytes: &[u8],
    mut i: usize,
    limit: usize,
    stop_at_close_paren: bool,
) -> (Vec<ValueNode>, usize) {
    let mut nodes = Vec::new();
    while i < limit {
        let b = bytes[i];
        if stop_at_close_paren && b == b')' {
            return (nodes, i + 1);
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
            let (children, next_i) = parse_declaration_value_slice(s, bytes, i + 1, limit, true);
            nodes.push(ValueNode::Function {
                name_start: full_start,
                name_end: full_start,
                full_start,
                full_end: next_i,
                children,
            });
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
            if func_name.to_ascii_lowercase().ends_with("url") {
                let (children, next_i) = parse_url_value_args(s, bytes, i + 1, limit);
                nodes.push(ValueNode::Function {
                    name_start: word_start,
                    name_end: word_end,
                    full_start: word_start,
                    full_end: next_i,
                    children,
                });
                i = next_i;
            } else {
                let (children, next_i) =
                    parse_declaration_value_slice(s, bytes, i + 1, limit, true);
                nodes.push(ValueNode::Function {
                    name_start: word_start,
                    name_end: word_end,
                    full_start: word_start,
                    full_end: next_i,
                    children,
                });
                i = next_i;
            }
        } else if word_end > word_start {
            nodes.push(ValueNode::Word {
                start: word_start,
                end: word_end,
            });
        } else {
            i += 1;
        }
    }
    (nodes, i)
}

fn parse_url_value_args(
    s: &str,
    bytes: &[u8],
    mut i: usize,
    limit: usize,
) -> (Vec<ValueNode>, usize) {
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
        return (Vec::new(), end);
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
    let mut children = Vec::new();
    if arg_end > arg_start {
        children.push(ValueNode::Word {
            start: arg_start,
            end: arg_end,
        });
    }
    (children, next_i)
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
        let lower = decl_raw[start..end].trim().to_ascii_lowercase();
        if !crate::utils::syntax::is_standard_syntax_url(&lower) {
            return;
        }
        let unquoted = lower.trim_matches(['\'', '"']);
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

/// Extracts a list of strings from a primary JSON string or array of strings option.
#[must_use]
pub fn parse_primary_strings(value: &serde_json::Value) -> Vec<String> {
    match value {
        serde_json::Value::String(s) => vec![s.clone()],
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect(),
        _ => Vec::new(),
    }
}

/// Finds the byte range `(start, end)` of the attribute operator inside `(block_start, block_end)`.
#[must_use]
fn selector_attribute_operator(
    selector: &str,
    (start, end): (usize, usize),
) -> Option<(usize, usize)> {
    let block_raw = &selector[..end];
    let bytes = block_raw.as_bytes();
    let mut i = start;

    while i < end {
        match bytes[i] {
            b'\\' => i = skip_escape(block_raw, i),
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'/' if i + 1 < end && bytes[i + 1] == b'*' => i = skip_comment(bytes, i),
            b'~' | b'|' | b'^' | b'$' | b'*' if i + 1 < end && bytes[i + 1] == b'=' => {
                return Some((i, i + 2));
            }
            b'=' => return Some((i, i + 1)),
            _ => i += 1,
        }
    }
    None
}

/// Extracts the byte range `(start, end)` of the `qualifiedAttribute` name inside
/// an attribute selector block `(block_start, block_end)`.
#[must_use]
fn selector_attribute_name(selector: &str, (start, end): (usize, usize)) -> Option<(usize, usize)> {
    let block_raw = &selector[..end];
    let bytes = block_raw.as_bytes();
    let mut i = start;

    while i < end {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
        } else if i + 1 < end && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i = skip_comment(bytes, i);
        } else {
            break;
        }
    }

    let name_start = i;
    while i < end {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(block_raw, i);
            continue;
        }
        if b == b'/' && i + 1 < end && bytes[i + 1] == b'*' {
            break;
        }
        if b == b'*' && i == name_start && i + 1 < end && bytes[i + 1] == b'|' {
            i += 2;
            continue;
        }
        if b == b'|' {
            if i + 1 < end && bytes[i + 1] == b'=' {
                break;
            }
            i += 1;
            continue;
        }
        if b.is_ascii_whitespace() || matches!(b, b'~' | b'^' | b'$' | b'*' | b'=') {
            break;
        }
        i += 1;
    }

    (i > name_start).then_some((name_start, i))
}

/// Calls `f(operator, span)` for every attribute selector operator in a standard CSS selector.
pub fn for_each_selector_attribute_operator(
    selector_raw: &str,
    selector_start: u32,
    mut f: impl FnMut(&str, Span),
) {
    if selector_raw.trim_end().ends_with(':')
        || !crate::utils::syntax::is_standard_syntax_selector(selector_raw)
    {
        return;
    }
    for block in crate::utils::syntax::selector_attribute_blocks(selector_raw) {
        if let Some((start, end)) = selector_attribute_operator(selector_raw, block) {
            f(
                &selector_raw[start..end],
                Span {
                    start: selector_start + start as u32,
                    end: selector_start + end as u32,
                },
            );
        }
    }
}

/// Calls `f(name, span)` for every attribute selector name in a standard CSS selector.
pub fn for_each_selector_attribute_name(
    selector_raw: &str,
    selector_start: u32,
    mut f: impl FnMut(&str, Span),
) {
    if selector_raw.trim_end().ends_with(':')
        || !crate::utils::syntax::is_standard_syntax_selector(selector_raw)
    {
        return;
    }
    for block in crate::utils::syntax::selector_attribute_blocks(selector_raw) {
        if let Some((start, end)) = selector_attribute_name(selector_raw, block) {
            f(
                &selector_raw[start..end],
                Span {
                    start: selector_start + start as u32,
                    end: selector_start + end as u32,
                },
            );
        }
    }
}

/// Calls `f(feature_name, span)` for every media feature name in an `@media` at-rule,
/// including features nested inside parenthesized media conditions `((a) and (b))`.
pub fn for_each_at_rule_media_feature_name<'a>(
    source: &'a str,
    at_rule: &AtRule<'_>,
    mut f: impl FnMut(&'a str, Span),
) {
    if !at_rule.name.name.eq_ignore_ascii_case("media") {
        return;
    }
    let Some(prelude) = at_rule_prelude_span(source, at_rule) else {
        return;
    };
    let params = &source[prelude.start as usize..prelude.end as usize];
    let tokens = tokenize_value(
        params,
        Span {
            start: 0,
            end: params.len() as u32,
        },
    );
    let mut stack: Vec<(usize, bool, bool)> = Vec::new();
    let mut leaf_groups: Vec<(usize, usize)> = Vec::new();
    let mut had_nested = false;

    for tok in &tokens {
        match tok.kind {
            ValueTokenKind::Function => stack.push((tok.span.start as usize, false, false)),
            ValueTokenKind::Other if tok.raw == "(" => {
                if let Some(parent) = stack.last_mut()
                    && parent.1
                {
                    parent.2 = true;
                    had_nested = true;
                }
                stack.push((tok.span.start as usize, true, false));
            }
            ValueTokenKind::CloseParen => {
                if let Some((open_byte, is_plain, has_child_plain)) = stack.pop()
                    && is_plain
                    && !has_child_plain
                {
                    leaf_groups.push((open_byte, tok.span.end as usize));
                }
            }
            _ => {}
        }
    }

    if !had_nested {
        for (start, end) in crate::utils::syntax::media_feature_names(params) {
            f(
                &params[start..end],
                Span {
                    start: prelude.start + start as u32,
                    end: prelude.start + end as u32,
                },
            );
        }
        return;
    }

    for (g_start, g_end) in leaf_groups {
        for (s, e) in crate::utils::syntax::media_feature_names(&params[g_start..g_end]) {
            let start = g_start + s;
            let end = g_start + e;
            f(
                &params[start..end],
                Span {
                    start: prelude.start + start as u32,
                    end: prelude.start + end as u32,
                },
            );
        }
    }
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
    for token in tokenize_value(source, value_span) {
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

/// Extracts a list of lowercase strings from a JSON string or array of strings.
#[must_use]
pub fn parse_primary_strings_lower(value: &serde_json::Value) -> Vec<String> {
    match value {
        serde_json::Value::String(s) => vec![s.to_ascii_lowercase()],
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_ascii_lowercase))
            .collect(),
        _ => Vec::new(),
    }
}

/// Parses a secondary option object mapping lowercase unit names to [`crate::utils::OptionMatcher`] lists.
#[must_use]
pub fn parse_unit_ignore_map(
    secondary: Option<&serde_json::Map<String, serde_json::Value>>,
    key: &str,
) -> Vec<(String, Vec<crate::utils::OptionMatcher>)> {
    let Some(obj) = secondary
        .and_then(|m| m.get(key))
        .and_then(serde_json::Value::as_object)
    else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(obj.len());
    for (unit, val) in obj {
        let mut matchers = Vec::new();
        match val {
            serde_json::Value::String(s) => {
                matchers.push(crate::utils::OptionMatcher::parse(s));
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    if let Some(s) = item.as_str() {
                        matchers.push(crate::utils::OptionMatcher::parse(s));
                    }
                }
            }
            _ => {}
        }
        out.push((unit.to_ascii_lowercase(), matchers));
    }
    out
}

/// Returns `true` if `target` matches any pattern configured for `unit` (case-insensitively) in `map`.
#[must_use]
pub fn unit_ignore_map_matches(
    map: &[(String, Vec<crate::utils::OptionMatcher>)],
    unit: &str,
    target: &str,
) -> bool {
    map.iter()
        .filter(|(u, _)| u.eq_ignore_ascii_case(unit))
        .any(|(_, ms)| crate::utils::options_matches(ms, target))
}

/// Calls `f(unit, unit_span)` for every standard dimension or percentage token in `tokens`,
/// skipping `url(...)` and any function matching `ignore_functions`.
pub fn for_each_value_token_unit<'a>(
    tokens: &[ValueToken<'a>],
    ignore_functions: &[crate::utils::OptionMatcher],
    extend_closing_delims: bool,
    mut f: impl FnMut(&'a str, Span),
) {
    let mut depth = 0usize;
    let mut skip_from: Option<usize> = None;

    for (i, token) in tokens.iter().enumerate() {
        match token.kind {
            ValueTokenKind::Function => {
                depth += 1;
                if skip_from.is_none() {
                    let name = token
                        .raw
                        .strip_suffix('(')
                        .unwrap_or(token.raw)
                        .to_ascii_lowercase();
                    if name == "url" || crate::utils::options_matches(ignore_functions, &name) {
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
                    for next in &tokens[i + 1..] {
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

/// Parses a primary option object mapping property patterns to lowercase unit lists.
#[must_use]
pub fn parse_property_unit_entries(
    primary: &serde_json::Value,
) -> Option<Vec<(crate::utils::OptionMatcher, Vec<String>)>> {
    let object = primary.as_object()?;
    let mut entries = Vec::with_capacity(object.len());
    for (key, value) in object {
        let mut units = Vec::new();
        match value {
            serde_json::Value::String(s) => units.push(s.to_ascii_lowercase()),
            serde_json::Value::Array(items) => {
                for item in items {
                    let s = item.as_str()?;
                    units.push(s.to_ascii_lowercase());
                }
            }
            _ => return None,
        }
        entries.push((crate::utils::OptionMatcher::parse(key), units));
    }
    Some(entries)
}

/// Strips a trailing IE CSS hack suffix (`\0`, `\9`, etc.) from a unit slice.
#[inline]
#[must_use]
fn strip_hack_unit(unit: &str) -> &str {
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
fn extend_hack_span(source: &str, max_end: u32, span: Span) -> Span {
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
    let tokens = tokenize_value(source, value_span);
    let mut depth = 0usize;
    let mut skip_from: Option<usize> = None;

    for token in &tokens {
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

/// Calls `f(span, raw_pseudo, pseudo_name)` for each pseudo-class (`:hover`,
/// `:not(...)`, etc., excluding `::` pseudo-elements) in a raw selector slice
/// starting at `base`.
pub fn for_each_selector_pseudo_class<'a>(
    raw: &'a str,
    base: u32,
    mut f: impl FnMut(Span, &'a str, &'a str),
) {
    for (value_start, value_end, name_start, name_end, is_element) in
        crate::utils::syntax::selector_pseudos(raw)
    {
        if is_element {
            continue;
        }
        let span = Span {
            start: base + value_start as u32,
            end: base + value_end as u32,
        };
        f(
            span,
            &raw[value_start..value_end],
            &raw[name_start..name_end],
        );
    }
}

/// Calls `f(span, raw_pseudo, pseudo_name)` for each pseudo-class in a
/// standard `@page` at-rule prelude.
pub fn for_each_at_page_pseudo_class<'a>(
    source: &'a str,
    at_rule: &AtRule<'a>,
    f: impl FnMut(Span, &'a str, &'a str),
) {
    if !at_rule.name.name.eq_ignore_ascii_case("page")
        || !crate::utils::is_standard_syntax_at_rule(source, at_rule)
    {
        return;
    }
    let Some(prelude) = crate::utils::at_rule_prelude_span(source, at_rule) else {
        return;
    };
    let raw = &source[prelude.start as usize..prelude.end as usize];
    for_each_selector_pseudo_class(raw, prelude.start, f);
}

/// Calls `f(span, raw_pseudo, pseudo_name)` for each `::` pseudo-element in a
/// standard qualified rule selector (including inside functional pseudo-classes
/// such as `:not(::selection)`).
pub fn for_each_rule_pseudo_element<'a>(
    source: &'a str,
    rule: &QualifiedRule<'a>,
    mut f: impl FnMut(Span, &'a str, &'a str),
) {
    let span = rule.selector.span;
    let raw = &source[span.start as usize..span.end as usize];
    if !raw.contains("::") || !crate::utils::is_standard_syntax_rule(source, rule) {
        return;
    }
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = skip_comment(bytes, i);
            continue;
        }
        if matches!(bytes[i], b'\'' | b'"') {
            i = skip_quoted(bytes, i);
            continue;
        }
        if bytes[i] == b'#' && i + 1 < len && bytes[i + 1] == b'{' {
            i = skip_braces(raw, i + 1);
            continue;
        }
        if bytes[i] == b':' && i + 1 < len && bytes[i + 1] == b':' {
            let value_start = i;
            let name_start = i + 2;
            if name_start + 1 < len && bytes[name_start] == b'#' && bytes[name_start + 1] == b'{' {
                i = skip_braces(raw, name_start + 1);
                continue;
            }
            let mut name_end = name_start;
            while name_end < len {
                let b = bytes[name_end];
                if b == b'\\' {
                    name_end = skip_escape(raw, name_end);
                } else if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b >= 0x80 {
                    name_end += 1;
                } else {
                    break;
                }
            }
            if name_end == name_start {
                i += 2;
                continue;
            }
            if name_end + 1 < len && bytes[name_end] == b'#' && bytes[name_end + 1] == b'{' {
                i = skip_braces(raw, name_end + 1);
                continue;
            }
            let value_end = if name_end < len && bytes[name_end] == b'(' {
                skip_parens(raw, name_end)
            } else {
                name_end
            };
            let pseudo_span = Span {
                start: span.start + value_start as u32,
                end: span.start + value_end as u32,
            };
            f(
                pseudo_span,
                &raw[value_start..value_end],
                &raw[name_start..name_end],
            );
            i = value_end;
            continue;
        }
        i += 1;
    }
}

/// Extracts the standard CSS property name and its span from a declaration,
/// excluding preprocessor variables (`$scss`, `namespace.$scss`, `@less`),
/// interpolations, and Less property merges (`transform+:`, `transform+_:`).
#[must_use]
pub fn standard_declaration_property<'a>(
    source: &'a str,
    decl: &'a Declaration<'a>,
) -> Option<(&'a str, Span)> {
    let prop = crate::utils::ident_name(&decl.name)?;
    if !crate::utils::syntax::is_standard_syntax_property(prop) || prop.contains(".$") {
        return None;
    }
    let name_span = decl.name.span();
    let after_name = source[name_span.end as usize..decl.span.end as usize].trim_start();
    if after_name.starts_with('+') {
        return None;
    }
    Some((prop, name_span))
}

/// Parses a primary option object mapping property names or `/regex/` patterns
/// to one or more `OptionMatcher` values (`String` or `Array` of `String`s).
#[must_use]
pub fn parse_property_matcher_entries(
    primary: &serde_json::Value,
) -> Option<
    Vec<(
        crate::utils::OptionMatcher,
        Vec<crate::utils::OptionMatcher>,
    )>,
> {
    let object = primary.as_object()?;
    let mut entries = Vec::with_capacity(object.len());
    for (key, value) in object {
        let mut matchers = Vec::new();
        match value {
            serde_json::Value::String(s) => matchers.push(crate::utils::OptionMatcher::parse(s)),
            serde_json::Value::Array(items) => {
                matchers.reserve(items.len());
                for item in items {
                    let s = item.as_str()?;
                    matchers.push(crate::utils::OptionMatcher::parse(s));
                }
            }
            _ => return None,
        }
        entries.push((crate::utils::OptionMatcher::parse(key), matchers));
    }
    Some(entries)
}

/// Evaluates a declaration's property and value against configured
/// `(property_matcher, value_matchers)` entries.
///
/// When `is_allowed_list` is `true`, returns `Some((prop, value, value_span))`
/// if at least one property entry matches `prop` and none of the matching
/// entries' value matchers match `value`.
/// When `is_allowed_list` is `false`, returns `Some((prop, value, value_span))`
/// if any matching property entry has a value matcher that matches `value`.
#[must_use]
pub fn check_declaration_property_value<'a>(
    source: &'a str,
    decl: &'a Declaration<'a>,
    entries: &[(
        crate::utils::OptionMatcher,
        Vec<crate::utils::OptionMatcher>,
    )],
    is_allowed_list: bool,
) -> Option<(&'a str, &'a str, Span)> {
    let prop = crate::utils::ident_name(&decl.name)?;
    let mut cached_value = None;
    let mut matched_prop = false;
    for (key, values) in entries {
        if !key.is_match(prop) {
            continue;
        }
        matched_prop = true;
        let (value_span, value) = match cached_value {
            Some(pair) => pair,
            None => {
                let span = crate::utils::decl_value_span(source, decl)?;
                let pair = (span, &source[span.start as usize..span.end as usize]);
                cached_value = Some(pair);
                pair
            }
        };
        if values.iter().any(|matcher| matcher.is_match(value)) {
            return if is_allowed_list {
                None
            } else {
                Some((prop, value, value_span))
            };
        }
    }
    if is_allowed_list && matched_prop {
        cached_value.map(|(value_span, value)| (prop, value, value_span))
    } else {
        None
    }
}

/// Skips a `/* ... */` block comment starting at `pos` within `..limit`.
#[inline]
#[must_use]
pub fn skip_block_comment_bounded(bytes: &[u8], pos: usize, limit: usize) -> usize {
    skip_comment(&bytes[..limit.min(bytes.len())], pos)
}

/// Skips a `// ...` single-line comment starting at `pos` within `..limit`.
#[inline]
#[must_use]
pub fn skip_line_comment_bounded(bytes: &[u8], mut pos: usize, limit: usize) -> usize {
    pos = (pos + 2).min(limit);
    while pos < limit && bytes[pos] != b'\n' {
        pos += 1;
    }
    pos
}

/// Skips a quoted string literal starting at `pos` within `..limit`.
#[inline]
#[must_use]
pub fn skip_string_bounded(bytes: &[u8], pos: usize, limit: usize) -> usize {
    skip_quoted(&bytes[..limit.min(bytes.len())], pos)
}

/// If `pos` starts a block comment (`/*`), a non-URL single-line comment (`//`),
/// or a quoted string (`"` or `'`), returns the byte index immediately after it.
#[inline]
#[must_use]
pub fn skip_comment_or_string_bounded(
    bytes: &[u8],
    pos: usize,
    start: usize,
    limit: usize,
) -> Option<usize> {
    let b = bytes[pos];
    if b == b'/' && pos + 1 < limit && bytes[pos + 1] == b'*' {
        return Some(skip_block_comment_bounded(bytes, pos, limit));
    }
    if b == b'/'
        && pos + 1 < limit
        && bytes[pos + 1] == b'/'
        && (pos == start || bytes[pos - 1] != b':')
    {
        return Some(skip_line_comment_bounded(bytes, pos, limit));
    }
    if b == b'"' || b == b'\'' {
        return Some(skip_string_bounded(bytes, pos, limit));
    }
    None
}

/// Advances past ASCII whitespace, `/* ... */` block comments, and `// ...`
/// line comments within `..limit`.
#[must_use]
pub fn skip_ws_and_comments_bounded(bytes: &[u8], mut pos: usize, limit: usize) -> usize {
    while pos < limit {
        let b = bytes[pos];
        if b.is_ascii_whitespace() {
            pos += 1;
            continue;
        }
        if b == b'/' && pos + 1 < limit && bytes[pos + 1] == b'*' {
            pos = skip_block_comment_bounded(bytes, pos, limit);
            continue;
        }
        if b == b'/' && pos + 1 < limit && bytes[pos + 1] == b'/' {
            pos = skip_line_comment_bounded(bytes, pos, limit);
            continue;
        }
        break;
    }
    pos
}

/// Finds the matching `)` for an opening `(` at `open_paren_pos` within `..limit`.
#[must_use]
pub fn find_matching_paren_bounded(
    bytes: &[u8],
    open_paren_pos: usize,
    limit: usize,
) -> Option<usize> {
    let mut depth: usize = 0;
    let mut pos = open_paren_pos;
    while pos < limit {
        let b = bytes[pos];
        if b == b'\\' {
            pos = (pos + 2).min(limit);
            continue;
        }
        if let Some(next) = skip_comment_or_string_bounded(bytes, pos, open_paren_pos, limit) {
            pos = next;
            continue;
        }
        if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(pos);
            }
        }
        pos += 1;
    }
    None
}

/// Finds the matching `}` for an opening `{` at `open_brace_pos` within `..limit`.
#[must_use]
pub fn find_matching_brace_bounded(
    bytes: &[u8],
    open_brace_pos: usize,
    limit: usize,
) -> Option<usize> {
    let mut depth: u32 = 0;
    let mut pos = open_brace_pos;
    while pos < limit {
        if let Some(next) = skip_comment_or_string_bounded(bytes, pos, 0, limit) {
            pos = next;
            continue;
        }
        let b = bytes[pos];
        if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(pos);
            }
        }
        pos += 1;
    }
    None
}

/// Returns `true` if `b` can start a CSS identifier.
#[inline]
#[must_use]
pub const fn is_css_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'-' || b >= 0x80
}

/// Returns `true` if `b` can continue a CSS identifier.
#[inline]
#[must_use]
pub const fn is_css_ident_char(b: u8) -> bool {
    is_css_ident_start(b) || b.is_ascii_digit()
}

/// Returns `true` if `b` immediately before an identifier means the identifier
/// is part of a larger `postcss-value-parser` word (such as `module.rgba(...)`,
/// `$rgba(...)`, `#rgba(...)`, or `10rgb(...)`).
#[inline]
#[must_use]
pub const fn is_word_prefix_char(b: u8) -> bool {
    is_css_ident_char(b) || matches!(b, b'.' | b'#' | b'$' | b'@' | b'\\')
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

/// Computes the trimmed span and slice of a selector (`getStrippedSelectorSource`).
#[must_use]
pub fn strip_selector_span(source: &str, span: Span) -> (Span, &str) {
    let raw = &source[span.start as usize..span.end as usize];
    let trimmed_start = raw.trim_start();
    let leading = raw.len() - trimmed_start.len();
    let trimmed = trimmed_start.trim_end();
    let new_start = span.start + leading as u32;
    let new_end = new_start + trimmed.len() as u32;
    (
        Span {
            start: new_start,
            end: new_end,
        },
        trimmed,
    )
}

/// Calls `f(stripped_span, selector_str)` for each non-interpolated complex
/// selector in `rule` when the rule's selector list is standard syntax and not
/// a custom property set (`--foo: {}`).
pub fn for_each_non_interpolated_selector<'a>(
    source: &'a str,
    rule: &'a QualifiedRule<'a>,
    mut f: impl FnMut(Span, &'a str),
) {
    let prelude_raw = &source[rule.selector.span.start as usize..rule.selector.span.end as usize];
    if prelude_raw.trim_end().ends_with(':')
        || crate::utils::syntax::has_interpolation(prelude_raw)
        || !crate::utils::syntax::is_standard_syntax_selector(prelude_raw)
    {
        return;
    }
    for sel in &rule.selector.selectors {
        let (stripped_span, selector_str) = strip_selector_span(source, sel.span);
        if !crate::utils::syntax::has_interpolation(selector_str) {
            f(stripped_span, selector_str);
        }
    }
}

/// Replaces block comments and string literals in `s` with spaces while
/// preserving backslash escape sequences.
#[must_use]
pub fn strip_selector_comments_and_strings(s: &str) -> String {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;
    while i < len {
        if bytes[i] == b'\\' {
            let next = skip_escape(s, i);
            out.push_str(&s[i..next]);
            i = next;
            continue;
        }
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            out.push(' ');
            i = skip_comment(bytes, i);
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            out.push(' ');
            i += 1;
            while i < len && bytes[i] != quote {
                if bytes[i] == b'\\' {
                    i = skip_escape(s, i);
                } else {
                    i += 1;
                }
            }
            i = (i + 1).min(len);
            continue;
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Skips a bracketed attribute selector `[...]` starting at `open_bracket_idx`
/// in `s`, respecting nested brackets and backslash escapes.
#[must_use]
pub fn skip_selector_attribute_brackets(s: &str, open_bracket_idx: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = open_bracket_idx + 1;
    let mut depth = 1usize;
    while i < len && depth > 0 {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if bytes[i] == b'[' {
            depth += 1;
        } else if bytes[i] == b']' {
            depth -= 1;
        }
        i += 1;
    }
    i
}

/// Advances past a CSS identifier starting at `start` in `s`, respecting
/// backslash escape sequences.
#[must_use]
pub fn skip_ident_with_escapes(s: &str, start: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = start;
    while i < len {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
        } else if is_css_ident_char(bytes[i]) {
            i += 1;
        } else {
            break;
        }
    }
    i
}

/// Finds the matching `)` for the `(` at `open_pos` in `s`, respecting
/// backslash escapes, or returns `s.len()` if unclosed.
#[must_use]
pub fn find_matching_paren_escaped(s: &str, open_pos: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = open_pos + 1;
    let mut depth = 1usize;
    while i < len {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if bytes[i] == b'(' {
            depth += 1;
        } else if bytes[i] == b')' {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
        i += 1;
    }
    len
}

/// Finds the matching `}` for the `{` at `open_pos` in `s`, respecting
/// backslash escapes, or returns `s.len()` if unclosed.
#[must_use]
pub fn find_matching_brace_escaped(s: &str, open_pos: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = open_pos + 1;
    let mut depth = 1usize;
    while i < len {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if bytes[i] == b'{' {
            depth += 1;
        } else if bytes[i] == b'}' {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
        i += 1;
    }
    len
}

/// Splits `s` on top-level commas outside `(...)` and `[...]`, respecting
/// backslash escapes.
#[must_use]
pub fn split_selector_top_level_commas(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut result = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        match b {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b'[' => bracket_depth += 1,
            b']' => bracket_depth = bracket_depth.saturating_sub(1),
            b',' if paren_depth == 0 && bracket_depth == 0 => {
                result.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    result.push(&s[start..len]);
    result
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

/// Structural representation of a plain or range `<media-feature>` inside `( ... )`.
#[derive(Debug, Clone, Copy)]
pub enum ScannedMediaFeature<'t, 'a> {
    /// `<mf-name> : <mf-value>`
    Plain {
        /// The feature name token preceding `:`.
        name_tok: &'t crate::utils::ValueToken<'a>,
        /// The `:` separator token.
        colon_tok: &'t crate::utils::ValueToken<'a>,
    },
    /// `<mf-name> <op> <mf-value>`, `<mf-value> <op> <mf-name>`, or
    /// `<mf-value> <op1> <mf-name> <op2> <mf-value>`.
    Range {
        /// The feature name token.
        name_tok: &'t crate::utils::ValueToken<'a>,
        /// Whether the range uses a single `=` operator.
        exact_operator: bool,
    },
}

/// Parses the tokens inside `( ... )` as a plain or range `<media-feature>`,
/// validating candidate feature name tokens with `is_name` and value slices with `is_value`.
#[must_use]
pub fn scan_plain_or_range_media_feature<'t, 'a>(
    tokens: &'t [crate::utils::ValueToken<'a>],
    is_name: impl Fn(&crate::utils::ValueToken<'a>) -> bool,
    is_value: impl Fn(&[crate::utils::ValueToken<'a>]) -> bool,
) -> Option<ScannedMediaFeature<'t, 'a>> {
    use crate::utils::ValueTokenKind;

    if tokens.is_empty() {
        return None;
    }
    let mut depth = 0usize;
    let mut colons = Vec::new();
    let mut ops: Vec<(usize, usize, &'static str)> = Vec::new();
    let mut i = 0usize;
    while i < tokens.len() {
        let tok = &tokens[i];
        match tok.kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::Other if tok.raw == "(" => {
                if depth == 0 {
                    return None;
                }
                depth += 1;
            }
            ValueTokenKind::CloseParen => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
            }
            ValueTokenKind::Colon if depth == 0 => colons.push(i),
            ValueTokenKind::Other if depth == 0 && matches!(tok.raw, "<" | ">" | "=") => {
                if matches!(tok.raw, "<" | ">")
                    && i + 1 < tokens.len()
                    && tokens[i + 1].kind == ValueTokenKind::Other
                    && tokens[i + 1].raw == "="
                    && tok.span.end == tokens[i + 1].span.start
                {
                    let op = if tok.raw == "<" { "<=" } else { ">=" };
                    ops.push((i, i + 2, op));
                    i += 2;
                    continue;
                }
                if i + 1 < tokens.len()
                    && tokens[i + 1].kind == ValueTokenKind::Other
                    && matches!(tokens[i + 1].raw, "<" | ">" | "=")
                {
                    return None;
                }
                let op = match tok.raw {
                    "<" => "<",
                    ">" => ">",
                    _ => "=",
                };
                ops.push((i, i + 1, op));
            }
            _ => {}
        }
        i += 1;
    }
    if depth != 0 {
        return None;
    }
    if !colons.is_empty() {
        if colons.len() != 1 || !ops.is_empty() || colons[0] != 1 {
            return None;
        }
        let name_tok = &tokens[0];
        let colon_tok = &tokens[1];
        let val_tokens = &tokens[2..];
        if !is_name(name_tok) || !is_value(val_tokens) {
            return None;
        }
        return Some(ScannedMediaFeature::Plain {
            name_tok,
            colon_tok,
        });
    }
    match *ops.as_slice() {
        [(op_start, op_end, op)] => {
            let left = &tokens[..op_start];
            let right = &tokens[op_end..];
            let exact_operator = op == "=";
            if let [name_tok] = left
                && is_name(name_tok)
                && is_value(right)
            {
                return Some(ScannedMediaFeature::Range {
                    name_tok,
                    exact_operator,
                });
            }
            if let [name_tok] = right
                && is_name(name_tok)
                && is_value(left)
            {
                return Some(ScannedMediaFeature::Range {
                    name_tok,
                    exact_operator,
                });
            }
            None
        }
        [(op1_start, op1_end, op1), (op2_start, op2_end, op2)] => {
            let same_dir = (matches!(op1, "<" | "<=") && matches!(op2, "<" | "<="))
                || (matches!(op1, ">" | ">=") && matches!(op2, ">" | ">="));
            if !same_dir {
                return None;
            }
            let left = &tokens[..op1_start];
            let mid = &tokens[op1_end..op2_start];
            let right = &tokens[op2_end..];
            if let [name_tok] = mid
                && is_name(name_tok)
                && is_value(left)
                && is_value(right)
            {
                return Some(ScannedMediaFeature::Range {
                    name_tok,
                    exact_operator: false,
                });
            }
            None
        }
        _ => None,
    }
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

/// Formats the parent selector expression for CSS Nesting substitution, wrapping in `:is(...)`
/// if there are multiple parent selectors or if the single parent selector is complex.
#[must_use]
fn format_parent_selector_expr(parents: &[String]) -> Option<String> {
    if parents.is_empty() {
        return None;
    }
    if parents.len() > 1 {
        return Some(format!(":is({})", parents.join(", ")));
    }
    let only = &parents[0];
    if is_complex_selector_str(only) {
        Some(format!(":is({only})"))
    } else {
        Some(only.clone())
    }
}

/// Returns `true` if `selector` parses as a complex selector containing at least one combinator.
#[must_use]
fn is_complex_selector_str(selector: &str) -> bool {
    use oxc_css_parser::{Allocator, ParserBuilder, ast::SelectorList};

    let allocator = Allocator::default();
    if let Ok(list) = ParserBuilder::new(&allocator, selector)
        .build()
        .parse::<SelectorList>()
    {
        list.selectors.len() != 1 || list.selectors[0].children.len() > 1
    } else {
        true
    }
}

/// Resolves a single child selector `raw` against `parent_expr` by replacing unescaped `&`
/// occurrences outside strings and comments, or prepending `{parent_expr} ` if `&` is absent.
#[must_use]
pub fn resolve_single_nested_selector(raw: &str, parent_expr: &str) -> String {
    use crate::utils::text::{skip_comment, skip_quoted};

    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut last_copy = 0usize;
    let mut out = String::new();
    let mut found_amp = false;
    while i < len {
        match bytes[i] {
            b'\\' => i = skip_escape(raw, i),
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => i = skip_comment(bytes, i),
            b'&' => {
                found_amp = true;
                out.push_str(&raw[last_copy..i]);
                out.push_str(parent_expr);
                i += 1;
                last_copy = i;
            }
            _ => i += 1,
        }
    }
    if found_amp {
        out.push_str(&raw[last_copy..]);
        out
    } else {
        format!("{parent_expr} {raw}")
    }
}

/// Resolves each selector in `rule` against `parent_selectors` according to CSS Nesting
/// (`@csstools/selector-resolve-nested`).
#[must_use]
pub fn resolve_nested_rule_selectors(
    rule: &oxc_css_parser::ast::QualifiedRule<'_>,
    parent_selectors: Option<&[String]>,
    source: &str,
) -> Vec<String> {
    let parent_expr = parent_selectors.and_then(format_parent_selector_expr);
    rule.selector
        .selectors
        .iter()
        .map(|sel| {
            let raw = source[sel.span.start as usize..sel.span.end as usize].trim();
            match &parent_expr {
                None => raw.to_string(),
                Some(parent) => resolve_single_nested_selector(raw, parent),
            }
        })
        .collect()
}

/// Replaces trailing selector commas immediately preceding `{` (with only whitespace or comments
/// in between) with spaces of the same byte length so `oxc_css_parser` can parse rules like
/// `b a, { color: red; }` while preserving all byte offsets.
#[must_use]
pub fn blank_trailing_selector_commas(source: &str) -> Option<String> {
    use crate::utils::text::{skip_comment, skip_quoted};

    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut commas_to_blank = Vec::new();
    let mut i = 0usize;
    while i < len {
        match bytes[i] {
            b'\\' => i = skip_escape(source, i),
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => i = skip_comment(bytes, i),
            b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                i = skip_line_comment_bounded(bytes, i, len);
            }
            b',' => {
                let comma_idx = i;
                let mut j = skip_ws_and_comments_bounded(bytes, i + 1, len);
                while j + 1 < len && bytes[j] == b'/' && bytes[j + 1] == b'/' {
                    j = skip_line_comment_bounded(bytes, j, len);
                    j = skip_ws_and_comments_bounded(bytes, j, len);
                }
                if j < len && bytes[j] == b'{' {
                    commas_to_blank.push(comma_idx);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    if commas_to_blank.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(len);
    let mut last = 0usize;
    for idx in commas_to_blank {
        out.push_str(&source[last..idx]);
        out.push(' ');
        last = idx + 1;
    }
    out.push_str(&source[last..]);
    Some(out)
}

const GENERIC_FONT_FAMILY_KEYWORDS: &[&str] = &[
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

/// Recursively collects all [`AtRule`] nodes in pre-order across `statements`.
#[must_use]
pub fn collect_stylesheet_at_rules<'a>(statements: &'a [Statement<'a>]) -> Vec<&'a AtRule<'a>> {
    fn walk<'a>(out: &mut Vec<&'a AtRule<'a>>, statements: &'a [Statement<'a>]) {
        for st in statements {
            match st {
                Statement::AtRule(at_rule) => {
                    out.push(at_rule);
                    if let Some(block) = &at_rule.block {
                        walk(out, &block.statements);
                    }
                }
                Statement::QualifiedRule(rule) => walk(out, &rule.block.statements),
                Statement::KeyframeBlock(kf) => walk(out, &kf.block.statements),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&mut out, statements);
    out
}

/// Recursively collects all [`Declaration`] nodes in pre-order across `statements`.
#[must_use]
pub fn collect_stylesheet_declarations<'a>(
    statements: &'a [Statement<'a>],
) -> Vec<&'a Declaration<'a>> {
    fn walk<'a>(out: &mut Vec<&'a Declaration<'a>>, statements: &'a [Statement<'a>]) {
        for st in statements {
            match st {
                Statement::Declaration(decl) => out.push(decl),
                Statement::QualifiedRule(rule) => walk(out, &rule.block.statements),
                Statement::AtRule(at_rule) => {
                    if let Some(block) = &at_rule.block {
                        walk(out, &block.statements);
                    }
                }
                Statement::KeyframeBlock(kf) => walk(out, &kf.block.statements),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&mut out, statements);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxc_css_parser::token::CommentKind;

    fn sp(start: u32, end: u32) -> Span {
        Span { start, end }
    }

    type PreludeCase<'a> = (&'a str, &'a str, &'a [(u32, u32, &'a str)]);
    type DeclCase<'a> = (&'a str, &'a [(&'a str, bool, &'a str)]);
    type ItemCase<'a> = (&'a str, Vec<(SelectorItemKind, &'a str, &'a str)>);

    fn whole(s: &str) -> Span {
        sp(0, s.len() as u32)
    }

    fn preludes<'a>(src: &'a str, name: &str) -> Vec<&'a str> {
        scan_at_rule_preludes(src, name)
            .into_iter()
            .map(|(span, raw)| {
                assert_eq!(span.slice(src), raw);
                raw
            })
            .collect()
    }

    #[test]
    fn scan_at_rule_preludes_offsets() {
        let cases: &[PreludeCase] = &[
            ("@media screen { a {} }", "media", &[(7, 13, "screen")]),
            ("@MEDIA print;", "media", &[(7, 12, "print")]),
            ("@media print", "media", &[(7, 12, "print")]),
            (
                "@import 'a.css';\n@import url(b.css) screen;",
                "import",
                &[(8, 15, "'a.css'"), (25, 42, "url(b.css) screen")],
            ),
            ("@media\r\n  print\r\n{}", "media", &[(10, 15, "print")]),
            ("@media-foo x; @media y;", "media", &[(21, 22, "y")]),
            (
                "@font-feature-values Fönt {}",
                "font-feature-values",
                &[(21, 26, "Fönt")],
            ),
            (
                "@media(min-width:1px){}",
                "media",
                &[(6, 21, "(min-width:1px)")],
            ),
        ];
        for (src, name, expected) in cases {
            let got: Vec<_> = scan_at_rule_preludes(src, name)
                .into_iter()
                .map(|(s, raw)| (s.start, s.end, raw))
                .collect();
            assert_eq!(&got, expected, "{src:?}");
        }
    }

    #[test]
    fn scan_at_rule_preludes_skips_and_nesting() {
        let cases: &[(&str, &str, &[&str])] = &[
            ("", "media", &[]),
            ("@media {}", "media", &[]),
            ("@media;", "media", &[]),
            ("@media   ;", "media", &[]),
            ("a {}", "media", &[]),
            ("a { content: '@media x'; } @media y {}", "media", &["y"]),
            (
                "a { content: \"\\\"@media x\"; } @media y {}",
                "media",
                &["y"],
            ),
            ("/* @media x; */ @media y {}", "media", &["y"]),
            ("// @media x\n@media y {}", "media", &["y"]),
            ("@media (a;b) {}", "media", &["(a;b)"]),
            ("@container [x;y] {}", "container", &["[x;y]"]),
            (
                "@supports (content: '{;}') and (a: b) {}",
                "supports",
                &["(content: '{;}') and (a: b)"],
            ),
            ("@media a /* { ; } */ b {}", "media", &["a /* { ; } */ b"]),
            ("@import url(foo.css", "import", &["url(foo.css"]),
            (
                "@media a {} @media b {} @supports c {}",
                "media",
                &["a", "b"],
            ),
            ("a { @media x { b {} } }", "media", &["x"]),
            ("@charset \"UTF-8\";", "charset", &["\"UTF-8\""]),
        ];
        for (src, name, expected) in cases {
            assert_eq!(&preludes(src, name), expected, "{src:?}");
        }
    }

    #[test]
    fn scan_at_rule_preludes_get_at_rule_params() {
        assert_eq!(preludes("@media all {}", "media"), ["all"]);
        assert_eq!(
            preludes("@media all /* foo */ and print {}", "media"),
            ["all /* foo */ and print"]
        );
    }

    #[test]
    fn scan_at_rule_preludes_interpolation() {
        assert_eq!(preludes("@media #{$q} {}", "media"), ["#{$q}"]);
        assert_eq!(preludes("@media @{q} {}", "media"), ["@{q}"]);
        assert_eq!(
            preludes("@media #{map-get($q, x)} {}", "media"),
            ["#{map-get($q, x)}"]
        );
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

    fn comment(start: u32, end: u32) -> Comment<'static> {
        Comment {
            content: "",
            kind: CommentKind::Block,
            span: sp(start, end),
        }
    }

    #[test]
    fn analyze_preceding_gap_positions() {
        let g = analyze_preceding_gap("a {}", &[], 0);
        assert!(g.is_first_in_file && !g.is_first_nested && !g.after_comment && !g.prev_was_block);
        assert_eq!(
            (
                g.newline_count,
                g.gap_start,
                g.indent_start,
                g.indent_slice.as_str()
            ),
            (0, 0, 0, "")
        );

        let g = analyze_preceding_gap("\n\n  a {}", &[], 4);
        assert!(g.is_first_in_file);
        assert_eq!(
            (
                g.newline_count,
                g.gap_start,
                g.indent_start,
                g.indent_slice.as_str()
            ),
            (2, 0, 2, "  ")
        );

        let g = analyze_preceding_gap("a {}\n\nb {}", &[], 6);
        assert!(!g.is_first_in_file && g.prev_was_block && !g.is_first_nested);
        assert_eq!(
            (
                g.newline_count,
                g.gap_start,
                g.indent_start,
                g.prev_statement_head.as_str()
            ),
            (2, 4, 6, "")
        );

        let g = analyze_preceding_gap("a {}\r\n\r\nb {}", &[], 8);
        assert_eq!((g.newline_count, g.gap_start, g.indent_start), (2, 4, 8));

        let src = "a {\n  color: red;\n  top: 0;\n}";
        let g = analyze_preceding_gap(src, &[], 20);
        assert!(!g.is_first_nested && !g.prev_was_block);
        assert_eq!(
            (
                g.newline_count,
                g.gap_start,
                g.indent_start,
                g.indent_slice.as_str(),
                g.prev_statement_head.as_str()
            ),
            (1, 17, 18, "  ", "color")
        );

        let g = analyze_preceding_gap("a {\n\tcolor: red;}", &[], 5);
        assert!(g.is_first_nested && !g.is_first_in_file);
        assert_eq!(
            (
                g.newline_count,
                g.gap_start,
                g.indent_start,
                g.indent_slice.as_str()
            ),
            (1, 3, 4, "\t")
        );

        let g = analyze_preceding_gap("a{b:c}", &[], 2);
        assert!(g.is_first_nested);
        assert_eq!((g.newline_count, g.gap_start, g.indent_start), (0, 2, 2));

        let g = analyze_preceding_gap("a;", &[], 99);
        assert_eq!(
            (g.gap_start, g.indent_start, g.prev_statement_head.as_str()),
            (2, 2, "a")
        );
    }

    #[test]
    fn analyze_preceding_gap_statement_head() {
        let cases: &[(&str, &str)] = &[
            ("@import 'a';\n@import 'b';", "@import"),
            ("$var: 1;\nb", "$var"),
            ("a { color: red;\nb", "color"),
            ("@include foo(a; b);\nx", "@include"),
            ("a {} @use \"x\" as y;\nb", "@use"),
            ("x { --a:b;\n}", "--a"),
            ("x { ;\ny", ""),
        ];
        for (src, head) in cases {
            let node = src.rfind('\n').unwrap() as u32 + 1;
            let g = analyze_preceding_gap(src, &[], node);
            assert_eq!(g.prev_statement_head, *head, "{src:?}");
        }
    }

    #[test]
    fn analyze_preceding_gap_after_comment() {
        let src = "/* c */\nfoo {}";
        let g = analyze_preceding_gap(src, &[comment(0, 7)], 8);
        assert!(g.after_comment && !g.is_first_in_file);
        assert_eq!(g.gap_start, 7);

        let src = "/*a*/ x; /*b*/\ny";
        assert!(analyze_preceding_gap(src, &[comment(0, 5), comment(9, 14)], 15).after_comment);
        let src = "/*a*/ x;\ny";
        assert!(!analyze_preceding_gap(src, &[comment(0, 5)], 9).after_comment);
        let src = "x; /*a*/y";
        assert!(analyze_preceding_gap(src, &[comment(3, 8)], 8).after_comment);
        assert!(!analyze_preceding_gap("/*a*/", &[comment(0, 5)], 0).after_comment);
    }

    #[test]
    fn analyze_preceding_gap_is_after_comment() {
        let src = "\n      /* comment */\n      foo {}\n    ";
        let c = comment(7, 20);
        assert_eq!(c.span.slice(src), "/* comment */");
        assert!(analyze_preceding_gap(src, &[c], src.find("foo").unwrap() as u32).after_comment);

        let src = "\n      /* comment\n         and more comment */\n      foo {}\n    ";
        let start = src.find("/*").unwrap() as u32;
        let end = src.find("*/").unwrap() as u32 + 2;
        assert!(
            analyze_preceding_gap(src, &[comment(start, end)], src.find("foo").unwrap() as u32)
                .after_comment
        );

        let src = "\n      bar {}\n      foo {}\n    ";
        assert!(!analyze_preceding_gap(src, &[], src.find("foo").unwrap() as u32).after_comment);

        let src = "\n      foo {}\n    ";
        let g = analyze_preceding_gap(src, &[], src.find("foo").unwrap() as u32);
        assert!(!g.after_comment && g.is_first_in_file);
    }

    #[test]
    fn analyze_preceding_gap_ignores_shared_line_block_comment() {
        let src = "\n      bar {} /* comment */\n      foo {}\n    ";
        let start = src.find("/*").unwrap() as u32;
        let end = src.find("*/").unwrap() as u32 + 2;
        assert!(
            !analyze_preceding_gap(src, &[comment(start, end)], src.find("foo").unwrap() as u32)
                .after_comment
        );
    }

    #[test]
    fn analyze_preceding_gap_has_empty_line() {
        let cases: &[(&str, bool)] = &[
            ("\n\n", true),
            ("\r\n\r\n", true),
            ("\n\n\n\n", true),
            ("\r\n\r\n\r\n\r\n", true),
            ("   \n\n", true),
            ("\n\n   \n\n", true),
            ("\n \n", true),
            ("\r\n \r\n", true),
            ("\n \n \n \n", true),
            ("\r \n\n r\n\r\n\r\n", true),
            ("   \n \n", true),
            ("\n \n   \n \n", true),
            ("\n\t\n", true),
            ("\n\t \n", true),
            ("\r\n\t\r\n", true),
            ("\n\t\n\n \t\n", true),
            ("\r\n\t\r\n\t\r\n\r\n", true),
            ("   \n\t\n", true),
            ("\n\t\n  \t  \n\n", true),
            ("", false),
            (" ", false),
            ("\t", false),
            ("\n", false),
            ("\r\n", false),
        ];
        for (gap, expected) in cases {
            let src = format!("a;{gap}b");
            let g = analyze_preceding_gap(&src, &[], src.len() as u32 - 1);
            assert_eq!(g.newline_count >= 2, *expected, "{gap:?}");
        }
    }

    fn decls(src: &str) -> Vec<(&str, bool, &str)> {
        let open = src.find('{').unwrap() as u32;
        scan_direct_declarations(src, sp(open, src.len() as u32))
            .into_iter()
            .map(|d| (d.prop, d.important, d.span.slice(src)))
            .collect()
    }

    #[test]
    fn scan_direct_declarations_cases() {
        let cases: &[DeclCase] = &[
            ("{}", &[]),
            ("{ }", &[]),
            (
                "a { color: red; top: 0 !important }",
                &[
                    ("color", false, "color: red;"),
                    ("top", true, "top: 0 !important"),
                ],
            ),
            (
                "a { color: red; b { top: 0; } left: 1px; }",
                &[
                    ("color", false, "color: red;"),
                    ("left", false, "left: 1px;"),
                ],
            ),
            (
                "a { @include x; color: red }",
                &[("color", false, "color: red")],
            ),
            (
                "a { @media x { top: 0 } color: red }",
                &[("color", false, "color: red")],
            ),
            (
                "a { content: 'a;b}'; top: 0 }",
                &[
                    ("content", false, "content: 'a;b}';"),
                    ("top", false, "top: 0"),
                ],
            ),
            (
                "a { content: \"a\\\";b\"; top: 0 }",
                &[
                    ("content", false, "content: \"a\\\";b\";"),
                    ("top", false, "top: 0"),
                ],
            ),
            (
                "a { background: url(data:a;b{}); top: 0 }",
                &[
                    ("background", false, "background: url(data:a;b{});"),
                    ("top", false, "top: 0"),
                ],
            ),
            (
                "a { color: /* ; */ red; }",
                &[("color", false, "color: /* ; */ red;")],
            ),
            ("a { foo; color: red }", &[("color", false, "color: red")]),
            ("a { b c: d }", &[]),
            ("a { : d }", &[]),
            (
                "a { top: 0 !IMPORTANT; }",
                &[("top", true, "top: 0 !IMPORTANT;")],
            ),
            (
                "a { top: 0!important;; }",
                &[("top", true, "top: 0!important;")],
            ),
            (
                "a { top: 0 ! important }",
                &[("top", false, "top: 0 ! important")],
            ),
            (
                "a {\r\n  color: red;\r\n  top: 0\r\n}",
                &[("color", false, "color: red;"), ("top", false, "top: 0")],
            ),
            ("a { --föo: 'ü'; }", &[("--föo", false, "--föo: 'ü';")]),
            ("a { $var: 1; @var: 2; }", &[("$var", false, "$var: 1;")]),
            (
                "a { #{$p}: 1px; color: red }",
                &[("color", false, "color: red")],
            ),
            ("a { a:hover { x: y } }", &[]),
        ];
        for (src, expected) in cases {
            assert_eq!(&decls(src), expected, "{src:?}");
        }
        let src = "a { color: red; top: 0 !important }";
        let got: Vec<_> = scan_direct_declarations(src, sp(2, 35))
            .iter()
            .map(|d| (d.span.start, d.span.end))
            .collect();
        assert_eq!(got, [(4, 15), (16, 33)]);
        assert!(scan_direct_declarations(src, sp(2, 3)).is_empty());
        assert!(scan_direct_declarations(src, sp(30, 10)).is_empty());
    }

    #[test]
    fn scan_direct_declarations_important() {
        let cases: &[(&str, bool)] = &[
            ("color: pink !important", true),
            ("color: pink !IMPORTANT", true),
            ("color: pink", false),
            ("color: important", false),
            ("color: !importanttt", false),
        ];
        for (decl, expected) in cases {
            let src = format!("{{{decl}}}");
            assert_eq!(decls(&src), [("color", *expected, *decl)], "{decl:?}");
        }
    }

    #[test]
    #[ignore = "diverges from stylelint: whitespace between `!` and `important` is not recognised"]
    fn scan_direct_declarations_important_with_whitespace() {
        for decl in ["color: pink !   important", "color: pink !   IMPORTANT"] {
            let src = format!("{{{decl}}}");
            assert_eq!(decls(&src), [("color", true, decl)], "{decl:?}");
        }
    }

    #[test]
    #[ignore = "diverges from stylelint: a declaration preceded by a comment is dropped"]
    fn scan_direct_declarations_after_comment() {
        assert_eq!(
            decls("a { /* c */ color: red; }"),
            [("color", false, "color: red;")]
        );
    }

    fn items(src: &str) -> Vec<(SelectorItemKind, &str, &str)> {
        scan_selector_items(src, whole(src))
            .into_iter()
            .map(|i| (i.kind, i.name, i.span.slice(src)))
            .collect()
    }

    #[test]
    fn scan_selector_items_kinds() {
        use SelectorItemKind::*;
        let cases: Vec<ItemCase> = vec![
            ("", vec![]),
            ("a", vec![(Type, "a", "a")]),
            (
                "a.b#c",
                vec![(Type, "a", "a"), (Class, "b", ".b"), (Id, "c", "#c")],
            ),
            (
                "a:hover::before",
                vec![
                    (Type, "a", "a"),
                    (
                        PseudoClass {
                            colon_span: sp(1, 2),
                        },
                        "hover",
                        ":hover",
                    ),
                    (
                        PseudoElement {
                            colon_span: sp(7, 9),
                            single_colon: false,
                        },
                        "before",
                        "::before",
                    ),
                ],
            ),
            (
                "a:before :FIRST-LINE",
                vec![
                    (Type, "a", "a"),
                    (
                        PseudoElement {
                            colon_span: sp(1, 2),
                            single_colon: true,
                        },
                        "before",
                        ":before",
                    ),
                    (
                        PseudoElement {
                            colon_span: sp(9, 10),
                            single_colon: true,
                        },
                        "FIRST-LINE",
                        ":FIRST-LINE",
                    ),
                ],
            ),
            (
                "::-webkit-scrollbar",
                vec![(
                    PseudoElement {
                        colon_span: sp(0, 2),
                        single_colon: false,
                    },
                    "-webkit-scrollbar",
                    "::-webkit-scrollbar",
                )],
            ),
            (
                "[data-x='a]b'] > .c",
                vec![
                    (
                        Attribute {
                            inner_span: sp(1, 13),
                        },
                        "data-x='a]b'",
                        "[data-x='a]b']",
                    ),
                    (Class, "c", ".c"),
                ],
            ),
            (
                "[x=\"a\\\"]\"]",
                vec![(
                    Attribute {
                        inner_span: sp(1, 9),
                    },
                    "x=\"a\\\"]\"",
                    "[x=\"a\\\"]\"]",
                )],
            ),
            (
                "[x",
                vec![(
                    Attribute {
                        inner_span: sp(1, 2),
                    },
                    "x",
                    "[x",
                )],
            ),
            (
                "[]",
                vec![(
                    Attribute {
                        inner_span: sp(1, 1),
                    },
                    "",
                    "[]",
                )],
            ),
            (
                "a:not(.b, #c)",
                vec![
                    (Type, "a", "a"),
                    (
                        PseudoClass {
                            colon_span: sp(1, 2),
                        },
                        "not",
                        ":not",
                    ),
                    (Class, "b", ".b"),
                    (Id, "c", "#c"),
                ],
            ),
            (
                "*|a, &.b ~ c + d > e",
                vec![
                    (Type, "a", "a"),
                    (Class, "b", ".b"),
                    (Type, "c", "c"),
                    (Type, "d", "d"),
                    (Type, "e", "e"),
                ],
            ),
            ("/* .x */ .y /* open", vec![(Class, "y", ".y")]),
            ("\"str\" .z", vec![(Class, "z", ".z")]),
            (". # : ::", vec![]),
            (
                ".a-b_cüd -moz-x --y",
                vec![
                    (Class, "a-b_cüd", ".a-b_cüd"),
                    (Type, "-moz-x", "-moz-x"),
                    (Type, "--y", "--y"),
                ],
            ),
            ("a\r\n> b", vec![(Type, "a", "a"), (Type, "b", "b")]),
            (
                "a:nth-child(2n+1)",
                vec![
                    (Type, "a", "a"),
                    (
                        PseudoClass {
                            colon_span: sp(1, 2),
                        },
                        "nth-child",
                        ":nth-child",
                    ),
                    (Type, "n", "n"),
                ],
            ),
            ("#{$sel} .x", vec![(Type, "sel", "sel"), (Class, "x", ".x")]),
        ];
        for (src, expected) in cases {
            assert_eq!(items(src), expected, "{src:?}");
        }
    }

    #[test]
    fn scan_selector_items_spans() {
        let src = "a { } .b, #c { }";
        let got: Vec<_> = scan_selector_items(src, sp(6, 12))
            .iter()
            .map(|i| (i.name, i.span.start, i.span.end))
            .collect();
        assert_eq!(got, [("b", 6, 8), ("c", 10, 12)]);
        assert!(scan_selector_items(src, sp(6, 6)).is_empty());
        assert!(scan_selector_items(src, sp(8, 2)).is_empty());
        let got: Vec<_> = scan_selector_items(".abc", sp(0, 3))
            .iter()
            .map(|i| i.name)
            .collect();
        assert_eq!(got, ["ab"]);
        let got: Vec<_> = scan_selector_items(".abc", sp(0, 99))
            .iter()
            .map(|i| i.name)
            .collect();
        assert_eq!(got, ["abc"]);
    }
}
