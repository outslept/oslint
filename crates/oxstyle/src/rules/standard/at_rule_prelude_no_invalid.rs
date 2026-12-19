//! Disallows invalid preludes for at-rules (`at-rule-prelude-no-invalid`).
//!
//! # Checked Constructs
//!
//! Standard-syntax at-rules with a non-empty prelude are validated against a hand-written
//! subset of the grammars Stylelint takes from `css-tree` (deviation D13):
//!
//! - `@layer`: `<layer-name>#`, where `<layer-name> = <custom-ident> ('.' <custom-ident>)*`
//! - `@property`: `<dashed-ident>#`
//! - `@scope`: `[ ( <scope-start> ) ]? [ to ( <scope-end> ) ]?`
//! - `@font-palette-values`, `@position-try`: `<dashed-ident>`
//! - `@color-profile`: `<dashed-ident> | device-cmyk`
//! - `@counter-style`: `<custom-ident>` except `none`
//! - `@font-feature-values`: `<family-name>#` (`<string> | <custom-ident>+`)
//! - `@keyframes` and the `-webkit-`, `-moz-`, `-o-` variants: `<custom-ident> | <string>`
//! - `@charset`: `<string>`
//!
//! Every other at-rule is accepted, as are preludes with SCSS/Less interpolation and
//! non-standard preprocessor constructs (skipped by the standard-at-rule scanner).
//!
//! The `ignoreAtRules` secondary option is matched against the name as written
//! (case-sensitively), exactly like Stylelint's `optionsMatches`.

use memchr::memchr;
use serde_json::Value;

use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{
        has_interpolation,
        options::{OptionMatcher, options_matches, parse_option_matchers},
        reference::is_css_wide_keyword,
        scan::for_each_standard_at_rule,
        strip_comments,
        text::skip_quoted,
    },
};

crate::define_oxstyle_rule! {
    /// Disallow invalid preludes for at-rules.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/at-rule-prelude-no-invalid>
    ///
    /// ### What it does
    ///
    /// Validates the prelude of `@layer`, `@property`, `@scope`, `@font-palette-values`,
    /// `@position-try`, `@color-profile`, `@counter-style`, `@font-feature-values`,
    /// `@keyframes` and `@charset` against their specification grammars.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid at-rules that browsers ignore. An invalid prelude
    /// [invalidates the whole block](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Syntax/Error_handling#at-rule_errors).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @property foo {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @property --foo {}
    /// ```
    "at-rule-prelude-no-invalid", correctness, recommended = true,
    short_description = "Disallow invalid preludes for at-rules.";
    #[derive(Debug, Clone)]
    pub struct AtRulePreludeNoInvalid {
        /// Compiled matchers of the `ignoreAtRules` secondary option.
        ignore_at_rules: Vec<OptionMatcher>,
    }
}

/// Formats the diagnostic message; `at_rule` includes the leading `@`.
#[inline]
#[must_use]
fn rejected_message(at_rule: &str, prelude: &str) -> String {
    format!("Invalid prelude \"{prelude}\" for at-rule \"{at_rule}\"")
}

impl CssRule for AtRulePreludeNoInvalid {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        // Stylelint declares no `possible` values for the primary option, so only `true` is valid.
        if !matches!(primary, Some(Value::Bool(true))) {
            return None;
        }
        Some(Self {
            ignore_at_rules: parse_option_matchers(
                secondary.and_then(Value::as_object),
                "ignoreAtRules",
            ),
        })
    }

    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        memchr(b'@', ctx.source.as_bytes()).is_some()
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        for_each_standard_at_rule(ctx.source, |at_rule| {
            // Most at-rules (`@media`, `@import`, ...) have no grammar here: leave before
            // allocating anything.
            let Some(grammar) = grammar_for(at_rule.name) else {
                return;
            };
            if has_interpolation(at_rule.prelude) {
                return;
            }
            let cleaned = strip_comments(at_rule.prelude);
            let cleaned = cleaned.trim();
            // An empty prelude never produces a `SyntaxMatchError` in Stylelint.
            if cleaned.is_empty() || grammar.accepts(cleaned) {
                return;
            }
            // `ignoreAtRules` may run a regex, so it is checked only for an actual error.
            if options_matches(&self.ignore_at_rules, at_rule.name) {
                return;
            }
            ctx.report(
                Self::NAME,
                at_rule.prelude_span,
                rejected_message(at_rule.at_name, at_rule.prelude),
            );
        });
    }
}

