//! Disallows invalid `@charset` rules (`at-charset-rule-no-invalid`).
//!
//! Every `@charset` rule is checked for six invariants, reported in this order:
//!
//! 1. no leading byte order mark;
//! 2. the rule is the very first node of the stylesheet (no whitespace or comment before it);
//! 3. the at-rule name is lowercase;
//! 4. exactly one ASCII space follows the name;
//! 5. the parameter starts with a double-quoted label (`/^"[^"]*"/`);
//! 6. a `;` directly follows the closing quote (no extra content, block, or trailing
//!    whitespace/comment).
//!
//! `oxc_css_parser` rejects several malformed `@charset` constructs, so the rule does not rely
//! on the AST. It tokenizes the source the way PostCSS does (`afterName`, `between` and
//! `params` of an `AtRule`) and runs once per file, only when the source mentions `@charset`.
//! The tokenizer only knows `/* */` comments, so `//` comments in SCSS/Less are not understood.

use std::borrow::Cow;

use oxc_css_parser::Span;
use serde_json::Value;

use crate::{context::LintContext, rules::CssRule};

const REASON_BYTE_ORDER_MARK: &str = "expected no byte order mark before it";
const REASON_POSITION: &str = "expected it to be at the very start of the stylesheet";
const REASON_NAME: &str = "expected it to be lowercase";
const REASON_SPACE: &str = "expected a single space after it";
const REASON_QUOTES: &str = "expected double quotes around the encoding label";
const REASON_SEMICOLON: &str = "expected a semicolon directly after the closing quote";

fn rejected(reason: &str) -> String {
    format!("Invalid \"@charset\" rule, {reason}")
}

crate::define_oxstyle_rule! {
    /// Check the placement and spelling of `@charset` rules.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/at-charset-rule-no-invalid>
    ///
    /// ### What it does
    ///
    /// Enable with `true`; there are no secondary options. `@charset` must start the file with
    /// no byte order mark, whitespace, or comment before it. It must be lowercase, followed by
    /// one ASCII space, a double-quoted label, and an immediate semicolon. The rule checks the
    /// form, not the encoding name.
    ///
    /// Accepted at the start of a file:
    ///
    /// ```css
    /// @charset "utf-8";
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid falling back to another encoding. Browsers ignore an invalid
    /// `@charset` and decode the stylesheet with the referring document's encoding or UTF-8.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @charset 'utf-8';
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @charset "utf-8";
    /// ```
    "at-charset-rule-no-invalid", correctness,
    short_description = "Disallow invalid `@charset` rules.";
    #[derive(Debug, Default, Clone, Copy)]
    pub struct AtCharsetRuleNoInvalid;
}

impl CssRule for AtCharsetRuleNoInvalid {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        matches!(primary, Some(Value::Bool(true))).then_some(Self)
    }

    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        contains_charset_at_word(ctx.source)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        let has_bom = ctx.has_bom;
        let mut tokens = CssTokens::new(source);
        let mut at_statement_start = true;
        let mut bracket_depth = 0usize;
        while let Some(token) = tokens.next() {
            match token.kind {
                TokenKind::Space | TokenKind::Comment => {}
                TokenKind::OpenParen | TokenKind::OpenBracket => {
                    bracket_depth += 1;
                    at_statement_start = false;
                }
                TokenKind::CloseParen | TokenKind::CloseBracket => {
                    bracket_depth = bracket_depth.saturating_sub(1);
                    at_statement_start = false;
                }
                TokenKind::Semicolon | TokenKind::OpenBrace | TokenKind::CloseBrace
                    if bracket_depth == 0 =>
                {
                    at_statement_start = true;
                }
                TokenKind::AtWord if at_statement_start && bracket_depth == 0 => {
                    if !token.raw[1..].eq_ignore_ascii_case("charset") {
                        at_statement_start = false;
                        continue;
                    }
                    let mut prelude = vec![token];
                    let mut closers: Vec<TokenKind> = Vec::new();
                    while let Some(next_token) = tokens.next() {
                        prelude.push(next_token);
                        match next_token.kind {
                            TokenKind::OpenParen => closers.push(TokenKind::CloseParen),
                            TokenKind::OpenBracket => closers.push(TokenKind::CloseBracket),
                            TokenKind::CloseParen | TokenKind::CloseBracket
                                if closers.last() == Some(&next_token.kind) =>
                            {
                                closers.pop();
                            }
                            _ => {}
                        }
                        if closers.is_empty()
                            && matches!(
                                next_token.kind,
                                TokenKind::Semicolon | TokenKind::OpenBrace | TokenKind::CloseBrace
                            )
                        {
                            break;
                        }
                    }
                    let rule = parse_charset_rule(source, &prelude);
                    let span = rule.span;
                    rule.for_each_reason(has_bom, |reason| {
                        ctx.report(Self::NAME, span, rejected(reason));
                    });
                    at_statement_start = true;
                }
                _ => {
                    at_statement_start = false;
                }
            }
        }
    }
}

