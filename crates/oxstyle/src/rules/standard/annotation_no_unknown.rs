//! `annotation-no-unknown`: disallow unknown annotations within declarations.
//!
//! `!important` is the only standard annotation of a declaration. Everything else
//! that looks like `!word` in a value (`!imprtant`, Sass `!default` / `!global`)
//! is reported unless `ignoreAnnotations` lists it.
//!
//! The value is scanned like `postcss-value-parser` does it, but only far enough
//! to find `word` nodes: strings, comments, function names and (quoted) `url()`
//! arguments are not words.

use memchr::memchr;
use oxc_css_parser::Span;
use serde_json::Value;

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        OptionMatcher, decl_value_raw, is_standard_syntax_value, options_matches,
        parse_option_matchers, sass_variable_value_span,
    },
};

fn rejected(annotation: &str) -> String {
    format!("Unknown annotation \"{annotation}\"")
}

crate::define_oxstyle_rule! {
    /// Disallow unknown annotations within declarations.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/annotation-no-unknown>
    ///
    /// ### What it does
    ///
    /// Reports value words that start with `!` and are not `!important`, for example
    /// a misspelled `!imprtant`. Sass `!default` and `!global` are reported as well
    /// unless they are listed in the secondary option `ignoreAnnotations`
    /// (names without the leading `!`, or slash-delimited regular expressions).
    /// Quoted text, comments, function names and nonstandard values
    /// (interpolation, a leading `$` or `@`) are not checked.
    ///
    /// ### Why is this bad?
    ///
    /// A misspelled annotation silently turns the declaration into an ordinary
    /// (usually invalid) one instead of making it important.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: green !imprtant; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: green !important; }
    /// ```
    "annotation-no-unknown", correctness, recommended = true,
    short_description = "Disallow unknown annotations within declarations.";
    #[derive(Debug, Clone)]
    pub struct AnnotationNoUnknown {
        /// Matched against annotation names without the leading `!`.
        ignore_annotations: Vec<OptionMatcher>,
    }
}

impl AnnotationNoUnknown {
    /// `declaration_start` is the start of the property name, `text` the raw value
    /// and `value_start` its offset in the source.
    fn check_value<'a>(
        &self,
        declaration_start: u32,
        value_start: u32,
        text: &'a str,
        ctx: &mut LintContext<'a>,
    ) {
        if memchr(b'!', text.as_bytes()).is_none() || !is_standard_syntax_value(text) {
            return;
        }
        let source = ctx.source;
        let value_end = value_start as usize + text.len();
        for_each_annotation(text, |start, end| {
            let word = &text[start..end];
            if options_matches(&self.ignore_annotations, &word[1..]) {
                return;
            }
            // PostCSS locates `word` as its first occurrence in the text of the
            // declaration, so repeated annotations all point at the first one.
            let first = source
                .get(declaration_start as usize..value_end)
                .and_then(|declaration| declaration.find(word))
                .map_or(value_start as usize + start, |offset| {
                    declaration_start as usize + offset
                });
            let span = Span {
                start: first as u32,
                end: (first + word.len()) as u32,
            };
            ctx.report(Self::NAME, span, rejected(word));
        });
    }
}

impl CssRule for AnnotationNoUnknown {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then(|| Self {
            ignore_annotations: parse_option_matchers(
                secondary.and_then(Value::as_object),
                "ignoreAnnotations",
            ),
        })
    }

    /// One memchr over the file spares every node dispatch of annotation-free files.
    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        memchr(b'!', ctx.source.as_bytes()).is_some()
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        match node.kind() {
            AstKind::Declaration(decl) => {
                if decl.important.is_some() {
                    return;
                }
                let Some((text, value)) = decl_value_raw(ctx.source, decl) else {
                    return;
                };
                self.check_value(decl.span.start, value.start, text, ctx);
            }
            AstKind::SassVariableDeclaration(decl) => {
                let Some(value) = sass_variable_value_span(ctx.source, decl) else {
                    return;
                };
                // The flags (`!default`, `!global`) may sit outside the value span,
                // so scan up to the end of the declaration.
                let end = decl.span.end.max(value.end);
                let Some(tail) = ctx.source.get(value.start as usize..end as usize) else {
                    return;
                };
                let text = tail.trim_end_matches(|c: char| c == ';' || c.is_ascii_whitespace());
                if ends_with_important(text) {
                    return;
                }
                self.check_value(decl.span.start, value.start, text, ctx);
            }
            _ => {}
        }
    }
}