crate::impl_rule_runner!(AtRulePreludeNoInvalid, run_once);

/// The prelude grammars this rule knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grammar {
    Layer,
    Property,
    Scope,
    DashedIdent,
    ColorProfile,
    CounterStyle,
    FontFeatureValues,
    Keyframes,
    Charset,
}

const GRAMMARS: &[(&str, Grammar)] = &[
    ("layer", Grammar::Layer),
    ("property", Grammar::Property),
    ("scope", Grammar::Scope),
    ("font-palette-values", Grammar::DashedIdent),
    ("position-try", Grammar::DashedIdent),
    ("color-profile", Grammar::ColorProfile),
    ("counter-style", Grammar::CounterStyle),
    ("font-feature-values", Grammar::FontFeatureValues),
    ("keyframes", Grammar::Keyframes),
    ("-webkit-keyframes", Grammar::Keyframes),
    ("-moz-keyframes", Grammar::Keyframes),
    ("-o-keyframes", Grammar::Keyframes),
    ("charset", Grammar::Charset),
];

/// Finds the grammar of the at-rule `name` (without `@`), ignoring ASCII case.
#[inline]
#[must_use]
fn grammar_for(name: &str) -> Option<Grammar> {
    GRAMMARS
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
        .map(|&(_, grammar)| grammar)
}

impl Grammar {
    /// Returns `true` if the trimmed, comment-free, non-empty `prelude` matches the grammar.
    #[must_use]
    fn accepts(self, prelude: &str) -> bool {
        match self {
            Self::Layer => comma_separated(prelude).all(is_layer_name),
            Self::Property => comma_separated(prelude).all(|item| is_dashed_ident(item.trim())),
            Self::Scope => is_valid_scope_prelude(prelude),
            Self::DashedIdent => is_dashed_ident(prelude),
            Self::ColorProfile => {
                prelude.eq_ignore_ascii_case("device-cmyk") || is_dashed_ident(prelude)
            }
            Self::CounterStyle => is_custom_ident(prelude) && !prelude.eq_ignore_ascii_case("none"),
            Self::FontFeatureValues => is_valid_font_feature_values_prelude(prelude),
            Self::Keyframes => is_custom_ident(prelude) || is_quoted_string(prelude),
            Self::Charset => is_quoted_string(prelude),
        }
    }
}

/// Splits `s` at commas that are not inside a string. Always yields at least one item.
fn comma_separated(s: &str) -> impl Iterator<Item = &str> {
    let bytes = s.as_bytes();
    let mut start = 0;
    let mut done = false;
    std::iter::from_fn(move || {
        if done {
            return None;
        }
        let mut i = start;
        while i < bytes.len() {
            match bytes[i] {
                b',' => break,
                b'"' | b'\'' => i = skip_quoted(bytes, i),
                _ => i += 1,
            }
        }
        let end = i.min(bytes.len());
        let item = &s[start..end];
        if end == bytes.len() {
            done = true;
        } else {
            start = end + 1;
        }
        Some(item)
    })
}

/// `<layer-name> = <custom-ident> ('.' <custom-ident>)*`, surrounding whitespace allowed.
#[must_use]
fn is_layer_name(item: &str) -> bool {
    let item = item.trim();
    !item.is_empty() && item.split('.').all(is_custom_ident)
}

/// `@scope`: `[ ( <scope-start> ) ]? [ to ( <scope-end> ) ]?`.
#[must_use]
fn is_valid_scope_prelude(prelude: &str) -> bool {
    let mut s = prelude.trim();
    if s.is_empty() {
        return true;
    }
    if s.starts_with('(') {
        let Some(rest) = consume_parenthesized_group(s) else {
            return false;
        };
        s = rest.trim_start();
        if s.is_empty() {
            return true;
        }
    }
    // Compare bytes: slicing the `str` could split a multi-byte character.
    if s.as_bytes()
        .get(..2)
        .is_some_and(|head| head.eq_ignore_ascii_case(b"to"))
    {
        // `to` is ASCII, so index 2 is a character boundary.
        let after_to = s[2..].trim_start();
        if let Some(rest) = consume_parenthesized_group(after_to) {
            return rest.trim().is_empty();
        }
    }
    false
}

