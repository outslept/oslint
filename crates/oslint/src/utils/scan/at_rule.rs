//! At-rule scanners: preludes, standard at-rule detection, and descriptor blocks.

use super::skip::{
    MAX_NESTING, byte_span, find_matching_brace_bounded, is_ascii_ident_char, is_css_ident_char,
    skip_any_comment, skip_comment_or_string_bounded, skip_interpolation_brace,
    skip_ws_and_comments_bounded, trim_trailing_ws_and_comments,
};
#[cfg(test)]
use crate::utils::text::trim_subslice;
use crate::utils::{
    NESTING_SUPPORTED_AT_KEYWORDS, at_rule_descriptors, has_interpolation, in_set_ignore_case,
    text::skip_quoted,
};
use oxc_css_parser::{
    Span,
    ast::{AtRule, Statement},
};

/// Finds nonempty preludes for `target_name` (without `@`), ignoring ASCII case.
///
/// Returns `(span, raw_text)` pairs in source order, with surrounding ASCII
/// whitespace removed and internal comments retained. The scan stops a prelude
/// at a top-level `{`, `;`, `}`, or end of input, so even `@import url(foo.css`
/// yields `url(foo.css` when the target is `import`.
#[cfg(test)]
pub fn scan_at_rule_preludes<'a>(source: &'a str, target_name: &str) -> Vec<(Span, &'a str)> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut results = Vec::new();
    let mut i = 0usize;
    while i < len {
        if let Some(next) = skip_comment_or_string_bounded(bytes, i, 0, len) {
            i = next;
            continue;
        }
        if bytes[i] != b'@' {
            i += 1;
            continue;
        }
        let name_start = i + 1;
        let mut name_end = name_start;
        while name_end < len && is_ascii_ident_char(bytes[name_end]) {
            name_end += 1;
        }
        if !source[name_start..name_end].eq_ignore_ascii_case(target_name) {
            i = name_end.max(i + 1);
            continue;
        }
        let j = prelude_end(bytes, name_end);
        let (start, end, trimmed) = trim_subslice(source, name_end, j);
        if start < end {
            results.push((byte_span(start, end), trimmed));
        }
        i = j;
    }
    results
}

