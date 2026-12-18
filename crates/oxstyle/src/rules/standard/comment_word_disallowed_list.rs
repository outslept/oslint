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
use crate::rules::CssRule;
use oxc_css_parser::token::Comment;
use oxc_css_parser::{Span, Syntax};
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
    fn parse(s: &str) -> Self {
        if let Some(rest) = s.strip_prefix('/')
            && let Some(rel_last_slash) = rest.rfind('/')
            && rel_last_slash > 0
        {
            let pattern = &rest[..rel_last_slash];
            let flags = &rest[rel_last_slash + 1..];
            if flags
                .bytes()
                .all(|b| matches!(b, b'd' | b'g' | b'i' | b'm' | b's' | b'u' | b'v' | b'y'))
                && let Ok(regex) = RegexBuilder::new(pattern)
                    .case_insensitive(flags.contains('i'))
                    .multi_line(flags.contains('m'))
                    .dot_matches_new_line(flags.contains('s'))
                    .build()
            {
                return Self::Regex {
                    raw: s.to_string(),
                    regex,
                };
            }
        }
        Self::String { raw: s.to_string() }
    }
}

crate::define_oxstyle_rule! {
    /// Forbid configured text or regex matches inside comments.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/comment-word-disallowed-list>
    ///
    /// ### What it does
    ///
    /// The primary option is a string or a list of strings, including
    /// slash-delimited regexes such as `"/todo/i"`. There are no secondary
    /// options. Literal strings match substrings, not just whole words.
    /// Comments beginning with `/*# ` are skipped.
    ///
    /// With `["TODO"]`:
    ///
    /// ```css
    /// /* TODO: remove this */           /* reported */
    /// /* Retained for compatibility */ /* accepted */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, disallow `/^TODO:/` and `/^FIXME:/`
    /// to avoid merging unfinished work; `/^!/`, which minifiers keep in production bundles.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// /* TODO: */
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// /* comment */
    /// ```
    "comment-word-disallowed-list", restriction,
    short_description = "Specify a list of disallowed words within comments.";
    #[derive(Debug, Clone)]
    pub struct CommentWordDisallowedList {
        /// Configured disallowed word and regex patterns.
        patterns: Vec<WordPattern>,
    }
}

/// Formats the diagnostic message when a comment matches a disallowed word `pattern`.
fn rejected_message(pattern: &str) -> String {
    format!("Disallowed word matching pattern \"{pattern}\"")
}

impl CssRule for CommentWordDisallowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let mut patterns = Vec::new();
        match primary? {
            Value::String(s) => patterns.push(WordPattern::parse(s)),
            Value::Array(items) => {
                for item in items {
                    match item {
                        Value::String(s) => patterns.push(WordPattern::parse(s)),
                        Value::Array(inner) => patterns.extend(
                            inner
                                .iter()
                                .filter_map(Value::as_str)
                                .map(WordPattern::parse),
                        ),
                        _ => {}
                    }
                }
            }
            _ => return None,
        }
        if patterns.is_empty() {
            return None;
        }
        Some(Self { patterns })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let comments = ctx.comments;
        for comment in comments {
            self.check_comment(comment, ctx);
        }
    }
}

