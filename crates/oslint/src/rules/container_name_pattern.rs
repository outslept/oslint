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
use regex::Regex;
use serde_json::{Map, Value};

use crate::context::LintContext;
use crate::rules::Rule;
use crate::utils::ast::decl_value_raw;
use crate::utils::reference::{BASIC_KEYWORDS, in_set_ignore_case};
use crate::utils::scan::{ValNode, parse_value_nodes, scan_statement_head};
use crate::utils::syntax::{has_interpolation, is_standard_syntax_property};
use crate::utils::text::compile_pattern;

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

/// Formats the diagnostic message when `container_name` does not match `pattern`.
#[must_use]
#[inline]
pub fn expected_message(container_name: &str, pattern: &str) -> String {
    format!("Expected \"{container_name}\" to match pattern \"{pattern}\"")
}

/// Logical keywords allowed at the top level of `@container` preludes.
const AT_CONTAINER_KEYWORDS: &[&str] = &["and", "or", "none", "not"];

/// Checks whether a value word is standard CSS syntax (`isStandardSyntaxValue`).
#[inline]
#[must_use]
fn is_standard_syntax_value(val: &str) -> bool {
    !val.starts_with('$') && !val.starts_with('@') && !has_interpolation(val)
}

/// Extracts the at-rule name and `(prelude_slice, prelude_start_offset)` from the raw source.
#[must_use]
fn extract_at_rule_name_and_prelude<'a>(
    source: &'a str,
    at_rule: &AtRule<'a>,
) -> Option<(&'a str, &'a str, u32)> {
    let raw = source.get(at_rule.span.start as usize..at_rule.span.end as usize)?;
    let rest = raw.strip_prefix('@')?;
    let name_len = rest
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
        .count();
    let name = &rest[..name_len];
    let prelude_start = 1 + name_len;
    let (end, _) = scan_statement_head(raw, prelude_start);
    let prelude_raw = &raw[prelude_start..end];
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
        for node in parse_value_nodes(val_str, 0) {
            match node {
                ValNode::Div { value: "/" } => break,
                ValNode::Word {
                    value: word,
                    offset,
                } => {
                    if in_set_ignore_case(BASIC_KEYWORDS, word)
                        || !is_standard_syntax_value(word)
                        || self.regex.is_match(word)
                    {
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
                _ => {}
            }
        }
    }

    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        let Some((name, prelude, prelude_start)) =
            extract_at_rule_name_and_prelude(ctx.source, at_rule)
        else {
            return;
        };
        if !name.eq_ignore_ascii_case("container") || has_interpolation(prelude) {
            return;
        }
        for node in parse_value_nodes(prelude, 0) {
            if let ValNode::Word {
                value: word,
                offset,
            } = node
            {
                if in_set_ignore_case(AT_CONTAINER_KEYWORDS, word) || self.regex.is_match(word) {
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