crate::impl_rule_runner!(AtCharsetRuleNoInvalid, run_once);

/// Cheap prefilter: is there an `@charset` (ASCII case-insensitive) anywhere in the source?
/// A superset of the real matches, so it never hides a report.
fn contains_charset_at_word(source: &str) -> bool {
    let bytes = source.as_bytes();
    memchr::memchr_iter(b'@', bytes).any(|at| {
        bytes
            .get(at + 1..at + 8)
            .is_some_and(|name| name.eq_ignore_ascii_case(b"charset"))
    })
}

/// The parts of a PostCSS `AtRule` that the rule inspects.
struct CharsetRule<'a> {
    span: Span,
    name: &'a str,
    after_name: &'a str,
    params: Cow<'a, str>,
    has_between: bool,
    has_block: bool,
    ended_without_semicolon: bool,
}

impl CharsetRule<'_> {
    fn for_each_reason(&self, has_bom: bool, mut report: impl FnMut(&'static str)) {
        if has_bom {
            report(REASON_BYTE_ORDER_MARK);
        }
        if self.span.start != 0 {
            report(REASON_POSITION);
        }
        if self.name != "charset" {
            report(REASON_NAME);
        }
        if self.after_name != " " {
            report(REASON_SPACE);
        }
        let label = match_encoding_label(&self.params);
        if label.is_none() {
            report(REASON_QUOTES);
        }
        let has_extra_content = label.is_some_and(|label| label.len() != self.params.len());
        if self.has_between || has_extra_content || self.has_block || self.ended_without_semicolon {
            report(REASON_SEMICOLON);
        }
    }
}

