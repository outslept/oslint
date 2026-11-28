//! Specify a list of disallowed words within comments (`comment-word-disallowed-list`).
//!
//! # Checked Constructs
//!
//! 1. **All comments (`root.walkComments`)**:
//!    - Checks both standard CSS block comments (`/* ... */`) and preprocessor
//!      single-line comments (`// ...` in SCSS and Less).
//!    - Strips comment delimiters and trims outer whitespace (`comment.text`), then
//!      evaluates `matchesStringOrRegExp(text, primary) || containsString(text, primary)`.
//! 2. **Ignored comments**:
//!    - Sourcemap comments whose raw source begins with `"/*# "`
//!      (`rawComment.slice(0, 4) === '/*# '`).

use crate::context::LintContext;
use crate::diagnostic::Severity;
use crate::rules::Rule;
use oxc_css_parser::Span;
use oxc_css_parser::token::Comment;
use regex::{Regex, RegexBuilder};
use serde_json::Value;

/// A compiled pattern entry for `comment-word-disallowed-list`.
#[derive(Debug, Clone)]
enum WordPattern {
    /// Plain substring / exact string matcher.
    String { raw: String },
    /// Slash-delimited regular expression matcher.
    Regex { raw: String, regex: Regex },
}

impl WordPattern {
    /// Parses a configured string into either a [`WordPattern::Regex`] (when formatted
    /// as a valid `/pattern/flags` literal) or a [`WordPattern::String`].
    #[must_use]
    fn parse(s: &str) -> Option<Self> {
        if let Some(rest) = s.strip_prefix('/')
            && let Some(rel_last_slash) = rest.rfind('/')
            && rel_last_slash > 0
        {
            let pattern = &rest[..rel_last_slash];
            let flags = &rest[rel_last_slash + 1..];
            if flags
                .bytes()
                .all(|b| matches!(b, b'd' | b'g' | b'i' | b'm' | b's' | b'u' | b'v' | b'y'))
                && let Ok(re) = RegexBuilder::new(pattern)
                    .case_insensitive(flags.contains('i'))
                    .multi_line(flags.contains('m'))
                    .dot_matches_new_line(flags.contains('s'))
                    .build()
            {
                return Some(Self::Regex {
                    raw: s.to_string(),
                    regex: re,
                });
            }
        }
        Some(Self::String { raw: s.to_string() })
    }
}

crate::define_stx_lint! {
    /// Forbid configured text or regex matches inside comments.
    ///
    /// The primary option is a string or a list of strings, including
    /// slash-delimited regexes such as `"/todo/i"`. There are no secondary
    /// options. Literal strings match substrings, not just whole words.
    /// Comments beginning with `/*# ` are skipped.
    ///
    /// With `["TODO"]`:
    /// ```css
    /// /* TODO: remove this */           /* reported */
    /// /* Retained for compatibility */ /* accepted */
    /// ```
    "comment-word-disallowed-list", restriction,
    short_description = "Specify a list of disallowed words within comments.";

    pub struct CommentWordDisallowedList {
        /// Configured disallowed word and regex patterns.
        patterns: Vec<WordPattern>,
        /// Diagnostic severity configured for this rule.
        pub severity: Severity,
    }
}

/// Formats the diagnostic message when a comment matches a disallowed word `pattern`.
#[must_use]
#[inline]
pub fn rejected_msg(pattern: &str) -> String {
    format!("Disallowed word matching pattern \"{pattern}\"")
}

impl CommentWordDisallowedList {
    /// Constructs a [`CommentWordDisallowedList`] rule instance from the primary option.
    #[must_use]
    pub fn from_config(primary: &Value, severity: Severity) -> Option<Self> {
        let mut patterns = Vec::new();
        match primary {
            Value::String(s) => {
                if let Some(p) = WordPattern::parse(s) {
                    patterns.push(p);
                }
            }
            Value::Array(arr) => {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        if let Some(p) = WordPattern::parse(s) {
                            patterns.push(p);
                        }
                    } else if let Some(inner) = item.as_array() {
                        for sub in inner {
                            if let Some(s) = sub.as_str()
                                && let Some(p) = WordPattern::parse(s)
                            {
                                patterns.push(p);
                            }
                        }
                    }
                }
            }
            _ => return None,
        }
        if patterns.is_empty() {
            return None;
        }
        Some(Self { patterns, severity })
    }

    /// Evaluates `matchesStringOrRegExp(text, primary) || containsString(text, primary)`,
    /// returning the matched pattern string and matched substring slice within `text`.
    #[must_use]
    fn find_match<'a, 't>(&'a self, text: &'t str) -> Option<(&'a str, &'t str)> {
        // 1. matchesStringOrRegExp(text, primary)
        for pat in &self.patterns {
            match pat {
                WordPattern::Regex { raw, regex } => {
                    if let Some(m) = regex.find(text) {
                        return Some((raw.as_str(), &text[m.start()..m.end()]));
                    }
                }
                WordPattern::String { raw } => {
                    if text == raw {
                        return Some((raw.as_str(), text));
                    }
                }
            }
        }

        // 2. containsString(text, primary)
        for pat in &self.patterns {
            if let WordPattern::String { raw } = pat
                && !raw.is_empty()
                && let Some(pos) = text.find(raw.as_str())
            {
                return Some((raw.as_str(), &text[pos..pos + raw.len()]));
            }
        }
        None
    }
}