impl CommentWordDisallowedList {
    fn check_comment<'a>(&self, comment: &'a Comment<'a>, ctx: &mut LintContext<'a>) {
        let raw = ctx.slice(comment.span);
        // Return early if sourcemap: `rawComment.slice(0, 4) === '/*# '`
        if raw.starts_with("/*# ") {
            return;
        }
        let text = comment_text(raw);
        let Some((pattern, word)) = self.find_match(text) else {
            return;
        };
        let is_less = ctx.syntax == Syntax::Less;
        let span = word_span(is_less, comment.span, raw, word);
        ctx.report(Self::NAME, span, rejected_message(pattern));
    }

    /// Evaluates `matchesStringOrRegExp(text, primary) || containsString(text, primary)`,
    /// returning the matched pattern string and matched substring slice within `text`.
    fn find_match<'a, 't>(&'a self, text: &'t str) -> Option<(&'a str, &'t str)> {
        // 1. matchesStringOrRegExp(text, primary)
        for pattern in &self.patterns {
            match pattern {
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
        for pattern in &self.patterns {
            if let WordPattern::String { raw } = pattern
                && !raw.is_empty()
                && let Some(pos) = text.find(raw.as_str())
            {
                return Some((raw.as_str(), &text[pos..pos + raw.len()]));
            }
        }
        None
    }
}

/// Mirrors PostCSS `node.rangeBy({ word })`: the first occurrence of `word` in the raw
/// comment, or the whole comment when `word` is empty or not found.
fn word_span(is_less: bool, comment: Span, raw: &str, word: &str) -> Span {
    let at = |idx: usize, len: usize| Span {
        start: comment.start + idx as u32,
        end: comment.start + (idx + len) as u32,
    };
    if is_less && raw.starts_with("//") {
        // postcss-less ends inline comments at the start of their last token,
        // so `rangeBy({ word })` only sees up to that truncated node end.
        let last_start = postcss_last_token_start(raw);
        if !word.is_empty()
            && let Some(idx) = raw[..last_start].find(word)
        {
            return at(idx, word.len());
        }
        let last_char_len = raw[last_start..].chars().next().map_or(0, char::len_utf8);
        return at(0, (last_start + last_char_len).min(raw.len()));
    }
    if !word.is_empty()
        && let Some(idx) = raw.find(word)
    {
        return at(idx, word.len());
    }
    comment
}

/// Computes the byte index of the start of the last PostCSS token in `raw`,
/// reproducing `postcss-less`'s inline comment end-offset quirk (postcss-less#178).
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

/// Returns the trimmed text between the comment delimiters, like PostCSS's `comment.text`.
fn comment_text(raw: &str) -> &str {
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

crate::impl_rule_runner!(CommentWordDisallowedList, run_once);

#[cfg(test)]
mod tests {
    use super::{CommentWordDisallowedList, CssRule, rejected_message};
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = "comment-word-disallowed-list";
    const BAD_WORD_MSG: &str = "Disallowed word matching pattern \"bad-word\"";
    const TODO_MSG: &str = "Disallowed word matching pattern \"/^TODO:/\"";

    #[test]
    fn stylelint_single_string() {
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
    fn stylelint_array_patterns() {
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
    fn stylelint_scss_syntax() {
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
    fn stylelint_less_syntax() {
        // Columns 1 and 5 reproduce postcss-less#178, exactly as the Stylelint test does.
        let pass = ["// comment", "// todo:", "// Todo:", "// tOdO:"];
        let fail = [
            reject("// TODO:", None, TODO_MSG, (1, 1, 1, 9)),
            reject("// TODO: comment", None, TODO_MSG, (1, 4, 1, 9)),
            reject("// bad-word", None, BAD_WORD_MSG, (1, 1, 1, 5)),
        ];
        Tester::new(RULE_NAME, json!(["/^TODO:/", "bad-word"]), pass, fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_regexp_object_config() {
        // Stylelint passes a `RegExp` object; JSON has none, so the `/.../` string form stands in.
        let pass = ["/* comment */"];
        let fail = [reject("/* TODO: */", None, TODO_MSG, (1, 4, 1, 9))];
        Tester::new(RULE_NAME, json!(["/^TODO:/", "bad-word"]), pass, fail).test();
    }

    #[test]
    fn less_inline_comment_end_after_a_rule() {
        // The word is found before the last token, so the truncated end does not apply.
        let fail = [reject(
            "a{}\n// bad-word x",
            None,
            BAD_WORD_MSG,
            (2, 4, 2, 12),
        )];
        Tester::new(RULE_NAME, json!(["bad-word"]), [], fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn slash_prefixed_plain_string_not_parsed_as_regex() {
        // `file` is not a flag list, so the whole string is a literal word.
        let pattern = "/path/to/file";
        let pass = ["/* see /PATH/TO/FILE */", "/* see /path/to/other */"];
        let fail = [reject(
            "/* see /path/to/file */",
            None,
            rejected_message(pattern),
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
                rejected_message(pattern),
                (1, 4, 1, 9),
            ),
            reject(
                "/* fixMe later */",
                None,
                rejected_message(pattern),
                (1, 4, 1, 9),
            ),
            // `/*#\n` is not `/*# ` (4th byte is `\n`, not space), so the comment is checked.
            reject(
                "/*#\nFIXME */",
                None,
                rejected_message(pattern),
                (2, 1, 2, 6),
            ),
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
                (rejected_message(pattern), (1, 8, 1, 20)),
                (rejected_message(pattern), (1, 38, 1, 50)),
            ],
        )];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail).test();

        let less_fail = [reject(
            "// плохое-слово",
            None,
            rejected_message(pattern),
            (1, 1, 1, 5),
        )];
        Tester::new(RULE_NAME, json!([pattern]), [], less_fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn invalid_primary_does_not_build_the_rule() {
        for primary in [json!(1), json!(true), json!({}), json!([]), json!([1])] {
            assert!(
                CommentWordDisallowedList::from_configuration(Some(&primary), None).is_none(),
                "primary {primary} must not build the rule"
            );
        }
        assert!(
            CommentWordDisallowedList::from_configuration(None, None).is_none(),
            "missing primary must not build the rule"
        );
    }
}
