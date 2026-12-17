//! Declaration-level scanners: direct declarations, statement heads, custom properties, hex colours.

use super::{
    at_rule::*, gap::*, media::*, nesting::*, selector::*, skip::*, unsorted::*, value::*,
};
use crate::utils::{
    at_rule_prelude_span, decl_value_span, has_important, is_valid_hex,
    reference::{LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, in_set_ignore_case},
    text::{skip_comment, skip_quoted, trim_subslice},
};
use oxc_css_parser::{
    Span,
    ast::{AtRule, Declaration, QualifiedRule, Statement},
    token::Comment,
};

/// A declaration-like statement found by [`scan_direct_declarations`].
#[derive(Debug, Clone)]
pub struct ScannedDecl<'a> {
    /// Trimmed property text before the first colon, as written in the source.
    pub prop: &'a str,
    /// Whether the trimmed value ends with `!important` (ASCII case-insensitive).
    /// Whitespace around `!` and before `important` is allowed.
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

pub(super) fn parse_scanned_decl<'a>(
    source: &'a str,
    start: usize,
    end: usize,
) -> Option<ScannedDecl<'a>> {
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
    let important = has_important(val_part);
    Some(ScannedDecl {
        prop,
        important,
        span: Span {
            start: decl_start as u32,
            end: decl_end as u32,
        },
    })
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

/// Scans `source` for `@property` rules and property declarations, invoking `f`
/// for each [`CustomPropertyStmt`] in source order.
pub fn for_each_declaration_and_at_property<'a, F>(source: &'a str, mut f: F)
where
    F: FnMut(CustomPropertyStmt<'a>),
{
    scan_declarations_and_at_property_in(source, 0, source.len(), &mut f);
}

pub(super) fn scan_declarations_and_at_property_in<'a, F>(
    source: &'a str,
    start: usize,
    end: usize,
    f: &mut F,
) where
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
            skip_any_comment(bytes, pos, 0, len).or_else(|| skip_comment_or_string(bytes, pos, len))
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

pub(super) fn scan_hex_colors_in_value_range<'a>(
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

/// Recursively collects all [`Declaration`] nodes in pre-order across `statements`.
#[must_use]
pub fn collect_stylesheet_declarations<'a>(
    statements: &'a [Statement<'a>],
) -> Vec<&'a Declaration<'a>> {
    fn walk<'a>(out: &mut Vec<&'a Declaration<'a>>, statements: &'a [Statement<'a>]) {
        for st in statements {
            match st {
                Statement::Declaration(decl) => out.push(decl),
                Statement::QualifiedRule(rule) => walk(out, rule.block.statements),
                Statement::AtRule(at_rule) => {
                    if let Some(block) = &at_rule.block {
                        walk(out, block.statements);
                    }
                }
                Statement::KeyframeBlock(kf) => walk(out, kf.block.statements),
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

    type DeclCase<'a> = (&'a str, &'a [(&'a str, bool, &'a str)]);

    fn comment(start: u32, end: u32) -> Comment<'static> {
        Comment {
            content: "",
            kind: CommentKind::Block,
            span: sp(start, end),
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
                &[("top", true, "top: 0 ! important")],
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
    fn scan_direct_declarations_important_with_whitespace() {
        for decl in ["color: pink !   important", "color: pink !   IMPORTANT"] {
            let src = format!("{{{decl}}}");
            assert_eq!(decls(&src), [("color", true, decl)], "{decl:?}");
        }
    }

    #[test]
    fn scan_direct_declarations_after_comment() {
        assert_eq!(
            decls("a { /* c */ color: red; }"),
            [("color", false, "color: red;")]
        );
    }
}