/// Consumes a balanced `(...)` group from the start of `s`; returns the text after it.
#[must_use]
fn consume_parenthesized_group(s: &str) -> Option<&str> {
    let bytes = s.as_bytes();
    if bytes.first() != Some(&b'(') {
        return None;
    }
    let mut depth = 0_usize;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => {
                i = skip_quoted(bytes, i);
                continue;
            }
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&s[i + 1..]);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// `@font-feature-values`: `<family-name>#`, where `<family-name> = <string> | <custom-ident>+`.
#[must_use]
fn is_valid_font_feature_values_prelude(prelude: &str) -> bool {
    comma_separated(prelude).all(|family| {
        let family = family.trim();
        if is_quoted_string(family) {
            return true;
        }
        let mut words = family.split_ascii_whitespace().peekable();
        words.peek().is_some() && words.all(is_custom_ident)
    })
}

/// A `<dashed-ident>`: a CSS identifier that starts with `--` and has more characters.
#[inline]
#[must_use]
fn is_dashed_ident(s: &str) -> bool {
    s.len() > 2 && s.starts_with("--") && is_css_ident(s)
}

/// A `<custom-ident>`: a CSS identifier that is not a CSS-wide keyword.
#[inline]
#[must_use]
fn is_custom_ident(s: &str) -> bool {
    is_css_ident(s) && !is_css_wide_keyword(s)
}

/// Returns `true` if `s` is a single CSS identifier (escapes allowed).
#[must_use]
fn is_css_ident(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut i = 0;
    if bytes.first() == Some(&b'-') {
        if bytes.len() < 2 || bytes[1].is_ascii_digit() {
            return false;
        }
        i = 1;
    } else if !bytes
        .first()
        .is_some_and(|&b| is_ident_start(b) || b == b'\\')
    {
        return false;
    }
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                // An escape needs a character after the backslash.
                let Some(&next) = bytes.get(i + 1) else {
                    return false;
                };
                if next.is_ascii_hexdigit() {
                    // A hex escape is one to six hex digits followed by at most
                    // one whitespace character that terminates it (`\31 23`).
                    let mut end = i + 1;
                    while end < bytes.len() && end < i + 7 && bytes[end].is_ascii_hexdigit() {
                        end += 1;
                    }
                    match bytes.get(end).copied() {
                        Some(b' ' | b'\t' | b'\n' | 0x0c) => end += 1,
                        Some(b'\r') => {
                            end += 1;
                            if bytes.get(end) == Some(&b'\n') {
                                end += 1;
                            }
                        }
                        _ => {}
                    }
                    i = end;
                } else {
                    i += 2;
                }
            }
            b if is_ident_char(b) => i += 1,
            _ => return false,
        }
    }
    true
}

/// Returns `true` if `s` is exactly one quoted string literal (`"..."` or `'...'`).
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

/// Can `b` start a CSS identifier (ASCII letter, `_`, `-` or a non-ASCII byte)?
#[inline]
#[must_use]
const fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'-' || b >= 0x80
}