/// Reads the at-rule from its `@charset` token and consumed prelude tokens.
fn parse_charset_rule<'a>(source: &'a str, tokens: &[CssToken<'a>]) -> CharsetRule<'a> {
    let at_word = tokens[0];
    let mut rule_end = at_word.end;
    let mut closers: Vec<TokenKind> = Vec::new();
    let mut has_block = false;
    let mut block_start = None;
    let mut ended_without_semicolon = true;
    let mut next = 1;
    let mut params_end = next;

    // The prelude runs to a top-level `;`, `{`, `}` or the end of the source.
    while next < tokens.len() {
        let token = tokens[next];
        next += 1;
        match token.kind {
            TokenKind::OpenParen => closers.push(TokenKind::CloseParen),
            TokenKind::OpenBracket => closers.push(TokenKind::CloseBracket),
            TokenKind::CloseParen | TokenKind::CloseBracket
                if closers.last() == Some(&token.kind) =>
            {
                closers.pop();
            }
            _ => {}
        }
        if closers.is_empty() {
            match token.kind {
                TokenKind::Semicolon => {
                    ended_without_semicolon = false;
                    rule_end = token.end;
                    break;
                }
                TokenKind::OpenBrace => {
                    ended_without_semicolon = false;
                    has_block = true;
                    block_start = Some(token.start);
                    break;
                }
                TokenKind::CloseBrace => break,
                _ => params_end = next,
            }
        } else {
            params_end = next;
        }
    }
    if let Some(block_start) = block_start {
        rule_end = crate::utils::skip_braces(source, block_start);
    }

    // `raws.between`: trailing whitespace and comments of the prelude.
    let mut params = &tokens[1..params_end];
    let mut has_between = false;
    while let Some((last, rest)) = params.split_last() {
        if !last.kind.is_trivia() {
            break;
        }
        has_between = true;
        params = rest;
    }

    // `raws.afterName`: leading whitespace and comments of the prelude.
    let mut after_name = "";
    if let Some(last) = params.last() {
        if ended_without_semicolon {
            rule_end = last.end;
            has_between = false;
        }
        let after_name_start = at_word.end;
        let mut after_name_end = after_name_start;
        while let Some((first, rest)) = params.split_first() {
            if !first.kind.is_trivia() {
                break;
            }
            after_name_end = first.end;
            params = rest;
        }
        after_name = &source[after_name_start..after_name_end];
    } else if ended_without_semicolon {
        rule_end = at_word.end;
        has_between = false;
    }

    let rule = CharsetRule {
        span: Span {
            start: at_word.start as u32,
            end: rule_end as u32,
        },
        name: &at_word.raw[1..],
        after_name,
        params: params_text(source, params),
        has_between,
        has_block,
        ended_without_semicolon,
    };
    rule
}

/// `node.params` with comments removed.
fn params_text<'a>(source: &'a str, params: &[CssToken<'a>]) -> Cow<'a, str> {
    if params.iter().any(|token| token.kind == TokenKind::Comment) {
        Cow::Owned(
            params
                .iter()
                .filter(|token| token.kind != TokenKind::Comment)
                .map(|token| token.raw)
                .collect(),
        )
    } else if let (Some(first), Some(last)) = (params.first(), params.last()) {
        Cow::Borrowed(&source[first.start..last.end])
    } else {
        Cow::Borrowed("")
    }
}

/// Matches `/^"[^"]*"/` at the beginning of `params`.
fn match_encoding_label(params: &str) -> Option<&str> {
    let rest = params.strip_prefix('"')?;
    let closing_quote = rest.find('"')?;
    Some(&params[..closing_quote + 2])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenKind {
    AtWord,
    Space,
    Comment,
    Semicolon,
    OpenBrace,
    CloseBrace,
    OpenParen,
    CloseParen,
    OpenBracket,
    CloseBracket,
    Other,
}

impl TokenKind {
    fn is_trivia(self) -> bool {
        matches!(self, Self::Space | Self::Comment)
    }
}

/// A token with its byte offsets in the source.
#[derive(Debug, Clone, Copy)]
struct CssToken<'a> {
    kind: TokenKind,
    raw: &'a str,
    start: usize,
    end: usize,
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b'\x0C')
}

/// Streaming tokenizer following the PostCSS tokenizer. Tokens are contiguous
/// and cover the whole source.
struct CssTokens<'a> {
    css: &'a str,
    bytes: &'a [u8],
    i: usize,
}

impl<'a> CssTokens<'a> {
    fn new(css: &'a str) -> Self {
        Self {
            css,
            bytes: css.as_bytes(),
            i: 0,
        }
    }
}

