//! Byte-level skipping primitives shared by every scanner in this module.
//!
//! All offsets are byte indices into UTF-8 text. A `limit` is an exclusive upper
//! bound: nothing at or after it is read. A `//` line comment is recognized unless
//! it directly follows `:` or `(`, which keeps unquoted `url(http://...)` and
//! `url(//cdn/x.png)` intact.

use crate::utils::text::{skip_comment, skip_quoted};
use oxc_css_parser::Span;

/// Maximum nesting depth followed by recursive scanners. Deeper content is
/// skipped instead of recursed into, so hostile input cannot overflow the stack.
pub(super) const MAX_NESTING: usize = 256;

/// Builds a [`Span`], saturating offsets that do not fit in `u32`.
#[inline]
#[must_use]
pub(super) fn byte_span(start: usize, end: usize) -> Span {
    Span {
        start: u32::try_from(start).unwrap_or(u32::MAX),
        end: u32::try_from(end).unwrap_or(u32::MAX),
    }
}

/// If a `//` line comment starts at `pos`, returns the index of the line break
/// that ends it (or `limit`).
///
/// `start` is the first index of the scanned window: a comment exactly at `start`
/// is always recognized because the byte before it is outside the window.
#[inline]
pub(super) fn line_comment_end(
    bytes: &[u8],
    pos: usize,
    start: usize,
    limit: usize,
) -> Option<usize> {
    if pos + 1 >= limit || bytes[pos] != b'/' || bytes[pos + 1] != b'/' {
        return None;
    }
    if pos > start && matches!(bytes[pos - 1], b':' | b'(') {
        return None;
    }
    let from = pos + 2;
    Some(memchr::memchr(b'\n', &bytes[from..limit]).map_or(limit, |offset| from + offset))
}

/// If a block or line comment starts at `pos`, returns the index after it
/// (for a line comment: the index of its line break).
#[inline]
pub(super) fn skip_any_comment(
    bytes: &[u8],
    pos: usize,
    start: usize,
    limit: usize,
) -> Option<usize> {
    if pos + 1 >= limit || bytes[pos] != b'/' {
        return None;
    }
    match bytes[pos + 1] {
        b'*' => Some(skip_block_comment_bounded(bytes, pos, limit)),
        b'/' => line_comment_end(bytes, pos, start, limit),
        _ => None,
    }
}

/// Skips a `/* ... */` block comment starting at `pos` within `..limit`.
#[inline]
#[must_use]
pub fn skip_block_comment_bounded(bytes: &[u8], pos: usize, limit: usize) -> usize {
    skip_comment(&bytes[..limit.min(bytes.len())], pos)
}

/// Skips a `// ...` single-line comment starting at `pos` within `..limit`.
/// Returns the index of the terminating line break, or `limit`.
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

/// If `pos` starts a block comment (`/*`), a line comment (`//`, unless it follows
/// `:` or `(` inside the window starting at `start`), or a quoted string, returns
/// the byte index immediately after it.
#[inline]
#[must_use]
pub fn skip_comment_or_string_bounded(
    bytes: &[u8],
    pos: usize,
    start: usize,
    limit: usize,
) -> Option<usize> {
    match bytes[pos] {
        b'/' => skip_any_comment(bytes, pos, start, limit),
        b'"' | b'\'' => Some(skip_string_bounded(bytes, pos, limit)),
        _ => None,
    }
}

/// Advances past ASCII whitespace, `/* ... */` block comments, and `// ...`
/// line comments within `from..limit`.
#[must_use]
pub fn skip_ws_and_comments_bounded(bytes: &[u8], from: usize, limit: usize) -> usize {
    let mut pos = from;
    while pos < limit {
        let b = bytes[pos];
        if b.is_ascii_whitespace() {
            pos += 1;
        } else if b == b'/'
            && let Some(next) = skip_any_comment(bytes, pos, from, limit)
        {
            pos = next;
        } else {
            break;
        }
    }
    pos
}

/// Finds the matching `)` for an opening `(` at `open_paren_pos` within `..limit`,
/// skipping escapes, comments, and strings.
#[must_use]
pub fn find_matching_paren_bounded(
    bytes: &[u8],
    open_paren_pos: usize,
    limit: usize,
) -> Option<usize> {
    let mut depth = 0usize;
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

/// Finds the matching `}` for an opening `{` at `open_brace_pos` within `..limit`,
/// skipping escapes, comments, and strings.
#[must_use]
pub fn find_matching_brace_bounded(
    bytes: &[u8],
    open_brace_pos: usize,
    limit: usize,
) -> Option<usize> {
    let mut depth = 0usize;
    let mut pos = open_brace_pos;
    while pos < limit {
        match bytes[pos] {
            b'\\' => {
                pos = (pos + 2).min(limit);
                continue;
            }
            b'/' | b'"' | b'\'' => {
                if let Some(next) = skip_comment_or_string_bounded(bytes, pos, 0, limit) {
                    pos = next;
                    continue;
                }
            }
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(pos);
                }
            }
            _ => {}
        }
        pos += 1;
    }
    None
}