crate::impl_rule_runner!(
    AnnotationNoUnknown,
    run = [Declaration, SassVariableDeclaration]
);

/// PostCSS marks a declaration important when its last token is `!important`
/// (`! important` and any case included).
fn ends_with_important(text: &str) -> bool {
    let text = text.trim_end();
    let Some(at) = text.len().checked_sub("important".len()) else {
        return false;
    };
    text.get(at..)
        .is_some_and(|tail| tail.eq_ignore_ascii_case("important"))
        && text[..at].trim_end().ends_with('!')
}

// ---------------------------------------------------------------------------
// Value scanner
// ---------------------------------------------------------------------------

/// Calls `found(start, end)` for every `word` node of `text` that starts with `!`.
///
/// Single pass, no allocation, never panics. Every reported range starts and ends
/// on an ASCII byte or on the end of `text`, so it is always a valid slice.
fn for_each_annotation(text: &str, mut found: impl FnMut(usize, usize)) {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            byte if byte <= b' ' => i += 1,
            b'/' if bytes.get(i + 1) == Some(&b'*') => i = comment_end(bytes, i),
            b'/' | b',' | b':' | b'(' | b')' => i += 1,
            b'"' | b'\'' => i = string_end(bytes, i),
            _ => {
                let start = i;
                i = word_end(bytes, start);
                if bytes.get(i) != Some(&b'(') {
                    if bytes[start] == b'!' {
                        found(start, i);
                    }
                } else if bytes[start..i].eq_ignore_ascii_case(b"url") {
                    i = scan_url(bytes, i + 1, &mut found);
                } else {
                    // A function name is not a word; its arguments are scanned by the loop.
                    i += 1;
                }
            }
        }
    }
}

/// `postcss-value-parser` looks for `*/` starting at the `/`, so `/*/` is a
/// complete comment. An unclosed comment runs to the end.
fn comment_end(bytes: &[u8], open: usize) -> usize {
    memchr::memmem::find(&bytes[open..], b"*/").map_or(bytes.len(), |offset| open + offset + 2)
}

/// Index after the string that starts at `open` (the end when it is unclosed).
fn string_end(bytes: &[u8], open: usize) -> usize {
    let quote = bytes[open];
    let mut i = open + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            byte if byte == quote => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

/// End of the word that starts at `start`; the first byte is never a delimiter.
fn word_end(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = (i + 2).min(bytes.len()),
            byte if byte <= b' '
                || matches!(byte, b'"' | b'\'' | b',' | b':' | b'/' | b'(' | b')') =>
            {
                break;
            }
            _ => i += 1,
        }
    }
    i
}

