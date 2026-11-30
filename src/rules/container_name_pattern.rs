//! Specify a pattern for container names (`container-name-pattern`).
//!
//! # Checked Constructs
//!
//! 1. **`container-name` and `container` declarations**:
//!    - Walks top-level words in `container-name` and `container` shorthand values
//!      up to the first `/` separator (`isSlash`).
//!    - Ignores function nodes and parenthesized groups (`if (!isValueWord(node)) return false`),
//!      CSS-wide keywords and `none` (`basicKeywords`), and non-standard preprocessor values
//!      (`isStandardSyntaxValue`).
//! 2. **`@container` at-rules**:
//!    - Walks top-level words in `@container` query preludes.
//!    - Ignores parenthesized query conditions and function calls (`style(...)`, `scroll-state(...)`),
//!      logical keywords (`and`, `or`, `none`, `not`), and non-standard interpolated preludes
//!      (`isStandardSyntaxAtRule`).

use oxc_css_parser::Span;
use oxc_css_parser::ast::{AtRule, Declaration};
use regex::{Regex, RegexBuilder};
use serde_json::{Map, Value};

use crate::context::LintContext;
use crate::rules::Rule;
use crate::utils::ast::decl_value_raw;

crate::define_stx_lint! {
    /// Require container names to match a regular expression.
    ///
    /// Supply a regex string as the primary option, either bare or written
    /// as `/pattern/` with optional `i` for case-insensitive matching. There
    /// are no secondary options. The rule checks `container-name`, names
    /// before `/` in `container`, and names in `@container` queries. It skips
    /// CSS-wide declaration keywords, `none`, and interpolated query preludes.
    ///
    /// With `"^[a-z-]+$"`:
    /// ```css
    /// .card { container: Card / inline-size; } /* reported */
    /// .card { container: card / inline-size; } /* accepted */
    /// ```
    "container-name-pattern", style,
    short_description = "Specify a pattern for container names.";

    #[derive(Debug)]
    pub struct ContainerNamePattern {
        /// Compiled regular expression used to validate container names.
        regex: Regex,
        /// Raw pattern string as configured, preserved for diagnostic formatting.
        raw_pattern: String,
    }
}

impl ContainerNamePattern {
    /// Constructs a [`ContainerNamePattern`] rule instance from the primary option.
    #[must_use]
    pub fn from_config(primary: &Value, _secondary: Option<&Map<String, Value>>) -> Option<Self> {
        let raw_pattern = primary.as_str()?.to_string();
        let regex = compile_pattern(&raw_pattern)?;
        Some(Self { regex, raw_pattern })
    }
}

/// Compiles a primary option string into a [`Regex`], supporting both plain strings
/// (`"foo-.+"`) and JavaScript `/pattern/flags` literals (`"/^foo-bar$/i"`).
#[must_use]
fn compile_pattern(raw: &str) -> Option<Regex> {
    if let Some(rest) = raw.strip_prefix('/')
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
            return Some(re);
        }
    }
    Regex::new(raw).ok()
}

/// Formats the diagnostic message when `container_name` does not match `pattern`.
#[must_use]
#[inline]
pub fn expected_message(container_name: &str, pattern: &str) -> String {
    format!("Expected \"{container_name}\" to match pattern \"{pattern}\"")
}

/// CSS-wide keywords and `none` (`basicKeywords` in Stylelint).
const CSS_WIDE_KEYWORDS: &[&str] = &[
    "initial",
    "inherit",
    "unset",
    "revert",
    "revert-layer",
    "none",
];

/// Logical keywords allowed at the top level of `@container` preludes.
const AT_CONTAINER_KEYWORDS: &[&str] = &["and", "or", "none", "not"];

/// Top-level token produced by [`tokenize_top_level_words`].
#[derive(Debug, PartialEq, Eq)]
enum ValueToken<'a> {
    /// A top-level word token (`(slice, byte_offset)`).
    Word(&'a str, usize),
    /// A top-level `/` separator.
    Slash,
}

/// Advances past a backslash escape in `s` starting at byte index `i`, respecting UTF-8
/// character boundaries.
#[inline]
#[must_use]
fn skip_escape(s: &str, i: usize) -> usize {
    let len = s.len();
    if i + 1 >= len {
        return len;
    }
    let next_len = s[i + 1..].chars().next().map_or(1, char::len_utf8);
    (i + 1 + next_len).min(len)
}