impl<'a> Iterator for CssTokens<'a> {
    type Item = CssToken<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let bytes = self.bytes;
        let len = bytes.len();
        let mut i = self.i;
        if i >= len {
            return None;
        }
        let start = i;
        let kind = match bytes[i] {
            byte if is_space(byte) => {
                i += 1;
                while i < len && is_space(bytes[i]) {
                    i += 1;
                }
                TokenKind::Space
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
                TokenKind::Comment
            }
            quote @ (b'"' | b'\'') => {
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' {
                        i = (i + 2).min(len);
                    } else if bytes[i] == quote {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
                TokenKind::Other
            }
            b';' => {
                i += 1;
                TokenKind::Semicolon
            }
            b'{' => {
                i += 1;
                TokenKind::OpenBrace
            }
            b'}' => {
                i += 1;
                TokenKind::CloseBrace
            }
            b'(' => {
                i += 1;
                TokenKind::OpenParen
            }
            b')' => {
                i += 1;
                TokenKind::CloseParen
            }
            b'[' => {
                i += 1;
                TokenKind::OpenBracket
            }
            b']' => {
                i += 1;
                TokenKind::CloseBracket
            }
            b'@' => {
                i += 1;
                while i < len {
                    let byte = bytes[i];
                    if byte == b'\\' {
                        i = (i + 2).min(len);
                    } else if is_space(byte)
                        || matches!(
                            byte,
                            b'"' | b'#'
                                | b'\''
                                | b'('
                                | b')'
                                | b'/'
                                | b';'
                                | b'['
                                | b']'
                                | b'{'
                                | b'}'
                        )
                    {
                        break;
                    } else {
                        i += 1;
                    }
                }
                if i > start + 1 {
                    TokenKind::AtWord
                } else {
                    TokenKind::Other
                }
            }
            _ => {
                i += 1;
                while i < len {
                    let byte = bytes[i];
                    if byte == b'\\' {
                        i = (i + 2).min(len);
                    } else if is_space(byte)
                        || matches!(
                            byte,
                            b'"' | b'\'' | b'(' | b')' | b';' | b'[' | b']' | b'{' | b'}'
                        )
                        || (byte == b'/' && i + 1 < len && bytes[i + 1] == b'*')
                    {
                        break;
                    } else {
                        i += 1;
                    }
                }
                TokenKind::Other
            }
        };
        self.i = i;
        Some(CssToken {
            kind,
            raw: &self.css[start..i],
            start,
            end: i,
        })
    }
}

