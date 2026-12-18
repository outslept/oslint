//! Disallows duplicate `@import` rules within a stylesheet (`no-duplicate-at-import-rules`).
//!
//! # Checked Constructs
//!
//! 1. **URI Extraction**: Extracts the imported stylesheet URI from string
//!    literals (`@import "a.css"`) and `url(...)` functions (`@import url("a.css")`,
//!    `@import url(a.css)`), matching `@import` case-insensitively.
//! 2. **Shared Import Conditions (`layer` / `supports`)**: Collects leading
//!    `layer`, `layer(...)`, and `supports(...)` modifiers (normalized by
//!    stripping comments and whitespace) as shared conditions applied to each
//!    media query in the `@import` prelude.
//! 3. **Media Query List Comparison**: Splits media queries on top-level commas,
//!    normalizes each query by stripping comments and whitespace, and reports
//!    an `@import` when its URI was previously imported and either the new
//!    `@import` is unconditional or at least one of its normalized conditions
//!    matches an earlier condition for the same URI.

use std::collections::{HashMap, HashSet};

use crate::{context::LintContext, utils::at_rule_prelude_span};
use oxc_css_parser::ast::{AtRule, Statement, Stylesheet};

crate::define_oxstyle_rule! {
    /// Report duplicate top-level `@import` rules.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/no-duplicate-at-import-rules>
    ///
    /// ### What it does
    ///
    /// Enable with `true`; there are no rule-specific options. A later import
    /// with the same URL is reported if it is unconditional or repeats a
    /// condition from an earlier import, including its layer and supports modifiers.
    ///
    /// ```css
    /// @import "base.css";
    /// @import url("base.css"); /* Duplicate */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid importing a stylesheet more than once. Browsers apply it at each
    /// position, so a later copy can override the imports between them.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @import 'a.css';
    /// @import 'a.css';
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @import "a.css";
    /// @import "b.css";
    /// ```
    "no-duplicate-at-import-rules", suspicious, recommended = true;
    /// Rule implementation for `no-duplicate-at-import-rules`.
        #[derive(Debug, Clone)]
    pub struct NoDuplicateAtImportRules;
}

/// Formats the diagnostic message when a duplicate `@import` rule is found.
#[inline]
#[must_use]
pub fn rejected_message(uri: &str) -> String {
    format!("Duplicate @import rule {uri}")
}

impl crate::rules::CssRule for NoDuplicateAtImportRules {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        Some(NoDuplicateAtImportRules)
    }
    fn run_once<'a>(&self, ctx: &mut crate::lint::context::LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
    }
}

crate::impl_rule_runner!(NoDuplicateAtImportRules, run_once);

impl NoDuplicateAtImportRules {
    fn check_stylesheet<'a>(&self, stylesheet: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        let mut seen: HashMap<&'a str, HashSet<String>> = HashMap::new();

        for stmt in stylesheet.statements {
            let Statement::AtRule(at_rule) = stmt else {
                continue;
            };
            if !at_rule.name.name.eq_ignore_ascii_case("import") {
                continue;
            }

            let Some((uri, conditions)) = parse_import_prelude(ctx, at_rule) else {
                continue;
            };

            if seen.get(uri).is_some_and(|previous| {
                conditions.is_empty() || conditions.iter().any(|key| previous.contains(key))
            }) {
                ctx.report(Self::NAME, at_rule.span, rejected_message(uri));
            } else {
                seen.entry(uri).or_default().extend(conditions);
            }
        }
    }
}

