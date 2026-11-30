//! Disallows invalid preludes for at-rules (`at-rule-prelude-no-invalid`).
//!
//! # Checked Constructs
//!
//! Standard CSS at-rules with non-empty preludes are validated against their
//! W3C / `css-tree` specification grammars (`lexer.matchAtrulePrelude(name, params)`):
//!
//! 1. **Validated at-rules** (case-insensitive):
//!    - `@layer`: `<layer-name>#` where `<layer-name> = <custom-ident> ('.' <custom-ident>)*`
//!    - `@property`: `<custom-property-name>#` (`<dashed-ident>#`)
//!    - `@scope`: `[ ( <scope-start> ) ]? [ to ( <scope-end> ) ]?`
//!    - `@font-palette-values`, `@position-try`: `<dashed-ident>`
//!    - `@color-profile`: `<dashed-ident> | device-cmyk`
//!    - `@counter-style`: `<counter-style-name>` (`<custom-ident>` excluding `none`)
//!    - `@font-feature-values`: `<family-name>#` (`<string> | <custom-ident>+`)
//!    - `@keyframes` (and vendor-prefixed variants): `<keyframes-name>` (`<custom-ident> | <string>`)
//!    - `@charset`: `<string>`
//!
//! 2. **Ignored constructs**:
//!    - Unknown or custom at-rules without a prelude grammar in `css-tree`
//!      (where `lexer.matchAtrulePrelude` returns `SyntaxReferenceError` rather
//!      than `SyntaxMatchError`).
//!    - Non-standard preprocessor constructs (`isStandardSyntaxAtRule`) and
//!      preludes containing SCSS/Less interpolation (`#{$var}`, `@{var}`).

use oxc_css_parser::ast::Stylesheet;
use serde_json::{Map, Value};

use crate::context::LintContext;
use crate::rules::Rule;
use crate::utils::options::{OptionMatcher, options_matches, parse_option_matchers};
use crate::utils::reference::is_css_wide_keyword;
use crate::utils::scan::for_each_standard_at_rule;
use crate::utils::text::skip_quoted;
use crate::utils::{has_interpolation, strip_comments};

crate::define_stx_lint! {
    /// Disallow invalid preludes for at-rules.
    ///
    /// Validates at-rule preludes against W3C / `css-tree` grammars (such as
    /// `@layer`, `@property`, `@scope`, `@font-palette-values`, `@position-try`,
    /// `@color-profile`, `@counter-style`, and `@font-feature-values`).
    "at-rule-prelude-no-invalid", correctness, recommended = true,
    short_description = "Disallow invalid preludes for at-rules.";
    #[derive(Debug, Default)]
    pub struct AtRulePreludeNoInvalid {
        /// Compiled matchers from `{ "ignoreAtRules": [...] }`.
        ignore_at_rules: Vec<OptionMatcher>,
    }
}

#[inline]
#[must_use]
fn rejected(at_rule: &str, prelude: &str) -> String {
    format!("Invalid prelude \"{prelude}\" for at-rule \"{at_rule}\"")
}

impl AtRulePreludeNoInvalid {
    /// Constructs a configured [`AtRulePreludeNoInvalid`] rule instance from raw
    /// Stylelint secondary options.
    #[must_use]
    pub fn new(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore_at_rules: parse_option_matchers(secondary, "ignoreAtRules"),
        }
    }
}

impl Rule for AtRulePreludeNoInvalid {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        for_each_standard_at_rule(ctx.source, |at_rule| {
            let clean_params = strip_comments(at_rule.prelude);
            let clean_prelude = clean_params.trim();
            // In Stylelint, `lexer.matchAtrulePrelude(name, params)` only reports
            // `SyntaxMatchError` when `params` is non-empty; an empty prelude either
            // matches or returns a non-`SyntaxMatchError` error.
            if !clean_prelude.is_empty()
                && !has_interpolation(at_rule.prelude)
                && !options_matches(&self.ignore_at_rules, at_rule.name)
                && !is_valid_at_rule_prelude(&at_rule.name.to_ascii_lowercase(), clean_prelude)
            {
                ctx.report(
                    Self::NAME,
                    at_rule.prelude_span,
                    rejected(at_rule.at_name, at_rule.prelude),
                );
            }
        });
    }
}