/// If `bytes[open]` is `{`, finds its matching `}` within `..end` and returns the
/// index immediately after it.
#[inline]
pub(super) fn skip_interpolation_brace(bytes: &[u8], open: usize, end: usize) -> Option<usize> {
    if open >= end || bytes[open] != b'{' {
        return None;
    }
    find_matching_brace_bounded(bytes, open, end).map(|close| close + 1)
}

/// Advances past a backslash escape sequence starting at `i` in `s`.
#[inline]
#[must_use]
pub fn skip_escape(s: &str, i: usize) -> usize {
    let len = s.len();
    if i + 1 >= len {
        return len;
    }
    i + 1 + s[i + 1..].chars().next().map_or(1, char::len_utf8)
}

/// Like [`skip_escape`], but never returns more than `limit`.
#[inline]
#[must_use]
pub(super) fn skip_escape_bounded(s: &str, i: usize, limit: usize) -> usize {
    if i + 1 >= limit {
        return limit;
    }
    let next_char_len = s[i + 1..limit].chars().next().map_or(1, char::len_utf8);
    (i + 1 + next_char_len).min(limit)
}

/// Advances past a balanced parenthesized group starting at `(` at index `i`.
/// Returns `s.len()` if the group is unclosed.
#[must_use]
pub fn skip_parens(s: &str, i: usize) -> usize {
    skip_balanced(s, i, b'(', b')')
}

/// Advances past a balanced brace block starting at `{` at index `i`.
/// Returns `s.len()` if the block is unclosed.
#[must_use]
pub fn skip_braces(s: &str, i: usize) -> usize {
    skip_balanced(s, i, b'{', b'}')
}

fn skip_balanced(s: &str, mut i: usize, open: u8, close: u8) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut depth = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = skip_comment(bytes, i);
            continue;
        }
        if b == b'\'' || b == b'"' {
            i = skip_quoted(bytes, i);
            continue;
        }
        if b == open {
            depth += 1;
        } else if b == close {
            // A misaligned start index (not at `open`) must not underflow.
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return i + 1;
            }
        }
        i += 1;
    }
    len
}

