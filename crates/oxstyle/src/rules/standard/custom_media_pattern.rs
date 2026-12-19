//! Specify a pattern for custom media query names (`custom-media-pattern`).
//!
//! # Checked Constructs
//!
//! `@custom-media` at-rules (`root.walkAtRules(/^custom-media$/i)`), at any
//! nesting depth. The name is taken from the start of the params with
//! `/^--(\S+)\b/`; the part after `--` is tested against the pattern and the
//! full `--name` token is reported.
//!
//! The parser rejects `@custom-media --foo` without a media query, so when it
//! produced no statements at all the raw source is scanned instead.

use oxc_css_parser::Span;
use regex::Regex;
use serde_json::Value;

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{ast::at_rule_prelude_span, text::compile_pattern},
};

crate::define_oxstyle_rule! {
    /// Require names defined by `@custom-media` to match a regular expression.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/custom-media-pattern>
    ///
    /// ### What it does
    ///
    /// Supply a bare regex string or `/pattern/` with optional `i` as the
    /// primary option. There are no secondary options. The match excludes
    /// the initial `--` and applies to definitions, not to `@media` uses.
    ///
    /// With `"^[a-z-]+$"`:
    ///
    /// ```css
    /// @custom-media --WideLayout (width >= 60rem);   /* reported */
    /// @custom-media --wide-layout (width >= 60rem); /* accepted */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, require kebab-case names for
    /// consistency with the specifications' examples.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @custom-media --bar (min-width: 30em);
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @custom-media --foo-bar (min-width: 30em);
    /// ```
    "custom-media-pattern", style,
    short_description = "Specify a pattern for custom media query names.";
    #[derive(Debug, Clone)]
    pub struct CustomMediaPattern {
        /// Compiled regular expression used to test the name without `--`.
        regex: Regex,
        /// Pattern as configured, kept for the diagnostic message.
        raw_pattern: String,
    }
}

/// Formats the diagnostic message when `media_name` does not match `pattern`.
fn expected_message(media_name: &str, pattern: &str) -> String {
    format!("Expected \"{media_name}\" to match pattern \"{pattern}\"")
}

/// At-rule name matched by `/^custom-media$/i`.
const CUSTOM_MEDIA: &str = "custom-media";

impl CssRule for CustomMediaPattern {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let raw_pattern = primary?.as_str()?;
        let regex = compile_pattern(raw_pattern)?;
        Some(Self {
            regex,
            raw_pattern: raw_pattern.to_string(),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::AtRule(at_rule) = node.kind() else {
            return;
        };
        let source = ctx.source;
        if !ctx
            .slice(at_rule.name.span)
            .eq_ignore_ascii_case(CUSTOM_MEDIA)
        {
            return;
        }
        let Some(params_span) = at_rule_prelude_span(source, at_rule) else {
            return;
        };
        let Some(params) = source.get(params_span.start as usize..params_span.end as usize) else {
            return;
        };
        if let Some((full_name, name)) = leading_custom_media_name(params) {
            self.check(full_name, name, params_span.start, ctx);
        }
    }

    // `@custom-media --foo` with no media query makes `oxc-css-parser` reject the
    // statement, so fall back to scanning the raw source when nothing was parsed.
    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        if !ctx.stylesheet.statements.is_empty() {
            return;
        }
        let source = ctx.source;
        scan_custom_media(source, |start, full_name, name| {
            self.check(full_name, name, start as u32, ctx);
        });
    }
}

impl CustomMediaPattern {
    /// Tests `name` and reports `full_name` at `start` when it does not match.
    fn check(&self, full_name: &str, name: &str, start: u32, ctx: &mut LintContext<'_>) {
        if self.regex.is_match(name) {
            return;
        }
        let span = Span {
            start,
            end: start + full_name.len() as u32,
        };
        ctx.report(
            Self::NAME,
            span,
            expected_message(full_name, &self.raw_pattern),
        );
    }
}