/// Can `b` continue a CSS identifier?
#[inline]
#[must_use]
const fn is_ident_char(b: u8) -> bool {
    is_ident_start(b) || b.is_ascii_digit()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = AtRulePreludeNoInvalid::NAME;

    #[test]
    fn stylelint_default_options() {
        // `@property --foo, --bar {}` is rejected by the parser, so it passes trivially.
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
                "@property  foo {}",
                None,
                rejected_message("@property", "foo"),
                (1, 12, 1, 15),
            ),
            reject(
                "@font-palette-values foo {}",
                None,
                rejected_message("@font-palette-values", "foo"),
                (1, 22, 1, 25),
            ),
            reject(
                "@font-feature-values #foo {}",
                None,
                rejected_message("@font-feature-values", "#foo"),
                (1, 22, 1, 26),
            ),
        ];
        Tester::new(RULE_NAME, json!(true), &pass, &fail).test();
    }

    #[test]
    fn stylelint_layer_string_and_scope_without_parentheses() {
        // PostCSS accepts both non-standard preludes; the parser retry handles them
        // and the rule reports the same warnings as Stylelint.
        let fail = vec![
            reject(
                "@layer \"foo\";",
                None,
                rejected_message("@layer", "\"foo\""),
                (1, 8, 1, 13),
            ),
            reject(
                "@scope .foo {}",
                None,
                rejected_message("@scope", ".foo"),
                (1, 8, 1, 12),
            ),
        ];
        Tester::new(RULE_NAME, json!(true), [], &fail).test();
    }

    #[test]
    fn stylelint_ignore_at_rules() {
        // Stylelint passes `/^font-/` as a RegExp object; JSON carries only the string form (D1).
        let pass = vec![
            "@property foo;",
            "@font-palette-values foo {}",
            "@font-feature-values #foo {}",
        ];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreAtRules": ["property", "/^font-/"] }]),
            &pass,
            &[],
        )
        .test();
    }

    #[test]
    fn only_true_enables_the_rule() {
        assert!(AtRulePreludeNoInvalid::from_configuration(Some(&json!(true)), None).is_some());
        assert!(AtRulePreludeNoInvalid::from_configuration(None, None).is_none());
        for primary in [
            json!(false),
            json!(null),
            json!("true"),
            json!(1),
            json!([true]),
            json!({}),
        ] {
            assert!(
                AtRulePreludeNoInvalid::from_configuration(Some(&primary), None).is_none(),
                "primary {primary} must not enable the rule"
            );
        }
    }

    #[test]
    fn ignore_at_rules_compares_the_name_as_written() {
        let fail = vec![reject(
            "@PROPERTY foo {}",
            None,
            rejected_message("@PROPERTY", "foo"),
            (1, 11, 1, 14),
        )];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreAtRules": ["property"] }]),
            [],
            &fail,
        )
        .test();
    }

    #[test]
    fn layer_names_may_be_dotted_and_separated_by_commas_and_comments() {
        let pass = vec![
            "@layer foo.bar, baz.qux;",
            "@layer foo /* comment */, bar;",
            "@layer foo, bar {}",
        ];
        Tester::new(RULE_NAME, json!(true), &pass, &[]).test();
    }

    #[test]
    fn scope_accepts_start_end_or_both_and_nothing_else() {
        let pass = vec![
            "@scope (.card) to (.content) {}",
            "@scope (.card) {}",
            "@scope to (.content) {}",
            "@scope {}",
        ];
        Tester::new(RULE_NAME, json!(true), &pass, &[]).test();
    }

    #[test]
    fn color_profile_position_try_and_counter_style_follow_their_grammars() {
        let pass = vec![
            "@color-profile --swop5c {}",
            "@color-profile device-cmyk {}",
            "@position-try --custom-pos {}",
        ];
        let fail = vec![
            reject(
                "@counter-style none {}",
                None,
                rejected_message("@counter-style", "none"),
                (1, 16, 1, 20),
            ),
            reject(
                "@color-profile swop5c {}",
                None,
                rejected_message("@color-profile", "swop5c"),
                (1, 16, 1, 22),
            ),
            reject(
                "@position-try custom-pos {}",
                None,
                rejected_message("@position-try", "custom-pos"),
                (1, 15, 1, 25),
            ),
        ];
        Tester::new(RULE_NAME, json!(true), &pass, &fail).test();
    }

    #[test]
    fn keyframes_names_must_be_a_single_custom_ident_or_string() {
        let pass = vec!["@keyframes foo {}", "@-webkit-keyframes foo {}"];
        let fail = vec![reject(
            "@keyframes foo bar {}",
            None,
            rejected_message("@keyframes", "foo bar"),
            (1, 12, 1, 19),
        )];
        Tester::new(RULE_NAME, json!(true), &pass, &fail).test();
    }

    #[test]
    fn font_feature_values_accepts_strings_and_custom_ident_sequences() {
        let pass = vec![
            "@font-feature-values \"Font One\", Font Two {}",
            "@font-feature-values Font One { @styleset { nice-style: 12; } }",
        ];
        Tester::new(RULE_NAME, json!(true), &pass, &[]).test();
    }

    #[test]
    fn nested_invalid_preludes_are_reported() {
        let fail = vec![reject_warnings(
            "@media print { @counter-style none {} }\n@property foo {}",
            None,
            vec![
                (rejected_message("@counter-style", "none"), (1, 31, 1, 35)),
                (rejected_message("@property", "foo"), (2, 11, 2, 14)),
            ],
        )];
        Tester::new(RULE_NAME, json!(true), [], &fail).test();
    }

    #[test]
    fn a_prelude_between_comments_is_reported_at_its_own_characters() {
        let pass = vec!["/* Привет 🎨 */ @property /* comment */ --моё-свойство /* c */ {}"];
        let fail = vec![reject(
            "/* Привет 🎨 */ @property /* comment */ foo /* comment */ {}",
            None,
            rejected_message("@property", "foo"),
            (1, 40, 1, 43),
        )];
        Tester::new(RULE_NAME, json!(true), &pass, &fail).test();
    }

    #[test]
    fn unknown_at_rules_and_names_inside_comments_and_strings_are_ignored() {
        let pass = vec![
            "@foo bar baz;",
            "/* @property foo {} */ a { content: \"@property foo\"; }",
        ];
        Tester::new(RULE_NAME, json!(true), &pass, &[]).test();
    }

    #[test]
    fn scss_interpolated_preludes_are_ignored() {
        let pass = vec!["@property #{$name} {}", "@layer #{$layer-name};"];
        Tester::new(RULE_NAME, json!(true), &pass, &[])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less_variables_and_mixin_calls_are_ignored() {
        let pass = vec!["@property: 10px;\n.box { width: @property; }", "@layer();"];
        Tester::new(RULE_NAME, json!(true), &pass, &[])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn media_prelude_grammar_is_not_checked_differs_from_stylelint() {
        // D13: only the hand-written subset of css-tree grammars is validated.
        Tester::new(RULE_NAME, json!(true), ["@media (min-width: ) {}"], &[]).test();
    }

    #[test]
    fn grammar_lookup_ignores_ascii_case_and_knows_only_listed_names() {
        assert_eq!(grammar_for("PROPERTY"), Some(Grammar::Property));
        assert_eq!(grammar_for("-Webkit-Keyframes"), Some(Grammar::Keyframes));
        assert_eq!(grammar_for("media"), None);
        assert_eq!(grammar_for("-ms-keyframes"), None);
        assert_eq!(grammar_for(""), None);
    }

    #[test]
    fn commas_inside_strings_do_not_split_a_font_family() {
        assert!(is_valid_font_feature_values_prelude("\"Font, One\""));
        assert!(is_valid_font_feature_values_prelude("\"A, B\", C D"));
        assert!(!is_valid_font_feature_values_prelude("A,"));
        assert!(!is_valid_font_feature_values_prelude(",A"));
        assert_eq!(comma_separated("a,\"b,c\",d").count(), 3);
        assert_eq!(comma_separated("").count(), 1);
    }

    #[test]
    fn a_multibyte_scope_prelude_does_not_panic() {
        // `aé` is three bytes and byte 2 is inside the `é`.
        assert!(!is_valid_scope_prelude("aé"));
        assert!(!is_valid_scope_prelude("é"));
        assert!(is_valid_scope_prelude("TO (.a)"));
    }

    #[test]
    fn identifiers_may_contain_escapes_but_not_start_with_a_digit() {
        for ident in ["foo", "-foo", "--foo", "_a", "é", "a\\ b", "\\31 23", "a1"] {
            assert!(is_css_ident(ident), "{ident:?} is an identifier");
        }
        for ident in ["", "-", "1a", "-1a", "a b", "a\\", "a.b", "#a"] {
            assert!(!is_css_ident(ident), "{ident:?} is not an identifier");
        }
        assert!(is_dashed_ident("--a"));
        assert!(!is_dashed_ident("--"));
        assert!(!is_dashed_ident("-a"));
    }
}
