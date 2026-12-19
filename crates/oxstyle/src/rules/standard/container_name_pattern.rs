//! Specify a pattern for container names (`container-name-pattern`).
//!
//! # Checked Constructs
//!
//! 1. **`container-name` and `container` declarations**:
//!    - Walks top-level words up to the first `/` separator (`isSlash`).
//!    - Ignores functions and parenthesized groups (`if (!isValueWord(node)) return false`),
//!      CSS-wide keywords and `none` (`basicKeywords` plus
//!      `languageOptions.syntax.cssWideKeywords`), and non-standard
//!      preprocessor values (`isStandardSyntaxValue`).
//! 2. **`@container` at-rules**:
//!    - Walks top-level words of the prelude.
//!    - Ignores parenthesized conditions, function calls (`style(...)`,
//!      `scroll-state(...)`), and the logical keywords `and`, `or`, `none`, `not`.
//!      `isStandardSyntaxValue` is not applied to at-rule words.

use oxc_css_parser::{
    Span,
    ast::{AtRule, Declaration},
};
use regex::Regex;
use serde_json::Value;

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        ast::{at_rule_prelude_span, decl_value_raw},
        reference::{BASIC_KEYWORDS, in_set_ignore_case},
        scan::{ValNode, parse_value_nodes},
        syntax::is_standard_syntax_value,
        text::compile_pattern,
    },
};

crate::define_oxstyle_rule! {
    /// Require container names to match a regular expression.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/container-name-pattern>
    ///
    /// ### What it does
    ///
    /// Supply a regex string as the primary option, either bare or written
    /// as `/pattern/` with optional `i` for case-insensitive matching. There
    /// are no secondary options. The rule checks `container-name`, names
    /// before `/` in `container`, and names in `@container` queries. It skips
    /// CSS-wide declaration keywords, `none`, and non-standard preprocessor values.
    ///
    /// With `"^[a-z-]+$"`:
    ///
    /// ```css
    /// .card { container: Card / inline-size; } /* reported */
    /// .card { container: card / inline-size; } /* accepted */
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
    /// @container foo {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @container foo-bar {}
    /// ```
    "container-name-pattern", style,
    short_description = "Specify a pattern for container names.";
    #[derive(Debug, Clone)]
    pub struct ContainerNamePattern {
        /// Compiled regular expression used to validate container names.
        regex: Regex,
        /// Pattern as configured, kept for the diagnostic message.
        raw_pattern: String,
    }
}

/// Formats the diagnostic message when `container_name` does not match `pattern`.
fn expected_message(container_name: &str, pattern: &str) -> String {
    format!("Expected \"{container_name}\" to match pattern \"{pattern}\"")
}

/// Logical keywords allowed at the top level of `@container` preludes.
const AT_CONTAINER_KEYWORDS: &[&str] = &["and", "or", "none", "not"];

impl CssRule for ContainerNamePattern {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let raw_pattern = primary?.as_str()?;
        let regex = compile_pattern(raw_pattern)?;
        Some(Self {
            regex,
            raw_pattern: raw_pattern.to_string(),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        match node.kind() {
            AstKind::Declaration(decl) => self.check_declaration(decl, ctx),
            AstKind::AtRule(at_rule) => self.check_at_rule(at_rule, ctx),
            _ => {}
        }
    }
}

impl ContainerNamePattern {
    /// `root.walkDecls(/^container(-name)?$/i)`.
    fn check_declaration<'a>(&self, decl: &Declaration<'a>, ctx: &mut LintContext<'a>) {
        let prop = ctx.slice(decl.name.span()).trim();
        if !prop.eq_ignore_ascii_case("container") && !prop.eq_ignore_ascii_case("container-name") {
            return;
        }
        // Less merge declarations (`container+: x`) may carry the `+` between the
        // name and the colon; Stylelint's property name then is not `container`.
        if !ctx
            .slice_range(decl.name.span().end, decl.colon_span.start)
            .trim()
            .is_empty()
        {
            return;
        }
        let Some((value, value_span)) = decl_value_raw(ctx.source, decl) else {
            return;
        };
        for node in parse_value_nodes(value, 0) {
            match node {
                // Everything after the slash is the container type.
                ValNode::Div { value: "/" } => break,
                ValNode::Word {
                    value: word,
                    offset,
                } => {
                    if in_set_ignore_case(BASIC_KEYWORDS, word)
                        || ctx.language().is_custom_css_wide_keyword(word)
                        || !is_standard_syntax_value(word)
                        || self.regex.is_match(word)
                    {
                        continue;
                    }
                    self.report_word(word, value_span.start + offset as u32, ctx);
                }
                _ => {}
            }
        }
    }