/// Validates a non-empty `prelude` against the W3C / `css-tree` specification
/// grammar for `at_rule_lower`.
///
/// Returns `true` if valid or if `at_rule_lower` has no prelude grammar in
/// `css-tree` (in which case `css-tree` returns `SyntaxReferenceError` rather
/// than `SyntaxMatchError`).
#[must_use]
fn is_valid_at_rule_prelude(at_rule_lower: &str, prelude: &str) -> bool {
    match at_rule_lower {
        "layer" => is_valid_layer_prelude(prelude),
        "property" => is_valid_property_prelude(prelude),
        "scope" => is_valid_scope_prelude(prelude),
        "font-palette-values" | "position-try" => is_dashed_ident(prelude),
        "color-profile" => prelude.eq_ignore_ascii_case("device-cmyk") || is_dashed_ident(prelude),
        "counter-style" => is_custom_ident(prelude) && !prelude.eq_ignore_ascii_case("none"),
        "font-feature-values" => is_valid_font_feature_values_prelude(prelude),
        "keyframes" | "-webkit-keyframes" | "-moz-keyframes" | "-o-keyframes" => {
            is_custom_ident(prelude) || is_quoted_string(prelude)
        }
        "charset" => is_quoted_string(prelude),
        _ => true,
    }
}

/// `@layer`: empty prelude or `<layer-name>#`, where `<layer-name> = <custom-ident> ('.' <custom-ident>)*`.
#[must_use]
fn is_valid_layer_prelude(prelude: &str) -> bool {
    if prelude.is_empty() {
        return true;
    }
    for item in prelude.split(',') {
        let item = item.trim();
        if item.is_empty() {
            return false;
        }
        for segment in item.split('.') {
            if !is_custom_ident(segment) {
                return false;
            }
        }
    }
    true
}

/// `@property`: `<custom-property-name>#` (one or more comma-separated `<dashed-ident>`s).
#[must_use]
fn is_valid_property_prelude(prelude: &str) -> bool {
    if prelude.is_empty() {
        return false;
    }
    for item in prelude.split(',') {
        if !is_dashed_ident(item.trim()) {
            return false;
        }
    }
    true
}

/// `@scope`: `[ ( <scope-start> ) ]? [ to ( <scope-end> ) ]?`.
#[must_use]
fn is_valid_scope_prelude(prelude: &str) -> bool {
    let mut s = prelude.trim();
    if s.is_empty() {
        return true;
    }
    // Optional `(<scope-start>)`
    if s.starts_with('(') {
        let Some(after_first) = consume_parenthesized_group(s) else {
            return false;
        };
        s = after_first.trim_start();
        if s.is_empty() {
            return true;
        }
    }
    // Optional `to (<scope-end>)`
    if s.len() >= 2 && s[..2].eq_ignore_ascii_case("to") {
        let after_to = s[2..].trim_start();
        if after_to.starts_with('(')
            && let Some(rest) = consume_parenthesized_group(after_to)
        {
            return rest.trim().is_empty();
        }
    }
    false
}

/// Consumes a balanced `(...)` group from the start of `s`, returning the remaining slice.
#[must_use]
fn consume_parenthesized_group(s: &str) -> Option<&str> {
    let bytes = s.as_bytes();
    if bytes.first().copied() != Some(b'(') {
        return None;
    }
    let mut depth: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            i = skip_quoted(bytes, i);
            continue;
        }
        if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth -= 1;
            if depth == 0 {
                return Some(&s[i + 1..]);
            }
        }
        i += 1;
    }
    None
}

/// `@font-feature-values`: `<family-name>#`, where `<family-name> = <string> | <custom-ident>+`.
#[must_use]
fn is_valid_font_feature_values_prelude(prelude: &str) -> bool {
    if prelude.is_empty() {
        return false;
    }
    for family in prelude.split(',') {
        let family = family.trim();
        if family.is_empty() {
            return false;
        }
        if is_quoted_string(family) {
            continue;
        }
        let mut count = 0;
        for word in family.split_ascii_whitespace() {
            if !is_custom_ident(word) {
                return false;
            }
            count += 1;
        }
        if count == 0 {
            return false;
        }
    }
    true
}

/// Returns `true` if `s` is a valid `<dashed-ident>` (starts with `--` and is a valid CSS ident).
#[inline]
#[must_use]
fn is_dashed_ident(s: &str) -> bool {
    s.len() > 2 && s.starts_with("--") && is_css_ident(s)
}

/// Returns `true` if `s` is a valid `<custom-ident>` (valid CSS ident and not a CSS-wide keyword).
#[inline]
#[must_use]
fn is_custom_ident(s: &str) -> bool {
    is_css_ident(s) && !is_css_wide_keyword(s)
}