/// Applies `/^--(\S+)\b/` to the start of `params`.
///
/// Returns the full `--name` token and the name after `--`. `\S+` is greedy and
/// `\b` is ASCII-only in JavaScript, so the match ends at the last position of
/// the leading non-whitespace run where a word character meets a non-word one.
/// The run also stops at `;`, `{` and `}`, which are not part of the params.
fn leading_custom_media_name(params: &str) -> Option<(&str, &str)> {
    let rest = params.strip_prefix("--")?;
    let run_len = rest
        .find(|c: char| c.is_whitespace() || matches!(c, ';' | '{' | '}'))
        .unwrap_or(rest.len());
    let run = &rest.as_bytes()[..run_len];
    let is_word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    (1..=run_len)
        .rev()
        .find(|&end| {
            rest.is_char_boundary(end)
                && is_word(run[end - 1]) != run.get(end).is_some_and(|&byte| is_word(byte))
        })
        .map(|end| (&params[..2 + end], &rest[..end]))
}

/// Calls `found(start, full_name, name)` for every `@custom-media --name` outside
/// strings and comments; `start` is the byte offset of `--name`.
fn scan_custom_media(source: &str, mut found: impl FnMut(usize, &str, &str)) {
    let bytes = source.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        i = match bytes[i] {
            b'/' if bytes.get(i + 1) == Some(&b'*') => skip_block_comment(bytes, i),
            b'/' if bytes.get(i + 1) == Some(&b'/') => skip_line_comment(bytes, i),
            b'"' | b'\'' => skip_string(source, i),
            b'@' => scan_at_sign(source, i, &mut found),
            _ => i + 1,
        };
    }
}

/// Handles an `@` at byte `at`; returns the index to continue scanning from.
fn scan_at_sign(source: &str, at: usize, found: &mut impl FnMut(usize, &str, &str)) -> usize {
    let name_start = at + 1;
    let name_end = name_start + CUSTOM_MEDIA.len();
    let is_custom_media = source
        .get(name_start..name_end)
        .is_some_and(|name| name.eq_ignore_ascii_case(CUSTOM_MEDIA));
    if !is_custom_media {
        return at + 1;
    }
    let bytes = source.as_bytes();
    // `@custom-mediax` is a different at-rule.
    if bytes.get(name_end).is_some_and(|&byte| is_name_char(byte)) {
        return at + 1;
    }
    let params_start = name_end
        + bytes[name_end..]
            .iter()
            .take_while(|byte| byte.is_ascii_whitespace())
            .count();
    match leading_custom_media_name(&source[params_start..]) {
        Some((full_name, name)) => {
            found(params_start, full_name, name);
            params_start + full_name.len()
        }
        None => name_end,
    }
}

/// Returns `true` if `byte` can continue an at-rule name.
fn is_name_char(byte: u8) -> bool {
    !byte.is_ascii_whitespace() && !matches!(byte, b';' | b'{' | b'}' | b'(' | b')' | b',')
}

/// Index after the `/* ... */` comment that starts at `start`.
fn skip_block_comment(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 2;
    while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
        i += 1;
    }
    (i + 2).min(bytes.len())
}

/// Index of the line break that ends the `//` comment starting at `start`.
fn skip_line_comment(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 2;
    while i < bytes.len() && bytes[i] != b'\n' {
        i += 1;
    }
    i
}

/// Index after the quoted string that starts at `start`.
fn skip_string(source: &str, start: usize) -> usize {
    let bytes = source.as_bytes();
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = skip_escape(source, i);
        } else if bytes[i] == quote {
            return i + 1;
        } else {
            i += 1;
        }
    }
    bytes.len()
}

/// Index after the backslash escape at `i`, respecting UTF-8 boundaries.
fn skip_escape(source: &str, i: usize) -> usize {
    let len = source.len();
    if i + 1 >= len {
        return len;
    }
    let next_len = source[i + 1..].chars().next().map_or(1, char::len_utf8);
    (i + 1 + next_len).min(len)
}

crate::impl_rule_runner!(CustomMediaPattern, both = [AtRule]);

#[cfg(test)]
mod tests {
    use super::{
        CustomMediaPattern, expected_message, leading_custom_media_name, scan_custom_media,
    };
    use crate::{
        rules::CssRule,
        tester::{Tester, reject, reject_warnings},
    };
    use serde_json::json;

    const NAME: &str = "custom-media-pattern";