/// Strips trailing ASCII whitespace and `/* ... */` comments, for the text
/// between a declaration's property name and its `:`.
#[must_use]
pub(super) fn trim_trailing_ws_and_comments(mut s: &str) -> &str {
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

/// ASCII-only identifier byte (`[A-Za-z0-9_-]`), used for at-rule and property names.
#[inline]
#[must_use]
pub(super) const fn is_ascii_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_comments_follow_the_colon_and_paren_rule() {
        let cases: &[(&str, usize, Option<usize>)] = &[
            ("// c\nx", 0, Some(4)),
            ("x // c", 2, Some(6)),
            ("a://x", 2, None),
            ("url(//x)", 4, None),
            ("/x", 0, None),
            ("//", 0, Some(2)),
        ];
        for (src, pos, expected) in cases {
            let got = line_comment_end(src.as_bytes(), *pos, 0, src.len());
            assert_eq!(got, *expected, "{src:?} at {pos}");
        }
        // The first byte of a window has no predecessor inside it.
        assert_eq!(line_comment_end(b"a://x", 2, 2, 5), Some(5));
        // A block comment is skipped by `skip_any_comment`, so a `//` inside it is never a line comment.
        assert_eq!(skip_any_comment(b"a /* // */", 2, 0, 10), Some(10));
    }

    #[test]
    fn comments_and_strings_are_skipped_as_a_unit() {
        let cases: &[(&str, Option<usize>)] = &[
            ("/* a */b", Some(7)),
            ("/* open", Some(7)),
            ("\"ab\"c", Some(4)),
            ("// x\ny", Some(4)),
            ("x", None),
            ("/ x", None),
        ];
        for (src, expected) in cases {
            let got = skip_comment_or_string_bounded(src.as_bytes(), 0, 0, src.len());
            assert_eq!(got, *expected, "{src:?}");
        }
    }

    #[test]
    fn whitespace_and_comments_are_skipped_up_to_the_limit() {
        let src = "  /* a */ // b\n  x";
        assert_eq!(
            skip_ws_and_comments_bounded(src.as_bytes(), 0, src.len()),
            17
        );
        assert_eq!(skip_ws_and_comments_bounded(b"a", 0, 1), 0);
        assert_eq!(skip_ws_and_comments_bounded(b"// c", 0, 4), 4);
        assert_eq!(skip_ws_and_comments_bounded(b"  x", 0, 1), 1);
    }

    #[test]
    fn matching_paren_skips_nested_groups_comments_strings_and_escapes() {
        let cases: &[(&str, usize, Option<usize>)] = &[
            ("f(a, (b))", 1, Some(8)),
            ("url(//x/y.png) z", 3, Some(13)),
            ("f(/* ) */ a)", 1, Some(11)),
            ("f(\")\")", 1, Some(5)),
            ("f(\\))", 1, Some(4)),
            ("f(a", 1, None),
        ];
        for (src, open, expected) in cases {
            let got = find_matching_paren_bounded(src.as_bytes(), *open, src.len());
            assert_eq!(got, *expected, "{src:?}");
        }
        assert_eq!(find_matching_paren_bounded(b"f(a)", 1, 3), None);
    }

    #[test]
    fn matching_brace_skips_nested_blocks_comments_strings_and_escapes() {
        let cases: &[(&str, usize, Option<usize>)] = &[
            ("a{b{}c}", 1, Some(6)),
            ("a{'}'}", 1, Some(5)),
            ("a{\\}}", 1, Some(4)),
            ("a{/*}*/}", 1, Some(7)),
            ("a{ // }\n}", 1, Some(8)),
            ("a{b:url(//x)}", 1, Some(12)),
            ("a{b", 1, None),
        ];
        for (src, open, expected) in cases {
            let got = find_matching_brace_bounded(src.as_bytes(), *open, src.len());
            assert_eq!(got, *expected, "{src:?}");
        }
    }

    #[test]
    fn interpolation_braces_are_skipped_whole() {
        assert_eq!(skip_interpolation_brace(b"#{a}b", 1, 5), Some(4));
        assert_eq!(skip_interpolation_brace(b"#{a", 1, 3), None);
        assert_eq!(skip_interpolation_brace(b"x", 0, 1), None);
        assert_eq!(skip_interpolation_brace(b"#", 1, 1), None);
    }

    #[test]
    fn balanced_skips_handle_nesting_and_unclosed_input() {
        assert_eq!(skip_parens("(a(b))c", 0), 6);
        assert_eq!(skip_parens("(a", 0), 2);
        assert_eq!(skip_parens("(')')x", 0), 5);
        assert_eq!(skip_braces("{/*}*/}", 0), 7);
        assert_eq!(skip_braces("{'}'}x", 0), 5);
        assert_eq!(skip_braces("{\\}}x", 0), 4);
    }

    #[test]
    fn balanced_skips_do_not_underflow_on_a_misaligned_start() {
        assert_eq!(skip_parens("a)", 1), 2);
        assert_eq!(skip_braces("a}b", 1), 2);
    }

    #[test]
    fn escapes_cover_whole_characters() {
        assert_eq!(skip_escape("\\é", 0), 3);
        assert_eq!(skip_escape("\\a", 0), 2);
        assert_eq!(skip_escape("\\", 0), 1);
        assert_eq!(skip_escape_bounded("\\abc", 0, 2), 2);
        assert_eq!(skip_escape_bounded("\\", 0, 1), 1);
    }

    #[test]
    fn trailing_whitespace_and_comments_are_trimmed() {
        assert_eq!(trim_trailing_ws_and_comments("a /* x */ "), "a");
        assert_eq!(trim_trailing_ws_and_comments("a/*1*//*2*/"), "a");
        assert_eq!(trim_trailing_ws_and_comments("a"), "a");
        assert_eq!(trim_trailing_ws_and_comments("/* x */"), "");
    }

    #[test]
    fn identifier_predicates() {
        for b in [b'a', b'Z', b'_', b'-', 0xC3] {
            assert!(is_css_ident_start(b), "{b}");
        }
        for b in [b'0', b'9'] {
            assert!(!is_css_ident_start(b));
            assert!(is_css_ident_char(b));
        }
        for b in [b'.', b'#', b'$', b'@', b'\\', b'x', b'5'] {
            assert!(is_word_prefix_char(b), "{b}");
        }
        assert!(!is_word_prefix_char(b' '));
        assert!(is_ascii_ident_char(b'-'));
        assert!(!is_ascii_ident_char(0xC3));
    }

    #[test]
    fn byte_span_saturates() {
        let span = byte_span(1, usize::MAX);
        assert_eq!((span.start, span.end), (1, u32::MAX));
    }
}