    /// `root.walkAtRules(/^container$/i)`.
    fn check_at_rule<'a>(&self, at_rule: &AtRule<'a>, ctx: &mut LintContext<'a>) {
        if !ctx
            .slice(at_rule.name.span)
            .eq_ignore_ascii_case("container")
        {
            return;
        }
        let source = ctx.source;
        let Some(prelude_span) = at_rule_prelude_span(source, at_rule) else {
            return;
        };
        let Some(prelude) = source.get(prelude_span.start as usize..prelude_span.end as usize)
        else {
            return;
        };
        for node in parse_value_nodes(prelude, 0) {
            let ValNode::Word {
                value: word,
                offset,
            } = node
            else {
                continue;
            };
            if in_set_ignore_case(AT_CONTAINER_KEYWORDS, word) || self.regex.is_match(word) {
                continue;
            }
            self.report_word(word, prelude_span.start + offset as u32, ctx);
        }
    }

    fn report_word(&self, word: &str, start: u32, ctx: &mut LintContext<'_>) {
        let span = Span {
            start,
            end: start + word.len() as u32,
        };
        ctx.report(Self::NAME, span, expected_message(word, &self.raw_pattern));
    }
}

crate::impl_rule_runner!(ContainerNamePattern, run = [Declaration, AtRule]);

#[cfg(test)]
mod tests {
    use super::{ContainerNamePattern, expected_message};
    use crate::{
        rules::CssRule,
        tester::{Tester, reject, reject_warnings},
    };
    use serde_json::json;

    const NAME: &str = "container-name-pattern";

    #[test]
    fn stylelint_string_config() {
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
            // Stylelint's `languageOptions` test rejects `foo` the same way.
            reject(
                "a { container-name: foo; }",
                None,
                expected_message("foo", pattern),
                (1, 21, 1, 24),
            ),
        ];
        Tester::new(NAME, json!([pattern]), pass, fail).test();
    }

    /// Stylelint passes a `RegExp` object here, which JSON cannot express; oxstyle
    /// reads a `/.../` string as a regex literal (deviation D11).
    #[test]
    fn regex_literal_string_differs_from_stylelint_regexp_object() {
        let pattern = "/^foo-bar$/";
        let pass = ["@container foo-bar {}"];
        let fail = [reject(
            "@container foo-baz {}",
            None,
            expected_message("foo-baz", pattern),
            (1, 12, 1, 19),
        )];
        Tester::new(NAME, json!([pattern]), pass, fail).test();
    }

    /// `syntax.cssWideKeywords` extends `basicKeywords` in `languageOptions`.
    #[test]
    fn stylelint_css_wide_keywords_language_option() {
        let pattern = "foo-.+";
        let pass = ["a { container-name: bar; }"];
        let fail = [reject(
            "a { container-name: foo; }",
            None,
            expected_message("foo", pattern),
            (1, 21, 1, 24),
        )];
        Tester::new(NAME, json!([pattern]), pass, fail)
            .with_language_options(json!({ "syntax": { "cssWideKeywords": ["bar"] } }))
            .test();
    }

    /// Stylelint lower-cases the value before the lookup (`value.toLowerCase()`).
    #[test]
    fn a_custom_css_wide_keyword_matches_the_value_in_any_letter_case() {
        let pass = ["a { container-name: BAR; }"];
        Tester::new(NAME, json!(["foo-.+"]), pass, [])
            .with_language_options(json!({ "syntax": { "cssWideKeywords": ["bar"] } }))
            .test();
    }

    #[test]
    fn non_standard_preprocessor_values_are_skipped() {
        let pattern = "^foo-.+$";
        let scss_pass = [
            "a { container-name: $var; }",
            "a { container-name: #{$var}; }",
            "a { container: #{$var} / inline-size; }",
        ];
        let scss_fail = [reject(
            "a { container: $var bad-name / inline-size; }",
            None,
            expected_message("bad-name", pattern),
            (1, 21, 1, 29),
        )];
        Tester::new(NAME, json!([pattern]), scss_pass, scss_fail)
            .with_custom_syntax("postcss-scss")
            .test();

        let less_pass = [
            "a { container-name: @var; }",
            "a { container-name: @{var}; }",
        ];
        Tester::new(NAME, json!([pattern]), less_pass, [])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn container_type_after_the_slash_is_not_checked() {
        let pass = ["a { container: foo-bar /* comment */ / Bad-After-Slash; }"];
        Tester::new(NAME, json!(["^foo-.+$"]), pass, []).test();
    }

    #[test]
    fn offsets_are_in_bytes_and_columns_in_characters() {
        let pattern = "^foo-.+$";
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
        Tester::new(NAME, json!([pattern]), [], fail).test();
    }

    #[test]
    fn non_string_primary_does_not_build_the_rule() {
        for primary in [json!(true), json!(1), json!(["^a$"]), json!(null)] {
            assert!(
                ContainerNamePattern::from_configuration(Some(&primary), None).is_none(),
                "primary {primary} must not build the rule"
            );
        }
        assert!(
            ContainerNamePattern::from_configuration(None, None).is_none(),
            "a missing primary must not build the rule"
        );
    }
}