impl Rule for CommentWordDisallowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_comment<'a>(&self, comment: &'a Comment<'a>, ctx: &mut LintContext<'a>) {
        let raw = ctx.slice(comment.span);

        // Return early if sourcemap: `rawComment.slice(0, 4) === '/*# '`
        if raw.starts_with("/*# ") {
            return;
        }

        let text = extract_comment_text(raw);
        let Some((pattern_str, word)) = self.find_match(text) else {
            return;
        };

        let span = if ctx.syntax == oxc_css_parser::Syntax::Less && raw.starts_with("//") {
            // postcss-less ends inline comments at the start of their last token,
            // so `node.rangeBy({ word })` only sees up to that truncated node end.
            let last_start = postcss_last_token_start(raw);
            let last_char_len = raw[last_start..].chars().next().map_or(0, char::len_utf8);
            let truncated_end = (last_start + last_char_len).min(raw.len());
            if !word.is_empty()
                && let Some(idx) = raw[..truncated_end].find(word)
            {
                Span {
                    start: comment.span.start + idx as u32,
                    end: comment.span.start + (idx + word.len()) as u32,
                }
            } else {
                Span {
                    start: comment.span.start,
                    end: comment.span.start + truncated_end as u32,
                }
            }
        } else if !word.is_empty()
            && let Some(idx) = raw.find(word)
        {
            Span {
                start: comment.span.start + idx as u32,
                end: comment.span.start + (idx + word.len()) as u32,
            }
        } else {
            comment.span
        };

        ctx.report(self.name(), span, rejected_msg(pattern_str));
    }
}

/// Computes the byte index of the start of the last PostCSS token in `raw`,
/// reproducing `postcss-less`'s inline comment end-offset quirk (postcss-less#178).
#[must_use]
fn postcss_last_token_start(raw: &str) -> usize {
    let trimmed = raw.trim_end();
    let bytes = trimmed.as_bytes();
    let Some(i) = bytes.len().checked_sub(1) else {
        return 0;
    };
    let word_end = |b: u8| b" \t\n\r\x0c!\"#'():;@[\\]{}".contains(&b);
    if b"():;[]{}".contains(&bytes[i]) {
        return i;
    }
    let mut j = i;
    while j > 0 && !word_end(bytes[j - 1]) {
        j -= 1;
    }
    if j > 0 && b"!#@".contains(&bytes[j - 1]) {
        j -= 1;
    }
    // Ensure `j` lands on a valid UTF-8 character boundary.
    while j > 0 && !trimmed.is_char_boundary(j) {
        j -= 1;
    }
    j
}

/// Extracts and trims the inner text of a comment, matching PostCSS's `comment.text`.
#[must_use]
#[inline]
fn extract_comment_text(raw: &str) -> &str {
    if raw.len() >= 4 && raw.starts_with("/*") && raw.ends_with("*/") {
        raw[2..raw.len() - 2].trim()
    } else if let Some(inner) = raw.strip_prefix("/*") {
        inner.trim()
    } else if let Some(inner) = raw.strip_prefix("//") {
        inner.trim()
    } else {
        raw.trim()
    }
}

#[cfg(test)]
mod tests {
    use super::rejected_msg;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = "comment-word-disallowed-list";
    const BAD_WORD_MSG: &str = "Disallowed word matching pattern \"bad-word\"";
    const TODO_MSG: &str = "Disallowed word matching pattern \"/^TODO:/\"";

    #[test]
    fn single_string() {
        let pass = ["/* comment */", "/*# bad-word */"];
        let fail = [
            reject(
                "/* Comment with bad-word  */",
                None,
                BAD_WORD_MSG,
                (1, 17, 1, 25),
            ),
            reject("/* bad-word */", None, BAD_WORD_MSG, (1, 4, 1, 12)),
            reject("/*** bad-word ***/", None, BAD_WORD_MSG, (1, 6, 1, 14)),
            reject("/*! bad-word */", None, BAD_WORD_MSG, (1, 5, 1, 13)),
            reject("/** bad-word **/", None, BAD_WORD_MSG, (1, 5, 1, 13)),
        ];
        Tester::new(RULE_NAME, json!("bad-word"), pass, fail).test();
    }

