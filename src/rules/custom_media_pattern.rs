//! Specify a pattern for custom media query names (`custom-media-pattern`).
//!
//! # Checked Constructs
//!
//! 1. **`@custom-media` at-rules (`root.walkAtRules(/^custom-media$/i)`)**:
//!    - Extracts the leading custom media query name via `/^--(\S+)\b/` from the
//!      at-rule prelude (`atRule.params`).
//!    - Tests the name without the leading `--` prefix against the configured
//!      regular expression, while reporting the full `--name` token span when it
//!      fails to match.

use oxc_css_parser::Span;
use oxc_css_parser::ast::{AtRule, Stylesheet};
use regex::{Regex, RegexBuilder};
use serde_json::{Map, Value};

use crate::context::LintContext;
use crate::rules::Rule;

crate::define_stx_lint! {
    /// Require names defined by `@custom-media` to match a regular expression.
    ///
    /// Supply a bare regex string or `/pattern/` with optional `i` as the
    /// primary option. There are no secondary options. The match excludes
    /// the initial `--` and applies to definitions, not to `@media` uses.
    ///
    /// With `"^[a-z-]+$"`:
    /// ```css
    /// @custom-media --WideLayout (width >= 60rem);   /* reported */
    /// @custom-media --wide-layout (width >= 60rem); /* accepted */
    /// ```
    "custom-media-pattern", style,
    short_description = "Specify a pattern for custom media query names.";

    #[derive(Debug)]
    pub struct CustomMediaPattern {
        /// Compiled regular expression used to test the custom media name (without `--`).
        regex: Regex,
        /// Raw pattern string as configured, preserved for diagnostic formatting.
        raw_pattern: String,
        /// Compiled `/^--(\S+)\b/` extractor matching JavaScript ASCII word boundaries.
        param_regex: Regex,
    }
}

impl CustomMediaPattern {
    /// Constructs a [`CustomMediaPattern`] rule instance from the primary option.
    #[must_use]
    pub fn from_config(primary: &Value, _secondary: Option<&Map<String, Value>>) -> Option<Self> {
        let raw_pattern = primary.as_str()?.to_string();
        let regex = compile_pattern(&raw_pattern)?;
        let param_regex = Regex::new(r"^--(\S+)(?-u:\b)").ok()?;
        Some(Self {
            regex,
            raw_pattern,
            param_regex,
        })
    }
}

/// Compiles a primary option string into a [`Regex`], supporting both plain strings
/// (`"foo-.+"`) and JavaScript `/pattern/flags` literals (`"/foo-.+/i"`).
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

/// Formats the diagnostic message when `media_name` does not match `pattern`.
#[must_use]
#[inline]
pub fn expected_message(media_name: &str, pattern: &str) -> String {
    format!("Expected \"{media_name}\" to match pattern \"{pattern}\"")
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
    let prelude_start = i;
    let mut j = i;
    let mut paren_depth = 0usize;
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
                j = (j + 2).min(len);
                continue;
            } else if bytes[j + 1] == b'/' {
                j += 2;
                while j < len && bytes[j] != b'\n' {
                    j += 1;
                }
                continue;
            }
        }
        if b == b'(' {
            paren_depth += 1;
        } else if b == b')' {
            paren_depth = paren_depth.saturating_sub(1);
        } else if paren_depth == 0 && (b == b'{' || b == b';' || b == b'}') {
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

impl CustomMediaPattern {
    /// Checks `custom_media_name` against `self.regex` and reports `full_name` at `start` on mismatch.
    fn check_custom_media(
        &self,
        full_name: &str,
        custom_media_name: &str,
        start: u32,
        ctx: &mut LintContext<'_>,
    ) {
        if self.regex.is_match(custom_media_name) {
            return;
        }
        let end = start + full_name.len() as u32;
        ctx.report(
            self.name(),
            Span { start, end },
            expected_message(full_name, &self.raw_pattern),
        );
    }
}

impl Rule for CustomMediaPattern {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        let Some((name, prelude, prelude_start)) =
            extract_at_rule_name_and_prelude(ctx.source, at_rule)
        else {
            return;
        };
        if !name.eq_ignore_ascii_case("custom-media") {
            return;
        }
        let Some(caps) = self.param_regex.captures(prelude) else {
            return;
        };
        let (Some(full_name_match), Some(custom_media_name_match)) = (caps.get(0), caps.get(1))
        else {
            return;
        };
        self.check_custom_media(
            full_name_match.as_str(),
            custom_media_name_match.as_str(),
            prelude_start,
            ctx,
        );
    }

    // `@custom-media` with no media query value (e.g. `@custom-media --foo`) causes
    // `oxc-css-parser` to reject the statement, so fall back to scanning the raw source.
    fn check_stylesheet<'a>(&self, ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        if !ast.statements.is_empty() {
            return;
        }
        let src = ctx.source;
        let bytes = src.as_bytes();
        let len = bytes.len();
        let mut i = 0usize;
        while i < len {
            let b = bytes[i];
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
            if b == b'"' || b == b'\'' {
                let quote = b;
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' {
                        i = skip_escape(src, i);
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
            if b != b'@' {
                i += 1;
                continue;
            }
            let name_start = i + 1;
            let name_end = name_start + 12;
            if name_end > len
                || !src.is_char_boundary(name_start)
                || !src.is_char_boundary(name_end)
                || !src[name_start..name_end].eq_ignore_ascii_case("custom-media")
            {
                i += 1;
                continue;
            }
            if name_end < len && is_name_char(bytes[name_end]) {
                i += 1;
                continue;
            }
            let mut j = name_end;
            while j < len && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if let Some(caps) = self.param_regex.captures(&src[j..])
                && let (Some(full_match), Some(name_match)) = (caps.get(0), caps.get(1))
            {
                self.check_custom_media(full_match.as_str(), name_match.as_str(), j as u32, ctx);
                i = j + full_match.end();
            } else {
                i = name_end;
            }
        }
    }
}

