//! Whitespace and lexical context immediately before a node.

#[cfg(test)]
use oxc_css_parser::token::Comment;

/// Whitespace and lexical context immediately before a node, from [`analyze_preceding_gap`].
#[derive(Debug, Clone, Copy)]
#[cfg(test)]
pub struct PrecedingGap<'a> {
    /// No bytes other than ASCII whitespace precede the node.
    pub is_first_in_file: bool,
    /// The last non-whitespace byte before the node is `{`.
    pub is_first_nested: bool,
    /// A supplied comment ends at `gap_start` and is not on the same line as a
    /// preceding `}`.
    pub after_comment: bool,
    /// Number of LF bytes in the gap; CRLF counts once and a lone CR does not count.
    pub newline_count: usize,
    /// Leading word of the preceding semicolon-terminated statement, if found
    /// (e.g. `color` or `@import`); otherwise empty.
    ///
    /// The backward scan ignores strings, so a `;` inside a string literal ends it
    /// early (`content: "a;b";` yields `b"`).
    pub prev_statement_head: &'a str,
    /// The last non-whitespace byte before the node is `}`.
    pub prev_was_block: bool,
    /// Byte offset where the final run of spaces and tabs starts.
    pub indent_start: u32,
    /// Byte offset where the full run of ASCII whitespace starts.
    pub gap_start: u32,
    /// Spaces and tabs immediately before the node, possibly empty even when there is a gap.
    pub indent_slice: &'a str,
}

/// Scans backward from `node_start` to describe the whitespace gap and preceding text.
///
/// `node_start` is a byte offset on a UTF-8 character boundary, clamped to the end
/// of `source`. Supply comments from the same source sorted by ascending span end.
/// With `"a {}\r\n\r\nb {}"` at offset `8`, the gap starts at `4`, the indent
/// starts at `8`, and the newline count is `2`.
#[must_use]
#[cfg(test)]
pub fn analyze_preceding_gap<'a>(
    source: &'a str,
    comments: &[Comment<'_>],
    node_start: u32,
) -> PrecedingGap<'a> {
    let start = (node_start as usize).min(source.len());
    let bytes = source.as_bytes();

    let mut indent_start = start;
    while indent_start > 0 && matches!(bytes[indent_start - 1], b' ' | b'\t') {
        indent_start -= 1;
    }
    let indent_slice = &source[indent_start..start];

    let mut gap_start = start;
    let mut newline_count = 0usize;
    while gap_start > 0 && bytes[gap_start - 1].is_ascii_whitespace() {
        gap_start -= 1;
        if bytes[gap_start] == b'\n' {
            newline_count += 1;
        }
    }

    if gap_start == 0 {
        return PrecedingGap {
            is_first_in_file: true,
            is_first_nested: false,
            after_comment: false,
            newline_count,
            prev_statement_head: "",
            prev_was_block: false,
            indent_start: indent_start as u32,
            gap_start: 0,
            indent_slice,
        };
    }

    let gap_start_u32 = gap_start as u32;
    let idx = comments.partition_point(|c| c.span.end < gap_start_u32);
    let after_comment = comments.get(idx).is_some_and(|c| {
        c.span.end == gap_start_u32
            && starts_own_line_or_follows_code(source, c.span.start as usize)
    });

    let last_char = bytes[gap_start - 1];
    let prev_statement_head = if last_char == b';' {
        previous_statement_head(source, gap_start - 1)
    } else {
        ""
    };

    PrecedingGap {
        is_first_in_file: false,
        is_first_nested: last_char == b'{',
        after_comment,
        newline_count,
        prev_statement_head,
        prev_was_block: last_char == b'}',
        indent_start: indent_start as u32,
        gap_start: gap_start_u32,
        indent_slice,
    }
}