/// Returns `true` if `s` is a valid CSS identifier.
#[must_use]
fn is_css_ident(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    if bytes[0] == b'-' {
        if bytes.len() < 2 || bytes[1].is_ascii_digit() {
            return false;
        }
    } else if !is_ident_start(bytes[0]) {
        return false;
    }
    bytes.iter().copied().all(is_ident_char)
}

/// Returns `true` if `s` is a single properly quoted string literal (`"..."` or `'...'`).
#[must_use]
fn is_quoted_string(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() < 2 {
        return false;
    }
    let quote = bytes[0];
    if quote != b'"' && quote != b'\'' {
        return false;
    }
    let mut i = 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            return i + 1 == bytes.len();
        }
        i += 1;
    }
    false
}

/// Returns `true` if `b` can start a CSS identifier (ASCII letter, `_`, `-`, or non-ASCII byte).
#[inline]
#[must_use]
const fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'-' || b >= 0x80
}

/// Returns `true` if `b` can continue a CSS identifier.
#[inline]
#[must_use]
const fn is_ident_char(b: u8) -> bool {
    is_ident_start(b) || b.is_ascii_digit()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject};
    use serde_json::json;

    #[test]
    fn default_options() {
        let pass = vec![
            "@layer;",
            "@layer foo;",
            "@media (min-width: 100px) {}",
            "@counter-style foo {}",
            "@property --foo {}",
            "@property --foo, --bar {}",
            "@foo bar;",
        ];

        let fail = vec![
            reject(
                "@layer \"foo\";",
                None,
                rejected("@layer", "\"foo\""),
                (1, 8, 1, 13),
            ),
            reject(
                "@property  foo {}",
                None,
                rejected("@property", "foo"),
                (1, 12, 1, 15),
            ),
            reject(
                "@scope .foo {}",
                None,
                rejected("@scope", ".foo"),
                (1, 8, 1, 12),
            ),
            reject(
                "@font-palette-values foo {}",
                None,
                rejected("@font-palette-values", "foo"),
                (1, 22, 1, 25),
            ),
            reject(
                "@font-feature-values #foo {}",
                None,
                rejected("@font-feature-values", "#foo"),
                (1, 22, 1, 26),
            ),
        ];

        Tester::new(AtRulePreludeNoInvalid::NAME, json!(true), &pass, &fail).test();
    }

    #[test]
    fn ignore_at_rules() {
        let pass = vec![
            "@property foo;",
            "@font-palette-values foo {}",
            "@font-feature-values #foo {}",
        ];

        Tester::new(
            AtRulePreludeNoInvalid::NAME,
            json!([true, { "ignoreAtRules": ["property", "/^font-/"] }]),
            &pass,
            &[],
        )
        .test();
    }

    #[test]
    fn scope_color_profile_counter_style_and_comments() {
        let pass = vec![
            "@layer foo.bar, baz.qux;",
            "@layer foo /* comment */, bar;",
            "@scope (.card) to (.content) {}",
            "@scope (.card) {}",
            "@scope to (.content) {}",
            "@scope {}",
            "@color-profile --swop5c {}",
            "@color-profile device-cmyk {}",
            "@position-try --custom-pos {}",
            "@font-feature-values \"Font One\", Font Two {}",
            "/* Привет 🎨 */ @property --моё-свойство {}",
        ];

        let fail = vec![
            reject(
                "@counter-style none {}",
                None,
                rejected("@counter-style", "none"),
                (1, 16, 1, 20),
            ),
            reject(
                "@color-profile swop5c {}",
                None,
                rejected("@color-profile", "swop5c"),
                (1, 16, 1, 22),
            ),
            reject(
                "@position-try custom-pos {}",
                None,
                rejected("@position-try", "custom-pos"),
                (1, 15, 1, 25),
            ),
            reject(
                "/* Привет 🎨 */ @property /* comment */ foo /* comment */ {}",
                None,
                rejected("@property", "foo"),
                (1, 40, 1, 43),
            ),
        ];

        Tester::new(AtRulePreludeNoInvalid::NAME, json!(true), &pass, &fail).test();
    }

    #[test]
    fn scss_and_less_non_standard_constructs() {
        let scss_pass = vec!["@property #{$name} {}", "@layer #{$layer-name};"];
        Tester::new(AtRulePreludeNoInvalid::NAME, json!(true), &scss_pass, &[])
            .with_custom_syntax("postcss-scss")
            .test();

        let less_pass = vec!["@property: 10px;\n.box { width: @property; }", "@layer();"];
        Tester::new(AtRulePreludeNoInvalid::NAME, json!(true), &less_pass, &[])
            .with_custom_syntax("postcss-less")
            .test();
    }
}