/// Handles the argument of `url(`, `from` being the index after the `(`.
///
/// An unquoted body is a single word node (up to the first unescaped `)`, trimmed).
/// A quoted argument is an ordinary string, so scanning resumes at `from`.
/// Returns the index to continue from.
fn scan_url(bytes: &[u8], from: usize, found: &mut impl FnMut(usize, usize)) -> usize {
    let start = from
        + bytes[from..]
            .iter()
            .take_while(|&&byte| byte <= b' ')
            .count();
    if matches!(bytes.get(start), Some(b'"' | b'\'')) {
        return from;
    }
    let mut end = start;
    while end < bytes.len() && bytes[end] != b')' {
        end += if bytes[end] == b'\\' { 2 } else { 1 };
    }
    let end = end.min(bytes.len());
    let body_end = start
        + bytes[start..end]
            .iter()
            .rposition(|&byte| byte > b' ')
            .map_or(0, |last| last + 1);
    if body_end > start && bytes[start] == b'!' {
        found(start, body_end);
    }
    (end + 1).min(bytes.len())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{AnnotationNoUnknown, for_each_annotation, rejected};
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = AnnotationNoUnknown::NAME;

    // -- Ported from Stylelint ------------------------------------------------

    #[test]
    fn stylelint_ignore_annotations() {
        let pass = [
            "a { color: green !important; }",
            "a { color: green !IMPORTANT; }",
            "a { color: green !ImPoRtAnT; }",
            "a { color: green !--foo--bar; }",
            "a { color: green !--bar; }",
        ];
        let fail = [
            reject(
                "a { color: green !imprtant }",
                None,
                rejected("!imprtant"),
                (1, 18, 1, 27),
            ),
            reject(
                "a { color: green !IMPRTANT }",
                None,
                rejected("!IMPRTANT"),
                (1, 18, 1, 27),
            ),
            reject(
                "a { color: green !ImPrTaNt }",
                None,
                rejected("!ImPrTaNt"),
                (1, 18, 1, 27),
            ),
        ];
        Tester::new(
            NAME,
            json!([true, { "ignoreAnnotations": ["/^--foo-/", "--bar"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_scss_interpolation() {
        let pass = ["a { color: #{$green} !imprtant; }"];
        Tester::new(NAME, json!([true]), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    // -- Our own cases --------------------------------------------------------

    #[test]
    fn values_without_unknown_annotations_are_accepted() {
        let pass = [
            "a { color: green; }",
            "a { color: green !important; }",
            "a { color: green ! important; }",
            "a { color: green !important /* comment */; }",
            "a { color: green /* !imprtant */; }",
            "a { content: \"!imprtant\"; }",
            "a { content: '!imprtant'; }",
            "a { content: \"\\\"\"; }",
            "a { background: url(http://example.com/!imprtant.png); }",
            "a { background: url(\"http://example.com/!imprtant.png\"); }",
            "a { background: url('http://example.com/!imprtant.png'); }",
            "a { color: var(--!imprtant); }",
            "a { color: green!imprtant }",
            // A function name is not a word.
            "a { color: green !foo(1); }",
        ];
        Tester::new(NAME, json!([true]), pass, []).test();
    }

    #[test]
    fn unknown_annotations_are_reported_at_their_own_position() {
        let fail = [
            reject(
                "a { color: green/*comment*/!imprtant }",
                None,
                rejected("!imprtant"),
                (1, 28, 1, 37),
            ),
            reject(
                "a { color: var(--foo, !imprtant) }",
                None,
                rejected("!imprtant"),
                (1, 23, 1, 32),
            ),
            reject_warnings(
                "a { color: green !--foo !--bar }",
                None,
                vec![
                    (rejected("!--foo"), (1, 18, 1, 24)),
                    (rejected("!--bar"), (1, 25, 1, 31)),
                ],
            ),
            // Custom properties are declarations too.
            reject(
                "a { --x: !imprtant }",
                None,
                rejected("!imprtant"),
                (1, 10, 1, 19),
            ),
            // The body of an unquoted `url()` is a word.
            reject(
                "a { background: url(!x); }",
                None,
                rejected("!x"),
                (1, 21, 1, 23),
            ),
        ];
        Tester::new(NAME, json!([true]), [], fail).test();
    }

    #[test]
    fn a_repeated_annotation_is_reported_at_its_first_occurrence() {
        // PostCSS looks the word up in the declaration text (`rangeBy({ word })`).
        let fail = [reject_warnings(
            "a { color: green !foo !foo }",
            None,
            vec![
                (rejected("!foo"), (1, 18, 1, 22)),
                (rejected("!foo"), (1, 18, 1, 22)),
            ],
        )];
        Tester::new(NAME, json!([true]), [], fail).test();
    }

    #[test]
    fn ignore_annotations_is_case_sensitive_and_accepts_a_single_string() {
        let pass = ["a { color: green !foo; }"];
        let fail = [reject(
            "a { color: green !FOO; }",
            None,
            rejected("!FOO"),
            (1, 18, 1, 22),
        )];
        Tester::new(
            NAME,
            json!([true, { "ignoreAnnotations": "foo" }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn scss_variable_flags_are_annotations_unless_ignored() {
        let pass = ["$a: 1;", "$a: 1 !important;", "$a: 1 ! important;"];
        let fail = [
            reject("$a: 1 !default;", None, rejected("!default"), (1, 7, 1, 15)),
            reject("$a: 1 !global;", None, rejected("!global"), (1, 7, 1, 14)),
            // Only the last `!important` is the flag.
            reject_warnings(
                "$a: 1 !important !default;",
                None,
                vec![
                    (rejected("!important"), (1, 7, 1, 17)),
                    (rejected("!default"), (1, 18, 1, 26)),
                ],
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();

        let ignored = [
            "$a: 1 !default;",
            "$a: 1 !default !global;",
            "a { $b: 2 !global; }",
        ];
        Tester::new(
            NAME,
            json!([true, { "ignoreAnnotations": ["default", "global"] }]),
            ignored,
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn scss_interpolated_property_with_unknown_annotation_matches_stylelint() {
        // Stylelint checks the declaration value even when the property name is
        // interpolated, and reports the unknown annotation.
        let fail = [reject(
            "a { #{$p}: green !imprtant; }",
            None,
            rejected("!imprtant"),
            (1, 18, 1, 27),
        )];
        Tester::new(NAME, json!([true]), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less_variables_are_not_declarations() {
        let pass = ["@a: 1 !imprtant;"];
        Tester::new(NAME, json!([true]), pass, [])
            .with_custom_syntax("postcss-less")
            .test();
    }

    // -- The scanner ----------------------------------------------------------

    fn annotations(text: &str) -> Vec<&str> {
        let mut words = Vec::new();
        for_each_annotation(text, |start, end| words.push(&text[start..end]));
        words
    }

    #[test]
    fn the_scanner_finds_words_like_postcss_value_parser() {
        let cases: [(&str, &[&str]); 16] = [
            ("!a", &["!a"]),
            ("a !b,!c", &["!b", "!c"]),
            ("!a:!b/!c", &["!a", "!b", "!c"]),
            ("x!a", &[]),
            ("'!a' !b", &["!b"]),
            ("'!a", &[]),
            ("/* !a */ !b", &["!b"]),
            ("/* !a", &[]),
            // `*/` is searched from the `/`, so `/*/` is a complete comment.
            ("/*/ !a */", &["!a"]),
            ("!f(!g)", &["!g"]),
            ("url(!a)", &["!a"]),
            ("URL( !a b )", &["!a b"]),
            ("url(!a", &["!a"]),
            ("url('!a')", &[]),
            ("url(a\\)!b)", &[]),
            ("url()", &[]),
        ];
        for (text, expected) in cases {
            assert_eq!(annotations(text), expected, "{text:?}");
        }
    }

    #[test]
    fn the_scanner_never_panics_and_reports_valid_slices() {
        const ALPHABET: [&str; 12] = [
            "!", "/", "*", "(", ")", "\"", "'", "\\", "url", " ", "é", "a",
        ];
        let mut level = vec![String::new()];
        for _ in 0..4 {
            level = level
                .iter()
                .flat_map(|prefix| ALPHABET.iter().map(move |piece| format!("{prefix}{piece}")))
                .collect();
            for text in &level {
                for_each_annotation(text, |start, end| {
                    assert!(start < end, "{text:?}");
                    assert!(
                        text.is_char_boundary(start) && text.is_char_boundary(end),
                        "{text:?}"
                    );
                    assert!(text[start..end].starts_with('!'), "{text:?}");
                });
            }
        }
    }
}