    #[test]
    fn stylelint_string_config() {
        let pattern = "foo-.+";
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
    fn case_sensitive_pattern_without_media_query() {
        let pattern = "^[A-Z][a-z]+-[a-z][a-zA-Z]+$";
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

    /// Stylelint passes `RegExp` objects in these cases, which JSON cannot
    /// express; oxstyle reads `/.../` and `/.../i` strings as regex literals
    /// (deviation D11).
    #[test]
    fn regex_literal_strings_differ_from_stylelint_regexp_objects() {
        let pattern = "/foo-.+/";
        let pass = ["@custom-media --foo-bar (min-width: 0);"];
        let fail = [reject(
            "@custom-media --foa (min-width: 0);",
            None,
            expected_message("--foa", pattern),
            (1, 15, 1, 20),
        )];
        Tester::new(NAME, json!([pattern]), pass, fail).test();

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

    /// Stylelint throws `Unexpected at-rule params` when the params do not match
    /// `/^--(\S+)\b/`; oxstyle skips such at-rules (deviation D12).
    #[test]
    fn malformed_params_differ_from_stylelint_throw() {
        let pass = ["@custom-media foo (x);", "@custom-media --;"];
        Tester::new(NAME, json!(["^ok$"]), pass, []).test();
    }

    #[test]
    fn nested_custom_media_is_checked() {
        let pattern = "^[a-z-]+$";
        let pass = ["a { @custom-media --valid-name (width > 600px); }"];
        let fail = [reject(
            "a { @custom-media --InvalidName (width > 600px); }",
            None,
            expected_message("--InvalidName", pattern),
            (1, 19, 1, 32),
        )];
        Tester::new(NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn leading_name_follows_the_javascript_regex() {
        let cases = [
            ("--foo", Some(("--foo", "foo"))),
            ("--foo-bar (x)", Some(("--foo-bar", "foo-bar"))),
            // `\b` needs a word character on one side, so the trailing `-` is dropped.
            ("--foo-", Some(("--foo", "foo"))),
            ("--a;", Some(("--a", "a"))),
            ("--_", Some(("--_", "_"))),
            ("--ñx", Some(("--ñx", "ñx"))),
            // `\w` is ASCII-only: a non-ASCII tail backtracks to the last ASCII word.
            ("--foo-ñ", Some(("--foo", "foo"))),
            ("--ñ", None),
            ("--", None),
            ("-- x", None),
            ("foo", None),
            ("", None),
        ];
        for (params, expected) in cases {
            assert_eq!(
                leading_custom_media_name(params),
                expected,
                "params {params:?}"
            );
        }
    }

    #[test]
    fn scan_skips_comments_strings_and_longer_names() {
        let cases: [(&str, Vec<(usize, &str)>); 5] = [
            ("@custom-media --a (x);", vec![(14, "--a")]),
            (
                "/* @custom-media --a */ @custom-media --b",
                vec![(38, "--b")],
            ),
            ("\"@custom-media --a\" @custom-media --b", vec![(34, "--b")]),
            ("@custom-mediax --a", vec![]),
            (
                "@CUSTOM-MEDIA\n--a;@custom-media --b",
                vec![(14, "--a"), (32, "--b")],
            ),
        ];
        for (source, expected) in cases {
            let mut actual = Vec::new();
            scan_custom_media(source, |start, full_name, _| {
                actual.push((start, full_name.to_string()));
            });
            let expected: Vec<(usize, String)> = expected
                .into_iter()
                .map(|(start, name)| (start, name.to_string()))
                .collect();
            assert_eq!(actual, expected, "source {source:?}");
        }
    }

    #[test]
    fn scan_survives_every_short_string() {
        const ALPHABET: [char; 11] = ['@', '-', '_', 'a', '/', '*', '\\', '"', ' ', 'ñ', ';'];
        let mut layer = vec![String::new()];
        for length in 0..=4 {
            for tail in &layer {
                scan_custom_media(tail, |_, _, _| {});
                scan_custom_media(&format!("@custom-media {tail}"), |_, _, _| {});
            }
            if length < 4 {
                layer = layer
                    .iter()
                    .flat_map(|text| ALPHABET.iter().map(move |ch| format!("{text}{ch}")))
                    .collect();
            }
        }
    }

    #[test]
    fn non_string_primary_does_not_build_the_rule() {
        for primary in [json!(true), json!(1), json!(["^a$"]), json!(null)] {
            assert!(
                CustomMediaPattern::from_configuration(Some(&primary), None).is_none(),
                "primary {primary} must not build the rule"
            );
        }
        assert!(
            CustomMediaPattern::from_configuration(None, None).is_none(),
            "a missing primary must not build the rule"
        );
    }
}