/// A comment counts as "preceding" the next node unless it sits on the same line
/// as a `}` that ends the previous node (Stylelint skips such shared-line comments
/// and examines the previous node itself).
#[cfg(test)]
fn starts_own_line_or_follows_code(source: &str, comment_start: usize) -> bool {
    let before = source.get(..comment_start).unwrap_or("");
    let trimmed = before.trim_end();
    !trimmed.ends_with('}') || before[trimmed.len()..].contains('\n')
}

/// Returns the first word of the statement that ends at the `;` at index `semicolon`.
#[cfg(test)]
fn previous_statement_head(source: &str, semicolon: usize) -> &str {
    let bytes = source.as_bytes();
    let mut scan = semicolon;
    let mut paren_depth = 0usize;
    while scan > 0 {
        let b = bytes[scan - 1];
        if b == b')' {
            paren_depth += 1;
        } else if b == b'(' {
            paren_depth = paren_depth.saturating_sub(1);
        } else if paren_depth == 0 && matches!(b, b';' | b'{' | b'}') {
            break;
        }
        scan -= 1;
    }
    source[scan..semicolon]
        .trim()
        .split(|c: char| c.is_ascii_whitespace() || c == ':' || c == '(')
        .next()
        .unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxc_css_parser::{Span, token::CommentKind};

    /// Builds a block comment spanning the first `/* ... */` in `source`.
    fn comment_in(source: &str) -> Comment<'static> {
        let start = source.find("/*").unwrap();
        let end = source.find("*/").unwrap() + 2;
        Comment {
            content: "",
            kind: CommentKind::Block,
            span: Span {
                start: start as u32,
                end: end as u32,
            },
        }
    }

    /// Analyzes the gap before the first `X` in `source`.
    fn gap_before_x(source: &str) -> PrecedingGap<'_> {
        analyze_preceding_gap(source, &[], source.find('X').unwrap() as u32)
    }

    #[test]
    fn the_documented_example() {
        let gap = analyze_preceding_gap("a {}\r\n\r\nb {}", &[], 8);
        assert_eq!(
            (gap.gap_start, gap.indent_start, gap.newline_count),
            (4, 8, 2)
        );
        assert!(gap.prev_was_block);
    }

    #[test]
    fn newlines_are_counted_as_line_feeds_only() {
        let cases: &[(&str, usize)] = &[
            ("aX", 0),
            ("a\n\nX", 2),
            ("a\r\n\r\nX", 2),
            ("a\r\rX", 0),
            ("a \n \n X", 2),
        ];
        for (src, expected) in cases {
            assert_eq!(gap_before_x(src).newline_count, *expected, "{src:?}");
        }
    }

    #[test]
    fn a_node_at_the_start_of_the_file_is_first_in_file() {
        let gap = gap_before_x("  \nX");
        assert!(gap.is_first_in_file);
        assert_eq!(
            (gap.newline_count, gap.gap_start, gap.indent_start),
            (1, 0, 3)
        );
        assert!(!gap.is_first_nested && !gap.prev_was_block && !gap.after_comment);
    }

    #[test]
    fn the_indent_is_the_final_run_of_spaces_and_tabs() {
        let gap = gap_before_x("a;\n\t  X");
        assert_eq!((gap.gap_start, gap.indent_start), (2, 3));
        assert_eq!(gap.indent_slice, "\t  ");
        assert_eq!(gap_before_x("a;X").indent_slice, "");
    }

    #[test]
    fn the_previous_byte_classifies_the_gap() {
        let nested = gap_before_x("a {\n X");
        assert!(nested.is_first_nested && !nested.prev_was_block);
        let block = gap_before_x("a {}\n X");
        assert!(block.prev_was_block && !block.is_first_nested);
    }

    #[test]
    fn the_previous_statement_head_is_the_first_word() {
        let cases: &[(&str, &str)] = &[
            ("a { color: red;\n X", "color"),
            ("a{b:c;d:e;\nX", "d"),
            ("@import url(x;y);\nX", "@import"),
            ("a { $v : 1;\n X", "$v"),
            ("a { b: c\n X", ""),
        ];
        for (src, expected) in cases {
            assert_eq!(gap_before_x(src).prev_statement_head, *expected, "{src:?}");
        }
    }

    #[test]
    fn a_semicolon_inside_a_string_ends_the_head_scan_early() {
        // Known limitation: the backward scan does not understand strings.
        let gap = gap_before_x("a { content: \"a;b\";\nX");
        assert_eq!(gap.prev_statement_head, "b\"");
    }

    #[test]
    fn a_comment_on_its_own_line_after_a_block_is_a_preceding_comment() {
        let src = "a {}\n/* c */\nX";
        let comments = [comment_in(src)];
        let gap = analyze_preceding_gap(src, &comments, src.find('X').unwrap() as u32);
        assert!(gap.after_comment);
    }

    #[test]
    fn a_comment_on_the_line_of_a_block_end_is_not() {
        let src = "a {} /* c */\nX";
        let comments = [comment_in(src)];
        let gap = analyze_preceding_gap(src, &comments, src.find('X').unwrap() as u32);
        assert!(!gap.after_comment);
    }

    #[test]
    fn a_comment_after_an_opening_brace_or_at_the_start_is_preceding() {
        for src in ["a { /* c */\nX", "/* c */\nX", "x; /* c */\nX"] {
            let comments = [comment_in(src)];
            let gap = analyze_preceding_gap(src, &comments, src.find('X').unwrap() as u32);
            assert!(gap.after_comment, "{src:?}");
        }
    }

    #[test]
    fn a_comment_that_does_not_end_at_the_gap_is_ignored() {
        let src = "/* c */ a;\nX";
        let comments = [comment_in(src)];
        let gap = analyze_preceding_gap(src, &comments, src.find('X').unwrap() as u32);
        assert!(!gap.after_comment);
    }

    #[test]
    fn an_offset_past_the_end_is_clamped() {
        let gap = analyze_preceding_gap("a ", &[], 99);
        assert!(!gap.is_first_in_file);
        assert_eq!((gap.gap_start, gap.indent_start), (1, 1));
    }
}