    #[test]
    fn array_patterns() {
        let pass = [
            "/* comment */",
            "/* comment comment */",
            "/* comment\ncomment */",
            "/* comment\n\ncomment */",
            "/** comment */",
            "/**** comment ***/",
            "/*\ncomment\n*/",
            "/*\tcomment   */",
            "/*! copyright */",
            "/*# sourcemap */",
            "/*# sourcemap bad-word */",
            "a { color: pink; /* comment */\ntop: 0; }",
            "a {} /* comment */",
            "/* todo */",
            "/* todo: */",
            "/* todo: comment */",
            "/* tOdO: comment */",
            "/* Todo: comment */",
            "/*! Todo: comment */",
            "/*# Todo: comment */",
            "/** TODO: comment **/",
            "/*** TODO: comment ***/",
        ];
        let fail = [
            reject("/* TODO: */", None, TODO_MSG, (1, 4, 1, 9)),
            reject("/* TODO: comment */", None, TODO_MSG, (1, 4, 1, 9)),
            reject(
                "/* TODO: comment\n next line */",
                None,
                TODO_MSG,
                (1, 4, 1, 9),
            ),
            reject(
                "/* TODO: comment\r\n next line */",
                None,
                TODO_MSG,
                (1, 4, 1, 9),
            ),
            reject(
                "/* TODO: comment\n\n next line */",
                None,
                TODO_MSG,
                (1, 4, 1, 9),
            ),
            reject("/*\n TODO: comment */", None, TODO_MSG, (2, 2, 2, 7)),
            reject("/*\r\n TODO: comment */", None, TODO_MSG, (2, 2, 2, 7)),
            reject("/*\n\n TODO: comment */", None, TODO_MSG, (3, 2, 3, 7)),
            reject("/*\r\n\r\n TODO: comment */", None, TODO_MSG, (3, 2, 3, 7)),
            reject("/* bad-word */", None, BAD_WORD_MSG, (1, 4, 1, 12)),
            reject(
                "/* Comment with bad-word */",
                None,
                BAD_WORD_MSG,
                (1, 17, 1, 25),
            ),
            reject(
                "/*! copyright bad-word */",
                None,
                BAD_WORD_MSG,
                (1, 15, 1, 23),
            ),
            reject("/** bad-word **/", None, BAD_WORD_MSG, (1, 5, 1, 13)),
            reject("/*** bad-word ***/", None, BAD_WORD_MSG, (1, 6, 1, 14)),
        ];
        Tester::new(RULE_NAME, json!(["/^TODO:/", "bad-word"]), pass, fail).test();
    }

    #[test]
    fn scss() {
        let pass = ["// comment", "// todo", "// todo:", "// Todo:", "// tOdO:"];
        let fail = [
            reject("// TODO:", None, TODO_MSG, (1, 4, 1, 9)),
            reject("// TODO: comment", None, TODO_MSG, (1, 4, 1, 9)),
            reject("// bad-word", None, BAD_WORD_MSG, (1, 4, 1, 12)),
        ];
        Tester::new(RULE_NAME, json!(["/^TODO:/", "bad-word"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less() {
        let pass = ["// comment", "// todo:", "// Todo:", "// tOdO:"];
        let fail = [
            reject("// TODO:", None, TODO_MSG, (1, 1, 1, 9)),
            reject("// TODO: comment", None, TODO_MSG, (1, 4, 1, 9)),
            reject("// bad-word", None, BAD_WORD_MSG, (1, 1, 1, 5)),
            reject("a{}\n// bad-word x", None, BAD_WORD_MSG, (2, 4, 2, 12)),
        ];
        Tester::new(RULE_NAME, json!(["/^TODO:/", "bad-word"]), pass, fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn regex_literal_array() {
        let pass = ["/* comment */"];
        let fail = [reject("/* TODO: */", None, TODO_MSG, (1, 4, 1, 9))];
        Tester::new(RULE_NAME, json!(["/^TODO:/", "bad-word"]), pass, fail).test();
    }

    #[test]
    fn slash_prefixed_plain_string_not_parsed_as_regex() {
        let pattern = "/path/to/file";
        let pass = ["/* see /PATH/TO/FILE */", "/* see /path/to/other */"];
        let fail = [reject(
            "/* see /path/to/file */",
            None,
            rejected_msg(pattern),
            (1, 8, 1, 21),
        )];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn case_insensitive_regex_and_sourcemap_edge_cases() {
        let pattern = "/fixme/i";
        let pass = [
            "/*# sourceMappingURL=app.css.map FIXME */",
            "/* normal comment */",
        ];
        let fail = [
            reject(
                "/* FIXME: urgent */",
                None,
                rejected_msg(pattern),
                (1, 4, 1, 9),
            ),
            reject(
                "/* fixMe later */",
                None,
                rejected_msg(pattern),
                (1, 4, 1, 9),
            ),
            // `/*#\n` is not `/*# ` (4th byte is `\n`, not space), so Stylelint checks it
            reject("/*#\nFIXME */", None, rejected_msg(pattern), (2, 1, 2, 6)),
        ];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn utf8_and_multiple_comments() {
        let pattern = "плохое-слово";
        let pass = ["/* хороший комментарий */"];
        let fail = [reject_warnings(
            "/* это плохое-слово */ a {} /* и тут плохое-слово */",
            None,
            vec![
                (rejected_msg(pattern), (1, 8, 1, 20)),
                (rejected_msg(pattern), (1, 38, 1, 50)),
            ],
        )];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail).test();

        let less_fail = [reject(
            "// плохое-слово",
            None,
            rejected_msg(pattern),
            (1, 1, 1, 5),
        )];
        Tester::new(RULE_NAME, json!([pattern]), [], less_fail)
            .with_custom_syntax("postcss-less")
            .test();
    }
}