/// Tokenizes top-level words and slashes in the same way `postcss-value-parser` walks top-level
/// nodes when `if (!isValueWord(node)) return false;` is used (skipping functions/parentheses).
#[must_use]
fn tokenize_top_level_words(s: &str) -> Vec<ValueToken<'_>> {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut tokens = Vec::new();
    while i < len {
        let b = bytes[i];
        // Whitespace
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // Comments
        if b == b'/' && i + 1 < len {
            if bytes[i + 1] == b'*' {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
                continue;
            } else if bytes[i + 1] == b'/' {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
        }
        // Strings
        if b == b'"' || b == b'\'' {
            let quote = b;
            i += 1;
            while i < len {
                if bytes[i] == b'\\' {
                    i = skip_escape(s, i);
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        // Div separators: `/`, `,`, `:`
        if b == b'/' {
            tokens.push(ValueToken::Slash);
            i += 1;
            continue;
        }
        if b == b',' || b == b':' {
            i += 1;
            continue;
        }
        // Standalone parentheses `(...)`
        if b == b'(' {
            i = skip_parens(s, i);
            continue;
        }
        if b == b')' {
            i += 1;
            continue;
        }
        // Word or function call `word(...)`
        let start = i;
        while i < len {
            let c = bytes[i];
            if c == b'\\' && i + 1 < len {
                i = skip_escape(s, i);
                continue;
            }
            if c.is_ascii_whitespace()
                || c == b'/'
                || c == b','
                || c == b':'
                || c == b'('
                || c == b')'
                || c == b'"'
                || c == b'\''
            {
                break;
            }
            i += 1;
        }
        // If immediately followed by `(`, it is a function node in postcss-value-parser, not a word
        if i < len && bytes[i] == b'(' {
            i = skip_parens(s, i);
            continue;
        }
        if i > start {
            tokens.push(ValueToken::Word(&s[start..i], start));
        }
    }
    tokens
}

/// Advances past a parenthesized group `(...)` starting at byte index `i`.
#[must_use]
fn skip_parens(s: &str, mut i: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut depth = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if b == b'"' || b == b'\'' {
            let quote = b;
            i += 1;
            while i < len {
                if bytes[i] == b'\\' {
                    i = skip_escape(s, i);
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                i += 1;
                break;
            }
        }
        i += 1;
    }
    i.min(len)
}

/// Checks whether a property name is standard CSS syntax (`isStandardSyntaxProperty`).
#[inline]
#[must_use]
fn is_standard_syntax_property(prop: &str) -> bool {
    !prop.starts_with('$')
        && !prop.starts_with('@')
        && !prop.contains("#{")
        && !prop.contains("@{")
        && !prop.contains("$(")
        && !prop.contains(":extend")
}

/// Checks whether a value word is standard CSS syntax (`isStandardSyntaxValue`).
#[inline]
#[must_use]
fn is_standard_syntax_value(val: &str) -> bool {
    !val.starts_with('$')
        && !val.starts_with('@')
        && !val.contains("#{")
        && !val.contains("@{")
        && !val.contains("$(")
}

/// Extracts the at-rule name and `(prelude_slice, prelude_start_offset)` from the raw source.
#[must_use]
fn extract_at_rule_name_and_prelude<'a>(
    source: &'a str,
    at_rule: &AtRule<'a>,
) -> Option<(&'a str, &'a str, u32)> {
    let raw = source.get(at_rule.span.start as usize..at_rule.span.end as usize)?;
    if !raw.starts_with('@') {
        return None;
    }
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = 1;
    while i < len {
        let b = bytes[i];
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
            i += 1;
        } else {
            break;
        }
    }
    let name = &raw[1..i];

    // Find end of prelude (top-level `{` or `;` or end of span)
    // Find end of prelude (top-level `{` or `;` or end of span)
    let prelude_start = i;
    let mut j = i;
    let mut paren_depth = 0usize;
    let mut interp_depth = 0usize;
    while j < len {
        let b = bytes[j];
        if b == b'\\' {
            j = skip_escape(raw, j);
            continue;
        }
        if b == b'"' || b == b'\'' {
            let quote = b;
            j += 1;
            while j < len {
                if bytes[j] == b'\\' {
                    j = skip_escape(raw, j);
                    continue;
                }
                if bytes[j] == quote {
                    j += 1;
                    break;
                }
                j += 1;
            }
            continue;
        }
        if b == b'/' && j + 1 < len {
            if bytes[j + 1] == b'*' {
                j += 2;
                while j + 1 < len && !(bytes[j] == b'*' && bytes[j + 1] == b'/') {
                    j += 1;
                }
                j = (i + 2).max((j + 2).min(len));
                continue;
            } else if bytes[j + 1] == b'/' {
                j += 2;
                while j < len && bytes[j] != b'\n' {
                    j += 1;
                }
                continue;
            }
        }
        if b == b'{' && j > 0 && matches!(bytes[j - 1], b'#' | b'@' | b'$') {
            interp_depth += 1;
            j += 1;
            continue;
        }
        if b == b'}' && interp_depth > 0 {
            interp_depth -= 1;
            j += 1;
            continue;
        }
        if b == b'(' {
            paren_depth += 1;
        } else if b == b')' {
            paren_depth = paren_depth.saturating_sub(1);
        } else if paren_depth == 0 && interp_depth == 0 && (b == b'{' || b == b';') {
            break;
        }
        j += 1;
    }
    let prelude_raw = &raw[prelude_start..j.min(len)];
    let trimmed_start = prelude_raw.len() - prelude_raw.trim_start().len();
    let prelude_trimmed = prelude_raw.trim();
    let abs_start = at_rule.span.start + (prelude_start + trimmed_start) as u32;
    Some((name, prelude_trimmed, abs_start))
}

impl Rule for ContainerNamePattern {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        // Ignore Less merge declarations (`+:`, `+_:`)
        if !ctx
            .slice_range(decl.name.span().end, decl.colon_span.start)
            .trim()
            .is_empty()
        {
            return;
        }
        let prop = ctx.slice(decl.name.span()).trim();
        if !is_standard_syntax_property(prop) {
            return;
        }
        if !prop.eq_ignore_ascii_case("container") && !prop.eq_ignore_ascii_case("container-name") {
            return;
        }
        let Some((val_str, val_span)) = decl_value_raw(ctx.source, decl) else {
            return;
        };
        for token in tokenize_top_level_words(val_str) {
            match token {
                ValueToken::Slash => break,
                ValueToken::Word(word, offset) => {
                    if CSS_WIDE_KEYWORDS
                        .iter()
                        .any(|kw| kw.eq_ignore_ascii_case(word))
                    {
                        continue;
                    }
                    if !is_standard_syntax_value(word) {
                        continue;
                    }
                    if self.regex.is_match(word) {
                        continue;
                    }
                    let start = val_span.start + offset as u32;
                    let end = start + word.len() as u32;
                    ctx.report(
                        self.name(),
                        Span { start, end },
                        expected_message(word, &self.raw_pattern),
                    );
                }
            }
        }
    }

    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        let Some((name, prelude, prelude_start)) =
            extract_at_rule_name_and_prelude(ctx.source, at_rule)
        else {
            return;
        };
        if !name.eq_ignore_ascii_case("container") {
            return;
        }
        if prelude.contains("#{") || prelude.contains("@{") || prelude.contains("$(") {
            return;
        }
        for token in tokenize_top_level_words(prelude) {
            if let ValueToken::Word(word, offset) = token {
                if AT_CONTAINER_KEYWORDS
                    .iter()
                    .any(|kw| kw.eq_ignore_ascii_case(word))
                {
                    continue;
                }
                if self.regex.is_match(word) {
                    continue;
                }
                let start = prelude_start + offset as u32;
                let end = start + word.len() as u32;
                ctx.report(
                    self.name(),
                    Span { start, end },
                    expected_message(word, &self.raw_pattern),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::expected_message;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = "container-name-pattern";

    #[test]
    fn container_name_pattern_default() {
        let pattern = "foo-.+";
        let pass = [
            "a { color: red; }",
            "a { container-name: initial; }",
            "a { container-name: REVERT; }",
            "a { container: initial / inline-size; }",
            "@container NONE {}",
            "@container foo-bar {}",
            " @CONTAINER foo-bar   {}",
            " @container foo-bar {}",
            "@container foo-bar {\n}",
            "@container foo-bar (width > 400px) {}",
            "@container foo-bar () {}",
            "@container foo-bar style(--cards small) {}",
            "@container foo-bar scroll-state(stuck: top) {}",
            "@container foo-bar (inline-size > 30em), foo-baz style(--large: true) {}",
            "@container foo-bar (inline-size > 30em) and foo-baz style(--large: true) {}",
            "@container () {}",
            "a { container-name: foo-bar; }",
            "a { container: foo-bar / inline-size; }",
            "a { container: foo-bar foo-baz / inline-size }",
            "a { container: foo-bar foo-baz / size scroll-state }",
        ];
        let fail = [
            reject(
                "@container foo {}",
                None,
                expected_message("foo", pattern),
                (1, 12, 1, 15),
            ),
            reject(
                "@container bar {}",
                None,
                expected_message("bar", pattern),
                (1, 12, 1, 15),
            ),
            reject(
                "@container FOO-bar {}",
                None,
                expected_message("FOO-bar", pattern),
                (1, 12, 1, 19),
            ),
            reject(
                "@container foo-bar (), FOO-bar () {}",
                None,
                expected_message("FOO-bar", pattern),
                (1, 24, 1, 31),
            ),
            reject(
                "a { container-name: FOO-bar; }",
                None,
                expected_message("FOO-bar", pattern),
                (1, 21, 1, 28),
            ),
            reject_warnings(
                "@container bar (inline-size > 30em), baz style(--large: true) {}",
                None,
                vec![
                    (expected_message("bar", pattern), (1, 12, 1, 15)),
                    (expected_message("baz", pattern), (1, 38, 1, 41)),
                ],
            ),
            reject_warnings(
                "a { container-name: bar baz; }",
                None,
                vec![
                    (expected_message("bar", pattern), (1, 21, 1, 24)),
                    (expected_message("baz", pattern), (1, 25, 1, 28)),
                ],
            ),
            reject_warnings(
                "a { container: bar baz / inline-size; }",
                None,
                vec![
                    (expected_message("bar", pattern), (1, 16, 1, 19)),
                    (expected_message("baz", pattern), (1, 20, 1, 23)),
                ],
            ),
        ];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn container_name_pattern_regex() {
        let pattern = "/^foo-bar$/";
        let pass = ["@container foo-bar {}"];
        let fail = [reject(
            "@container foo-baz {}",
            None,
            expected_message("foo-baz", pattern),
            (1, 12, 1, 19),
        )];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn container_name_pattern_language_options() {
        let pattern = "foo-.+";
        let fail = [reject(
            "a { container-name: foo; }",
            None,
            expected_message("foo", pattern),
            (1, 21, 1, 24),
        )];
        Tester::new(RULE_NAME, json!([pattern]), [], fail).test();
    }

    #[test]
    #[ignore = "language options not supported"]
    fn container_name_pattern_language_options_accept() {
        Tester::new(
            RULE_NAME,
            json!(["foo-.+"]),
            ["a { container-name: bar; }"],
            [],
        )
        .test();
    }

    #[test]
    fn scss_and_less_interpolations_ignored() {
        let pattern = "^foo-.+$";
        let scss_pass = [
            "a { container-name: $var; }",
            "a { container-name: #{$var}; }",
            "a { container: #{$var} / inline-size; }",
            "@container #{$var} (width > 400px) {}",
        ];
        let scss_fail = [reject(
            "a { container: $var bad-name / inline-size; }",
            None,
            expected_message("bad-name", pattern),
            (1, 21, 1, 29),
        )];
        Tester::new(RULE_NAME, json!([pattern]), scss_pass, scss_fail)
            .with_custom_syntax("postcss-scss")
            .test();

        let less_pass = [
            "a { container-name: @var; }",
            "a { container-name: @{var}; }",
            "@container @{var} (width > 400px) {}",
        ];
        Tester::new(RULE_NAME, json!([pattern]), less_pass, [])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn utf8_escapes_comments_and_case_insensitive_regex() {
        let pattern = "/^foo-.+$/i";
        let pass = [
            "@container FOO-BAR {}",
            "a { container-name: /* comment */ Foo-Bar; }",
            "a { container: Foo-Bar /* comment */ / Bad-After-Slash; }",
        ];
        let fail = [
            reject(
                "a { container-name: \\ä; }",
                None,
                expected_message("\\ä", pattern),
                (1, 21, 1, 23),
            ),
            reject(
                "@container ночной-блок (width > 400px) {}",
                None,
                expected_message("ночной-блок", pattern),
                (1, 12, 1, 23),
            ),
        ];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail).test();
    }
}