#[cfg(test)]
mod positions_tests {
    use super::*;
    use oxc_css_parser::{Span, token::CommentKind};

    fn sp(start: u32, end: u32) -> Span {
        Span { start, end }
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
            (g.newline_count, g.gap_start, g.indent_start, g.indent_slice),
            (0, 0, 0, "")
        );

        let g = analyze_preceding_gap("\n\n  a {}", &[], 4);
        assert!(g.is_first_in_file);
        assert_eq!(
            (g.newline_count, g.gap_start, g.indent_start, g.indent_slice),
            (2, 0, 2, "  ")
        );

        let g = analyze_preceding_gap("a {}\n\nb {}", &[], 6);
        assert!(!g.is_first_in_file && g.prev_was_block && !g.is_first_nested);
        assert_eq!(
            (
                g.newline_count,
                g.gap_start,
                g.indent_start,
                g.prev_statement_head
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
                g.indent_slice,
                g.prev_statement_head
            ),
            (1, 17, 18, "  ", "color")
        );

        let g = analyze_preceding_gap("a {\n\tcolor: red;}", &[], 5);
        assert!(g.is_first_nested && !g.is_first_in_file);
        assert_eq!(
            (g.newline_count, g.gap_start, g.indent_start, g.indent_slice),
            (1, 3, 4, "\t")
        );

        let g = analyze_preceding_gap("a{b:c}", &[], 2);
        assert!(g.is_first_nested);
        assert_eq!((g.newline_count, g.gap_start, g.indent_start), (0, 2, 2));

        let g = analyze_preceding_gap("a;", &[], 99);
        assert_eq!(
            (g.gap_start, g.indent_start, g.prev_statement_head),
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
            ("\r \n\n \r\n\r\n\r\n", true),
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
}