/// Returns `true` if `b` can continue an identifier token.
#[inline]
#[must_use]
fn is_name_char(b: u8) -> bool {
    !b.is_ascii_whitespace() && !matches!(b, b';' | b'{' | b'}' | b'(' | b')' | b',')
}

#[cfg(test)]
mod tests {
    use super::expected_message;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const NAME: &str = "custom-media-pattern";

    #[test]
    fn custom_media_pattern_regex_foo() {
        let pattern = "/foo-.+/";
        let pass = [
            "@keyframes foofoo {}",
            "@custom-media --foo-bar (min-width: 0);",
            "@custom-media --foo-foofoo (min-width: 0);",
            "@cUsToM-mEdIa --foo-foofoo (min-width: 0);",
            "@CUSTOM-MEDIA --foo-foofoo (min-width: 0);",
        ];
        let fail = [
            reject(
                "@custom-media --foa-bar (min-width: 0);",
                None,
                expected_message("--foa-bar", pattern),
                (1, 15, 1, 24),
            ),
            reject(
                "@cUsToM-mEdIa --foa-bar (min-width: 0);",
                None,
                expected_message("--foa-bar", pattern),
                (1, 15, 1, 24),
            ),
            reject(
                "@CUSTOM-MEDIA --foa-bar (min-width: 0);",
                None,
                expected_message("--foa-bar", pattern),
                (1, 15, 1, 24),
            ),
            reject(
                "@custom-media --foa (min-width: 0);",
                None,
                expected_message("--foa", pattern),
                (1, 15, 1, 20),
            ),
        ];
        Tester::new(NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn custom_media_pattern_string_foo() {
        let pattern = "foo-.+";
        let pass = [
            "@keyframes foofoo {}",
            "@custom-media --foo-bar (min-width: 0);",
            "@custom-media --foo-foofoo (min-width: 0);",
        ];
        let fail = [
            reject(
                "@custom-media --foa-bar (min-width: 0);",
                None,
                expected_message("--foa-bar", pattern),
                (1, 15, 1, 24),
            ),
            reject(
                "@custom-media --foa (min-width: 0);",
                None,
                expected_message("--foa", pattern),
                (1, 15, 1, 20),
            ),
        ];
        Tester::new(NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn custom_media_pattern_case_sensitive() {
        let pattern = "/^[A-Z][a-z]+-[a-z][a-zA-Z]+$/";
        let pass = [
            "@custom-media --Ape-ageLess",
            "@custom-media --Purr-piratePlant",
        ];
        let fail = [
            reject(
                "@custom-media --ape-ageLess",
                None,
                expected_message("--ape-ageLess", pattern),
                (1, 15, 1, 28),
            ),
            reject(
                "@custom-media --Ape-AgeLess",
                None,
                expected_message("--Ape-AgeLess", pattern),
                (1, 15, 1, 28),
            ),
        ];
        Tester::new(NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn case_insensitive_regex_and_multiple_at_rules() {
        let pattern = "/^foo-[a-z]+$/i";
        let pass = [
            "@custom-media --FOO-BAR (min-width: 30em);",
            "@custom-media --Foo-Baz (max-width: 60em);",
        ];
        let fail = [reject_warnings(
            "@custom-media --bar-baz (min-width: 30em);\n@custom-media --qux (max-width: 60em);",
            None,
            vec![
                (expected_message("--bar-baz", pattern), (1, 15, 1, 24)),
                (expected_message("--qux", pattern), (2, 15, 2, 20)),
            ],
        )];
        Tester::new(NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn scss_and_less_nested_custom_media() {
        let pattern = "^[a-z-]+$";
        let pass = ["a { @custom-media --valid-name (width > 600px); }"];
        for syntax in ["postcss-scss", "postcss-less"] {
            let fail = [reject(
                "a { @custom-media --InvalidName (width > 600px); }",
                None,
                expected_message("--InvalidName", pattern),
                (1, 19, 1, 32),
            )];
            Tester::new(NAME, json!([pattern]), pass, fail)
                .with_custom_syntax(syntax)
                .test();
        }
    }
}