/// Finds the end of the prelude that starts at `from`: the first top-level
/// `{`, `;`, `}` (outside parentheses, brackets, strings, comments, and
/// interpolation), or the end of input.
#[cfg(test)]
fn prelude_end(bytes: &[u8], from: usize) -> usize {
    let len = bytes.len();
    let mut j = from;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    while j < len {
        if let Some(next) = skip_comment_or_string_bounded(bytes, j, from, len) {
            j = next;
            continue;
        }
        let b = bytes[j];
        if b == b'{'
            && j > from
            && matches!(bytes[j - 1], b'#' | b'@')
            && let Some(end) = skip_interpolation_brace(bytes, j, len)
        {
            j = end;
            continue;
        }
        match b {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b'[' => bracket_depth += 1,
            b']' => bracket_depth = bracket_depth.saturating_sub(1),
            b'{' | b';' | b'}' if paren_depth == 0 && bracket_depth == 0 => break,
            _ => {}
        }
        j += 1;
    }
    j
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
        let b = bytes[pos];
        // Whitespace and comments preserve `at_statement_start`.
        if b.is_ascii_whitespace() {
            pos += 1;
            continue;
        }
        if let Some(next) = skip_any_comment(bytes, pos, 0, len) {
            pos = next;
            continue;
        }
        // Strings are not statement starts.
        if matches!(b, b'"' | b'\'') {
            at_statement_start = false;
            pos = skip_quoted(bytes, pos);
            continue;
        }
        // Block braces and semicolons start a new statement context.
        if matches!(b, b'{' | b'}' | b';') {
            at_statement_start = true;
            pos += 1;
            continue;
        }
        // Skip top-level `#{...}` interpolation.
        if b == b'#'
            && let Some(next) = skip_interpolation_brace(bytes, pos + 1, len)
        {
            at_statement_start = false;
            pos = next;
            continue;
        }
        if b != b'@' {
            at_statement_start = false;
            pos += 1;
            continue;
        }
        if !at_statement_start {
            pos += 1;
            continue;
        }

        let at_start = pos;
        pos += 1;
        let name_start = pos;
        while pos < len && is_css_ident_char(bytes[pos]) {
            pos += 1;
        }
        let name_end = pos;
        // Empty or interpolated at-rule name like `@#{var}`, `@{var}`, `@-webkit-#{$var}`.
        if name_end == name_start
            || (pos + 1 < len && matches!(bytes[pos], b'#' | b'@' | b'$') && bytes[pos + 1] == b'{')
        {
            at_statement_start = false;
            continue;
        }
        // Look ahead past whitespace for a Less variable assignment `@var: ...`.
        let mut look = pos;
        while look < len && matches!(bytes[look], b' ' | b'\t') {
            look += 1;
        }
        if look < len && bytes[look] == b':' {
            at_statement_start = false;
            continue;
        }

        // Scan the prelude until `;`, `{`, `}`, or EOF at paren depth 0, tracking
        // the bounds of the non-comment, non-whitespace content.
        let mut paren_depth = 0usize;
        let mut trimmed_start: Option<usize> = None;
        let mut trimmed_end = name_end;
        while pos < len {
            let c = bytes[pos];
            if c.is_ascii_whitespace() {
                pos += 1;
                continue;
            }
            if let Some(next) = skip_any_comment(bytes, pos, name_end, len) {
                pos = next;
                continue;
            }
            if matches!(c, b'"' | b'\'') {
                let token_start = pos;
                pos = skip_quoted(bytes, pos);
                trimmed_start.get_or_insert(token_start);
                trimmed_end = pos;
                continue;
            }
            if matches!(c, b'#' | b'@' | b'$')
                && let Some(next) = skip_interpolation_brace(bytes, pos + 1, len)
            {
                trimmed_start.get_or_insert(pos);
                pos = next;
                trimmed_end = pos;
                continue;
            }
            if paren_depth == 0 && matches!(c, b';' | b'{' | b'}') {
                break;
            }
            if c == b'(' {
                paren_depth += 1;
            } else if c == b')' {
                paren_depth = paren_depth.saturating_sub(1);
            }
            trimmed_start.get_or_insert(pos);
            pos += 1;
            trimmed_end = pos;
        }

        let has_block = pos < len && bytes[pos] == b'{';
        let (prelude_start, prelude_end) = match trimmed_start {
            Some(start) => (start, trimmed_end),
            None => (name_end, name_end),
        };
        let prelude = &source[prelude_start..prelude_end];

        // Match Stylelint's `isStandardSyntaxAtRule`:
        // 1. Ignore blockless at-rules with empty params (SCSS `@content;`).
        // 2. Ignore blockless Less mixin / detached ruleset calls, whose params
        //    start with `(` right after the name.
        if !has_block
            && (prelude.is_empty() || (prelude_start == name_end && prelude.starts_with('(')))
        {
            continue;
        }

        f(ScannedStandardAtRule {
            name: &source[name_start..name_end],
            at_name: &source[at_start..name_end],
            span: byte_span(at_start, name_end),
            prelude,
            prelude_span: byte_span(prelude_start, prelude_end),
            has_block,
        });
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

/// An enclosing CSS block in the ancestry stack while scanning for descriptors.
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
///
/// Blocks nested deeper than `MAX_NESTING` levels are skipped.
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
        pos = skip_ws_and_comments_bounded(bytes, pos, end);
        if pos >= end {
            break;
        }
        let stmt_start = pos;
        let (stmt_end, terminator, first_colon) = scan_statement(bytes, stmt_start, end);
        match terminator {
            StmtTerminator::OpenBrace(open_brace) => {
                let close_brace =
                    find_matching_brace_bounded(bytes, open_brace, end).unwrap_or(end);
                if ancestors.len() < MAX_NESTING {
                    let header = source[stmt_start..open_brace].trim();
                    ancestors.push(match parse_standard_at_rule_name(header) {
                        Some(name) => DescriptorBlockKind::AtRule { name },
                        None => DescriptorBlockKind::QualifiedRule,
                    });
                    scan_descriptor_block(source, open_brace + 1, close_brace, ancestors, f);
                    ancestors.pop();
                }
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
    let val_start = skip_ws_and_comments_bounded(bytes, colon_pos + 1, stmt_end);
    let value = source[val_start..stmt_end].trim_end();
    if value.is_empty() {
        return;
    }
    let prop_span = byte_span(stmt_start, stmt_start + prop.len());
    let val_span = byte_span(val_start, val_start + value.len());
    let parent_at_rule = match ancestors.last().copied() {
        Some(DescriptorBlockKind::AtRule { name }) => Some(name),
        _ => None,
    };
    for ancestor in ancestors {
        let DescriptorBlockKind::AtRule { name: at_rule_name } = *ancestor else {
            continue;
        };
        if in_set_ignore_case(NESTING_SUPPORTED_AT_KEYWORDS, at_rule_name) {
            continue;
        }
        let Some(descriptors) = at_rule_descriptors(at_rule_name) else {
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
fn parse_standard_at_rule_name(header: &str) -> Option<&str> {
    let rest = header.strip_prefix('@')?;
    if has_interpolation(header) {
        return None;
    }
    let name_len = rest.bytes().take_while(|&b| is_ascii_ident_char(b)).count();
    if name_len == 0 {
        return None;
    }
    // Ignore Less detached ruleset definitions such as `@foo: { ... };`.
    if rest[name_len..].trim_start().starts_with(':') {
        return None;
    }
    Some(&rest[..name_len])
}

/// Checks whether `prop` is a standard-syntax CSS property/descriptor identifier.
#[inline]
#[must_use]
fn is_standard_decl_prop(prop: &str) -> bool {
    !prop.is_empty()
        && !prop.starts_with('$')
        && !prop.starts_with('@')
        && !has_interpolation(prop)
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
    let mut paren_depth = 0usize;
    let mut first_colon: Option<usize> = None;
    while pos < end {
        if let Some(next) = skip_comment_or_string_bounded(bytes, pos, start, end) {
            pos = next;
            continue;
        }
        let b = bytes[pos];
        if matches!(b, b'#' | b'@' | b'$')
            && let Some(next) = skip_interpolation_brace(bytes, pos + 1, end)
        {
            pos = next;
            continue;
        }
        match b {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b':' if paren_depth == 0 && first_colon.is_none() => first_colon = Some(pos),
            b'{' if paren_depth == 0 => return (pos, StmtTerminator::OpenBrace(pos), first_colon),
            b';' if paren_depth == 0 => return (pos, StmtTerminator::Semicolon(pos), first_colon),
            _ => {}
        }
        pos += 1;
    }
    (end, StmtTerminator::End, first_colon)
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
                        walk(out, block.statements);
                    }
                }
                Statement::QualifiedRule(rule) => walk(out, rule.block.statements),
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

    type PreludeCase<'a> = (&'a str, &'a str, &'a [(u32, u32, &'a str)]);

    fn preludes<'a>(src: &'a str, name: &str) -> Vec<&'a str> {
        scan_at_rule_preludes(src, name)
            .into_iter()
            .map(|(span, raw)| {
                assert_eq!(span.slice(src), raw);
                raw
            })
            .collect()
    }

    /// `(name, prelude, has_block)` for every standard at-rule.
    fn standard(src: &str) -> Vec<(&str, &str, bool)> {
        let mut out = Vec::new();
        for_each_standard_at_rule(src, |r| out.push((r.name, r.prelude, r.has_block)));
        out
    }

    /// `(at_rule, prop, value)` for every descriptor declaration.
    fn descriptors(src: &str) -> Vec<(&str, &str, &str)> {
        let mut out = Vec::new();
        for_each_at_rule_descriptor_declaration(src, |d| {
            out.push((d.at_rule_name, d.prop, d.value));
        });
        out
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

    #[test]
    fn a_protocol_relative_url_does_not_hide_the_rest_of_the_line() {
        // `//` right after `(` belongs to the URL, not to a comment.
        assert_eq!(
            preludes("a{background:url(//x/y.png)}@import 'b.css';", "import"),
            ["'b.css'"]
        );
    }

    #[test]
    fn a_line_comment_inside_a_prelude_hides_its_terminators() {
        assert_eq!(preludes("@media a // x; y\n{}", "media"), ["a // x; y"]);
    }

    #[test]
    fn standard_at_rules_report_name_prelude_and_block() {
        assert_eq!(standard("@media screen {}"), [("media", "screen", true)]);
        assert_eq!(standard("@import 'a.css';"), [("import", "'a.css'", false)]);
        assert_eq!(standard("@content {}"), [("content", "", true)]);
        assert_eq!(standard("@include foo;"), [("include", "foo", false)]);
        assert_eq!(
            standard("@mixin foo($a) { b: c }"),
            [("mixin", "foo($a)", true)]
        );
    }

    #[test]
    fn standard_at_rule_spans_cover_the_name_and_the_prelude() {
        let mut found = Vec::new();
        for_each_standard_at_rule("@media screen {}", |r| found.push(r));
        let rule = found[0];
        assert_eq!(rule.at_name, "@media");
        assert_eq!((rule.span.start, rule.span.end), (0, 6));
        assert_eq!((rule.prelude_span.start, rule.prelude_span.end), (7, 13));
    }

    #[test]
    fn non_standard_at_rules_are_ignored() {
        let cases: &[&str] = &[
            "@content;",
            "@x: red;",
            "@{var} {}",
            "@#{$a} x {}",
            "@detached();",
            "a { b: @c; }",
            "a { content: '@media x'; }",
        ];
        for src in cases {
            assert!(standard(src).is_empty(), "{src:?}");
        }
    }

    #[test]
    fn at_rules_inside_blocks_are_found() {
        assert_eq!(
            standard("a { color: red; @media x {} }"),
            [("media", "x", true)]
        );
    }

    #[test]
    fn comments_do_not_hide_the_following_at_rule() {
        let cases: &[&str] = &[
            "// c\n@media screen {}",
            "/* c */ @media screen {}",
            "a {} // c\n@media screen {}",
        ];
        for src in cases {
            assert_eq!(standard(src), [("media", "screen", true)], "{src:?}");
        }
    }

    #[test]
    fn a_protocol_relative_url_does_not_hide_a_later_at_rule() {
        assert_eq!(
            standard("a{b:url(//x/y)}@media x{}"),
            [("media", "x", true)]
        );
    }

    #[test]
    fn a_line_comment_inside_a_standard_prelude_is_skipped() {
        assert_eq!(standard("@media a // x; y\n{}"), [("media", "a", true)]);
    }

    #[test]
    fn descriptors_are_reported_for_descriptor_bearing_at_rules() {
        assert_eq!(
            descriptors("@font-face { font-family: x; src: url(a;b) }"),
            [
                ("font-face", "font-family", "x"),
                ("font-face", "src", "url(a;b)"),
            ]
        );
    }

    #[test]
    fn descriptors_ignore_nesting_at_rules_and_non_standard_names() {
        let cases: &[&str] = &[
            "@media screen { a { color: red } }",
            "@font-face { @import x; }",
            "@font-face { $v: 1; }",
            "@font-face { #{$p}: 1; }",
            "@font-face { @{p}: 1; }",
            "a { color: red }",
            "@font-face { src: }",
        ];
        for src in cases {
            assert!(descriptors(src).is_empty(), "{src:?}");
        }
    }

    #[test]
    fn descriptor_spans_slice_back_to_the_text() {
        let src = "@font-face { /* c */ font-family : x }";
        let mut found = Vec::new();
        for_each_at_rule_descriptor_declaration(src, |d| found.push(d));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].prop_span.slice(src), "font-family");
        assert_eq!(found[0].val_span.slice(src), "x");
        assert_eq!(found[0].parent_at_rule, Some("font-face"));
    }

    #[test]
    fn descriptor_scanning_stops_recursing_at_the_nesting_limit() {
        // Far deeper than `MAX_NESTING`; must neither overflow the stack nor hang.
        let src = "@font-face{".repeat(5_000);
        for_each_at_rule_descriptor_declaration(&src, |_| {});
    }
}
