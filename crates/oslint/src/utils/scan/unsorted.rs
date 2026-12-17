//! Items not yet assigned to a module (temporary, to be emptied).

use super::{
    at_rule::*, declaration::*, gap::*, media::*, nesting::*, selector::*, skip::*, value::*,
};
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
pub(super) fn skip_comment_or_string(bytes: &[u8], i: usize, end: usize) -> Option<usize> {
    let slice = &bytes[..end];
    match slice[i] {
        b'/' if slice.get(i + 1) == Some(&b'*') => Some(skip_comment(slice, i)),
        b'"' | b'\'' => Some(skip_quoted(slice, i)),
        _ => None,
    }
}

/// Finds the matching `}` for a block body starting at `start` (immediately after `{`).
#[must_use]
pub(super) fn find_matching_brace(bytes: &[u8], start: usize, end: usize) -> usize {
    let mut pos = start;
    let mut depth: usize = 1;
    while pos < end {
        if let Some(next) =
            skip_any_comment(bytes, pos, 0, end).or_else(|| skip_comment_or_string(bytes, pos, end))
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
pub(super) fn skip_ws_and_comments_in_range(bytes: &[u8], mut pos: usize, end: usize) -> usize {
    while pos < end {
        if bytes[pos].is_ascii_whitespace() {
            pos += 1;
        } else if let Some(next) = skip_any_comment(bytes, pos, 0, end) {
            pos = next;
        } else {
            break;
        }
    }
    pos
}

pub(super) const fn is_ident_start_byte(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

pub(super) const fn is_ident_char_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b >= 0x80
}

pub(super) const fn is_ascii_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// Represents an enclosing CSS block in the ancestry stack while scanning a
/// stylesheet for at-rule descriptors.
#[derive(Debug, Clone, Copy)]
pub(super) enum DescriptorBlockKind<'a> {
    /// An at-rule block (e.g. `@page { ... }`) with its raw name without `@`.
    AtRule { name: &'a str },
    /// A qualified rule or non-at-rule block (e.g. `a { ... }`).
    QualifiedRule,
}

/// How a statement inside a block was terminated.
pub(super) enum StmtTerminator {
    OpenBrace(usize),
    Semicolon(usize),
    End,
}

pub(super) fn scan_descriptor_block<'a>(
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

pub(super) fn emit_descriptor_decl<'a>(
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

/// Extracts a standard-syntax at-rule name from a block header starting with `@`.
#[must_use]
pub(super) fn parse_standard_at_rule_name(header: &str) -> Option<&str> {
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
pub(super) fn is_standard_decl_prop(prop: &str) -> bool {
    !prop.is_empty()
        && !prop.starts_with('$')
        && !prop.starts_with('@')
        && !crate::utils::has_interpolation(prop)
        && prop.bytes().all(is_ascii_ident_char)
}

/// Scans from `start` up to `end` to find the end of the current statement (`{`,
/// `;`, or `end`) and records the position of the first top-level `:`.
#[must_use]
pub(super) fn scan_statement(
    bytes: &[u8],
    start: usize,
    end: usize,
) -> (usize, StmtTerminator, Option<usize>) {
    let mut pos = start;
    let mut paren_depth: usize = 0;
    let mut first_colon: Option<usize> = None;
    while pos < end {
        if let Some(next) =
            skip_any_comment(bytes, pos, 0, end).or_else(|| skip_comment_or_string(bytes, pos, end))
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

#[must_use]
pub(super) fn find_matching_paren_in_range(
    bytes: &[u8],
    open_paren_pos: usize,
    len: usize,
) -> Option<usize> {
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