#[cfg(test)]
fn tokenize(css: &str) -> Vec<CssToken<'_>> {
    CssTokens::new(css).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        AtCharsetRuleNoInvalid, contains_charset_at_word, match_encoding_label, rejected, tokenize,
    };
    use crate::{
        Syntax,
        config::Config,
        project::pass::lint_once,
        rules::CssRule,
        tester::{Tester, reject, reject_warnings},
    };

    const QUOTES: &str = "expected double quotes around the encoding label";
    const POSITION: &str = "expected it to be at the very start of the stylesheet";
    const LOWERCASE: &str = "expected it to be lowercase";
    const SPACE: &str = "expected a single space after it";
    const SEMICOLON: &str = "expected a semicolon directly after the closing quote";
    const BOM: &str = "expected no byte order mark before it";

    // Ports of the Stylelint tests that go through the regular tester.
    #[test]
    fn stylelint_default_config() {
        let pass = &[
            "@charset \"utf-8\";",
            "@charset \"utf-8\";\na { color: red; }",
            "@charset \"UTF-8\";",
            "@charset \"windows-1252\";",
            "@charset \"\";",
            "@charset \"not-an-encoding\";",
            "a { color: red; }",
            "\u{FEFF}a { color: red; }",
            "/* @charset 'utf-8'; */\na { color: red; }",
            "a { content: \"@charset 'utf-8';\"; }",
        ];
        let fail = &[
            reject("@charset 'utf-8';", None, rejected(QUOTES), (1, 1, 1, 18)),
            reject("@charset utf-8;", None, rejected(QUOTES), (1, 1, 1, 16)),
            reject(
                "@CHARSET \"utf-8\";",
                None,
                rejected(LOWERCASE),
                (1, 1, 1, 18),
            ),
            reject("@charset  \"utf-8\";", None, rejected(SPACE), (1, 1, 1, 19)),
            reject("@charset\"utf-8\";", None, rejected(SPACE), (1, 1, 1, 17)),
            reject("@charset\t\"utf-8\";", None, rejected(SPACE), (1, 1, 1, 18)),
            reject("@charset\n\"utf-8\";", None, rejected(SPACE), (1, 1, 2, 9)),
            reject(
                "@charset /* foo */ \"utf-8\";",
                None,
                rejected(SPACE),
                (1, 1, 1, 28),
            ),
            reject(
                "@charset \"utf-8\" ;",
                None,
                rejected(SEMICOLON),
                (1, 1, 1, 19),
            ),
            reject(
                "@charset \"utf-8\"",
                None,
                rejected(SEMICOLON),
                (1, 1, 1, 17),
            ),
            reject(
                "\n@charset \"utf-8\";",
                None,
                rejected(POSITION),
                (2, 1, 2, 18),
            ),
            reject(
                "/* foo */\n@charset \"utf-8\";",
                None,
                rejected(POSITION),
                (2, 1, 2, 18),
            ),
            reject(
                "a { color: red; }\n@charset \"utf-8\";",
                None,
                rejected(POSITION),
                (2, 1, 2, 18),
            ),
            reject(
                "@charset \"utf-8\";\n@charset \"utf-8\";",
                None,
                rejected(POSITION),
                (2, 1, 2, 18),
            ),
            reject_warnings(
                "@CHARSET  \"utf-8\";",
                None,
                vec![
                    (rejected(LOWERCASE), (1, 1, 1, 19)),
                    (rejected(SPACE), (1, 1, 1, 19)),
                ],
            ),
            reject(
                "\u{FEFF}@charset \"utf-8\";",
                None,
                rejected(BOM),
                (1, 1, 1, 18),
            ),
            reject_warnings(
                "\u{FEFF}@charset 'utf-8';",
                None,
                vec![
                    (rejected(BOM), (1, 1, 1, 18)),
                    (rejected(QUOTES), (1, 1, 1, 18)),
                ],
            ),
        ];
        Tester::new(AtCharsetRuleNoInvalid::NAME, json!([true]), pass, fail).test();
    }

    // Ports of the Stylelint tests for constructs `oxc_css_parser` does not parse; they bypass
    // the tester and call the engine directly.
    #[test]
    fn stylelint_cases_the_parser_rejects() {
        let config =
            Config::from_json_str(r#"{"rules":{"at-charset-rule-no-invalid":true}}"#).unwrap();
        let rules = crate::rules::build_rule_set(config.rules());
        for (code, reason, expected_span) in [
            (
                "@charset \"utf-8\" {}\na { color: red; }",
                SEMICOLON,
                (1, 1, 1, 20),
            ),
            (
                "@charset \"utf-8\"{}\na { color: red; }",
                SEMICOLON,
                (1, 1, 1, 19),
            ),
            (
                "@charset \"utf-8\"\n@import \"foo.css\";",
                SEMICOLON,
                (1, 1, 2, 19),
            ),
            ("@charset \"utf-8\" foo;", SEMICOLON, (1, 1, 1, 22)),
            (
                "@media all {\n  @charset \"utf-8\";\n}",
                POSITION,
                (2, 3, 2, 20),
            ),
        ] {
            let pass = lint_once(code, Syntax::Css, &rules, false);
            assert_eq!(pass.warnings.len(), 1, "code: {code:?}");
            let warning = &pass.warnings[0];
            assert_eq!(
                warning.text,
                format!("{} ({})", rejected(reason), AtCharsetRuleNoInvalid::NAME),
                "code: {code:?}"
            );
            assert_eq!(
                (
                    warning.line,
                    warning.column,
                    warning.end_line,
                    warning.end_column
                ),
                expected_span,
                "code: {code:?}"
            );
        }
    }

    #[test]
    fn other_valid_charset_rules_are_accepted() {
        let pass = &["@charset \"iso-8859-15\";", "@charset \"utf-8\";\na {}"];
        Tester::new(AtCharsetRuleNoInvalid::NAME, json!([true]), pass, &[]).test();
    }

    #[test]
    fn a_rule_that_is_not_first_is_reported_at_its_own_position() {
        let fail = &[
            reject(
                " @charset \"utf-8\";",
                None,
                rejected(POSITION),
                (1, 2, 1, 19),
            ),
            reject(
                "a {}\n@charset \"utf-8\";",
                None,
                rejected(POSITION),
                (2, 1, 2, 18),
            ),
            reject(
                "@Charset \"utf-8\";",
                None,
                rejected(LOWERCASE),
                (1, 1, 1, 18),
            ),
        ];
        Tester::new(AtCharsetRuleNoInvalid::NAME, json!([true]), [], fail).test();
    }

    #[test]
    fn extra_content_after_the_label_is_a_missing_semicolon() {
        let fail = &[reject(
            "@charset \"utf-8\" extra;",
            None,
            rejected(SEMICOLON),
            (1, 1, 1, 24),
        )];
        Tester::new(AtCharsetRuleNoInvalid::NAME, json!([true]), [], fail).test();
    }

    #[test]
    fn a_bare_charset_reports_the_space_and_the_label() {
        let fail = &[reject_warnings(
            "@charset;",
            None,
            vec![
                (rejected(SPACE), (1, 1, 1, 10)),
                (rejected(QUOTES), (1, 1, 1, 10)),
            ],
        )];
        Tester::new(AtCharsetRuleNoInvalid::NAME, json!([true]), [], fail).test();
    }

    #[test]
    fn every_broken_invariant_is_reported_in_a_fixed_order() {
        let fail = &[reject_warnings(
            " @CHARSET\t'utf-8' ;",
            None,
            vec![
                (rejected(POSITION), (1, 2, 1, 20)),
                (rejected(LOWERCASE), (1, 2, 1, 20)),
                (rejected(SPACE), (1, 2, 1, 20)),
                (rejected(QUOTES), (1, 2, 1, 20)),
                (rejected(SEMICOLON), (1, 2, 1, 20)),
            ],
        )];
        Tester::new(AtCharsetRuleNoInvalid::NAME, json!([true]), [], fail).test();
    }

    #[test]
    fn only_true_enables_the_rule() {
        let configure = |primary: Option<&serde_json::Value>| {
            AtCharsetRuleNoInvalid::from_configuration(primary, None).is_some()
        };
        assert!(configure(Some(&json!(true))));
        assert!(!configure(Some(&json!(false))));
        assert!(!configure(Some(&json!("always"))));
        assert!(!configure(None));
    }

    #[test]
    fn the_prefilter_looks_for_a_charset_at_word_ignoring_case() {
        assert!(contains_charset_at_word("@charset \"utf-8\";"));
        assert!(contains_charset_at_word("a{}\n@CHARSET 'x';"));
        assert!(!contains_charset_at_word("@media all {}"));
        assert!(!contains_charset_at_word("@charse"));
        assert!(!contains_charset_at_word("charset @"));
    }

    #[test]
    fn the_label_matcher_follows_the_postcss_regex() {
        assert_eq!(match_encoding_label("\"utf-8\""), Some("\"utf-8\""));
        assert_eq!(match_encoding_label("\"utf-8\" foo"), Some("\"utf-8\""));
        assert_eq!(match_encoding_label("\"\""), Some("\"\""));
        assert_eq!(match_encoding_label("'utf-8'"), None);
        assert_eq!(match_encoding_label("\"utf-8"), None);
        assert_eq!(match_encoding_label(""), None);
    }

    #[test]
    fn tokens_cover_the_source_without_gaps_or_overlaps() {
        let source = "@charset \"é\" /* c */ ; a[b='}'] { c: d\\; } a\\é{} /* open";
        let mut expected_start = 0;
        for token in tokenize(source) {
            assert_eq!(token.start, expected_start);
            assert_eq!(&source[token.start..token.end], token.raw);
            expected_start = token.end;
        }
        assert_eq!(expected_start, source.len());
    }
}