/// A top-level token in an `@import` prelude, mirroring `postcss-value-parser` nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImportToken<'a> {
    /// A quoted string literal (raw slice including quotes).
    String(&'a str),
    /// A function call `name(...)`.
    Func {
        name: &'a str,
        full: &'a str,
        inner: &'a str,
    },
    /// A parenthesized block `(...)` not preceded by a function name.
    Paren(&'a str),
    /// A top-level comma `,`.
    Comma,
    /// A bare word/identifier token.
    Word(&'a str),
}

impl<'a> ImportToken<'a> {
    #[inline]
    #[must_use]
    const fn raw(self) -> &'a str {
        match self {
            Self::String(s) | Self::Paren(s) | Self::Word(s) => s,
            Self::Func { full, .. } => full,
            Self::Comma => ",",
        }
    }
}

/// Extracts the imported URI and normalized condition keys from an `@import` prelude,
/// mirroring Stylelint's `valueParser(getAtRuleParams(atRule))` and `listImportConditions`.
fn parse_import_prelude<'a>(
    ctx: &LintContext<'a>,
    at_rule: &AtRule<'a>,
) -> Option<(&'a str, Vec<String>)> {
    let prelude_span = at_rule_prelude_span(ctx.source, at_rule)?;
    let prelude = ctx.slice(prelude_span);
    let tokens = tokenize_import_prelude(prelude);
    let first = tokens.first()?;

    let uri = match *first {
        ImportToken::String(raw) => unquote(raw),
        ImportToken::Func { name, inner, .. } => {
            if name.eq_ignore_ascii_case("url") {
                let inner_tokens = tokenize_import_prelude(inner);
                if let Some(first_inner) = inner_tokens.first() {
                    match *first_inner {
                        ImportToken::String(s) => unquote(s),
                        ImportToken::Word(w) => w,
                        other => other.raw(),
                    }
                } else {
                    name
                }
            } else {
                name
            }
        }
        ImportToken::Paren(_) => "",
        ImportToken::Comma => ",",
        ImportToken::Word(w) => w,
    };

    let conditions = list_import_conditions(&tokens[1..]);
    Some((uri, conditions))
}

/// Builds the list of normalized import condition keys from the tokens following the URI.
fn list_import_conditions(tokens: &[ImportToken<'_>]) -> Vec<String> {
    if tokens.is_empty() {
        return Vec::new();
    }

    let mut shared_conditions: Vec<String> = Vec::new();
    let mut media: Vec<String> = Vec::new();
    let mut last_media_query = String::new();

    for tok in tokens {
        if media.is_empty() {
            if let ImportToken::Func { name, full, .. } = *tok
                && (name == "supports" || name == "layer")
            {
                let mut cond = String::new();
                append_normalized_condition(&mut cond, full);
                shared_conditions.push(cond);
                continue;
            }
            if let ImportToken::Word("layer") = *tok {
                shared_conditions.push(String::from("layer"));
                continue;
            }
        }

        if matches!(tok, ImportToken::Comma) {
            media.push(std::mem::take(&mut last_media_query));
            continue;
        }

        append_normalized_condition(&mut last_media_query, tok.raw());
    }

    if !last_media_query.is_empty() {
        media.push(last_media_query);
    }

    if !media.is_empty() && shared_conditions.is_empty() {
        return media;
    }
    if media.is_empty() && !shared_conditions.is_empty() {
        return vec![shared_conditions.join(" ")];
    }
    if media.is_empty() {
        return Vec::new();
    }

    let shared_prefix = shared_conditions.join(" ");
    media
        .into_iter()
        .map(|m| format!("{shared_prefix} {m}"))
        .collect()
}

/// Tokenizes an `@import` prelude into top-level `postcss-value-parser`-style nodes,
/// skipping top-level whitespace and `/* ... */` comments.
fn tokenize_import_prelude(s: &str) -> Vec<ImportToken<'_>> {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut tokens = Vec::new();
    let mut i = 0;

    while i < len {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = skip_block_comment(bytes, i);
            continue;
        }
        if bytes[i] == b',' {
            tokens.push(ImportToken::Comma);
            i += 1;
            continue;
        }
        if bytes[i] == b'\'' || bytes[i] == b'"' {
            let start = i;
            i = scan_quoted_string(s, i);
            tokens.push(ImportToken::String(&s[start..i]));
            continue;
        }
        if bytes[i] == b'(' {
            let start = i;
            let (end, _) = scan_balanced_parens(s, i);
            i = end;
            tokens.push(ImportToken::Paren(&s[start..i]));
            continue;
        }
        if bytes[i] == b')' {
            let start = i;
            i += 1;
            tokens.push(ImportToken::Word(&s[start..i]));
            continue;
        }

        let word_start = i;
        while i < len {
            let b = bytes[i];
            if b == b'\\' {
                i = skip_escape(s, i);
                continue;
            }
            if b.is_ascii_whitespace()
                || b == b','
                || b == b'('
                || b == b')'
                || b == b'\''
                || b == b'"'
                || (b == b'/' && i + 1 < len && bytes[i + 1] == b'*')
            {
                break;
            }
            i += 1;
        }

        let name = &s[word_start..i];
        if i < len && bytes[i] == b'(' {
            let paren_open = i;
            let (end, inner_end) = scan_balanced_parens(s, paren_open);
            i = end;
            tokens.push(ImportToken::Func {
                name,
                full: &s[word_start..end],
                inner: &s[paren_open + 1..inner_end],
            });
        } else {
            tokens.push(ImportToken::Word(name));
        }
    }

    tokens
}

/// Appends `raw` to `out` with all `/* ... */` comments and whitespace removed.
fn append_normalized_condition(out: &mut String, raw: &str) {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = skip_block_comment(bytes, i);
            continue;
        }
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let ch = raw[i..].chars().next().unwrap_or(' ');
        if !ch.is_whitespace() {
            out.push(ch);
        }
        i += ch.len_utf8();
    }
}

/// Scans a quoted string starting at `quote_idx` and returns the byte index after the closing quote.
fn scan_quoted_string(s: &str, quote_idx: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let quote = bytes[quote_idx];
    let mut i = quote_idx + 1;
    while i < len {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
        } else if bytes[i] == quote {
            return i + 1;
        } else {
            i += 1;
        }
    }
    len
}

/// Scans balanced parentheses starting at `open_paren_idx` (`'('`).
/// Returns `(after_close_idx, inner_end_idx)`.
fn scan_balanced_parens(s: &str, open_paren_idx: usize) -> (usize, usize) {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut depth: u32 = 1;
    let mut i = open_paren_idx + 1;

    while i < len {
        match bytes[i] {
            b'\\' => {
                i = skip_escape(s, i);
            }
            b'\'' | b'"' => {
                i = scan_quoted_string(s, i);
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i = skip_block_comment(bytes, i);
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return (i + 1, i);
                }
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }

    (len, len)
}

/// Skips a `/* ... */` block comment starting at `start_idx`.
#[inline]
#[must_use]
fn skip_block_comment(bytes: &[u8], start_idx: usize) -> usize {
    let len = bytes.len();
    let mut i = start_idx + 2;
    while i + 1 < len {
        if bytes[i] == b'*' && bytes[i + 1] == b'/' {
            return i + 2;
        }
        i += 1;
    }
    len
}

/// Advances past a backslash escape sequence in `s`, respecting UTF-8 character boundaries.
#[inline]
#[must_use]
fn skip_escape(s: &str, backslash_idx: usize) -> usize {
    if backslash_idx + 1 >= s.len() {
        return s.len();
    }
    backslash_idx
        + 1
        + s[backslash_idx + 1..]
            .chars()
            .next()
            .map_or(1, char::len_utf8)
}

/// Strips matching surrounding single or double quotes from `value`.
#[inline]
#[must_use]
fn unquote(value: &str) -> &str {
    let bytes = value.as_bytes();
    if bytes.len() >= 2
        && (bytes[0] == b'\'' || bytes[0] == b'"')
        && bytes[bytes.len() - 1] == bytes[0]
    {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::rejected_message;
    use crate::tester::{Tester, reject, reject_start};
    use serde_json::json;

    #[test]
    fn stylelint_official_suite() {
        let msg_a = rejected_message("a.css");

        let accept = [
            r#"@import "a.css";"#,
            "@import url('a.css');",
            "@import url(a.css);",
            r#"@import url("a.css") projection, tv;"#,
            "@import 'a.css'; @import 'b.css';",
            "@import url('a.css') projection; @import url('a.css') tv;",
            r#"@import "a.css" screen; @import "b.css" tv; @import "a.css" tv;"#,
            r#"@IMPORT "a.css"; @ImPoRt "b.css";"#,
            r#"@import "a.css" supports(display: flex) tv; @import "a.css" layer tv;"#,
            r#"@import "a.css" supports(display: flex); @import "a.css" layer;"#,
            r#"@import "a.css" supports(display: flex) tv; @import "a.css" supports(display: grid) tv;"#,
        ];

        let fail = [
            reject(
                "@import 'a.css'; @import 'a.css';",
                None,
                &msg_a,
                (1, 18, 1, 33),
            ),
            reject(
                r#"@import url("a.css"); @import url("a.css");"#,
                None,
                &msg_a,
                (1, 23, 1, 43),
            ),
            reject(
                "@import \"a.css\";\n@import 'a.css';",
                None,
                &msg_a,
                (2, 1, 2, 16),
            ),
            reject(
                r#"@import "a.css"; @import 'b.css'; @import url(a.css);"#,
                None,
                &msg_a,
                (1, 35, 1, 53),
            ),
            reject_start(
                "@import url('a.css') tv; @import 'a.css' tv;",
                None,
                &msg_a,
                (1, 26),
            ),
            reject_start(
                "@import url('a.css') tv, projection; @import 'a.css' projection, tv;",
                None,
                &msg_a,
                (1, 38),
            ),
            reject_start(
                "@import url('a.css') tv, projection; @import 'a.css' projection, screen, tv;",
                None,
                &msg_a,
                (1, 38),
            ),
            reject_start(
                "@import url('a.css') tv, projection; @import 'a.css' screen, tv;",
                None,
                &msg_a,
                (1, 38),
            ),
            reject_start(
                "@import url('a.css') /* a comment */ tv; @import 'a.css' tv /* a comment */;",
                None,
                &msg_a,
                (1, 42),
            ),
            reject_start(
                r#"@import "a.css" (min-width : 500px);@import url(a.css) (  min-width:500px   );"#,
                None,
                &msg_a,
                (1, 37),
            ),
            reject_start(
                r#"@import "a.css" tv, (min-width : 500px);@import url(a.css) (  min-width:500px   ), tv;"#,
                None,
                &msg_a,
                (1, 41),
            ),
            reject_start("@IMPORT 'a.css'; @ImPoRt 'a.css';", None, &msg_a, (1, 18)),
            reject(
                r#"@import url("a.css") layer; @import url("a.css") layer;"#,
                None,
                &msg_a,
                (1, 29, 1, 55),
            ),
            reject(
                r#"@import url("a.css") layer(base); @import url("a.css") layer(base);"#,
                None,
                &msg_a,
                (1, 35, 1, 67),
            ),
            reject(
                r#"@import url("a.css") layer(base) supports(display: grid); @import url("a.css") layer(base) supports(display: grid);"#,
                None,
                &msg_a,
                (1, 59, 1, 115),
            ),
            reject(
                r#"@import url("a.css") supports(display: grid); @import url("a.css") supports(display: grid);"#,
                None,
                &msg_a,
                (1, 47, 1, 91),
            ),
            reject(
                r#"@import url("a.css") layer tv; @import url("a.css") layer tv;"#,
                None,
                &msg_a,
                (1, 32, 1, 61),
            ),
            reject(
                r#"@import url("a.css") layer(base) tv; @import url("a.css") layer(base) tv;"#,
                None,
                &msg_a,
                (1, 38, 1, 73),
            ),
            reject(
                r#"@import url("a.css") layer(base) supports(display: grid) tv; @import url("a.css") layer(base) supports(display: grid) tv;"#,
                None,
                &msg_a,
                (1, 62, 1, 121),
            ),
            reject(
                r#"@import url("a.css") layer(base) supports(display: grid) screen, tv; @import url("a.css") layer(base) supports(display: grid) tv;"#,
                None,
                &msg_a,
                (1, 70, 1, 129),
            ),
            reject(
                r#"@import url("a.css") layer; @import url("a.css") layer;"#,
                None,
                &msg_a,
                (1, 29, 1, 55),
            ),
            reject(
                r#"@import url("a.css") supports(display: grid); @import url("a.css") supports(display: grid);"#,
                None,
                &msg_a,
                (1, 47, 1, 91),
            ),
        ];

        Tester::new("no-duplicate-at-import-rules", json!(true), accept, &fail).test();
    }

    #[test]
    fn compares_normalized_conditions_with_their_layer_and_supports() {
        let message = rejected_message("a.css");
        Tester::new(
            "no-duplicate-at-import-rules",
            json!(true),
            [
                "@import 'a.css' layer(one) screen, tv; @import 'a.css' layer(two) tv;",
                "@import 'a.css' supports(selector(:is(a, b))) tv; @import 'a.css' supports(selector(:is(c, b))) tv;",
                "@import 'a.css' supports(selector(:is(a, b))) screen, tv; @import 'a.css' supports(selector(:is(c, b))) screen, tv;",
                "@import 'a.css' screen, screen;",
                "@import 'a.css'; @import 'a.css' screen;",
                r#"@import url("a(1).css"); @import url("a(2).css");"#,
            ],
            [
                reject_start(
                    "@import 'a.css' screen;\n@import 'a.css' screen, tv;\n@import 'a.css' tv;",
                    None,
                    &message,
                    (2, 1),
                ),
                reject_start(
                    "@import 'a.css' screen;\n@import 'a.css';",
                    None,
                    &message,
                    (2, 1),
                ),
                reject(
                    r#"@import url("a(1).css"); @import "a(1).css";"#,
                    None,
                    rejected_message("a(1).css"),
                    (1, 26, 1, 44),
                ),
                reject(
                    "@import /* comment */ 'a.css'; @import 'a.css';",
                    None,
                    &message,
                    (1, 32, 1, 47),
                ),
            ],
        )
        .test();
    }
}
