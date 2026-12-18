//! Disallows unknown values for descriptors within at-rules
//! (`at-rule-descriptor-value-no-unknown`).
//!
//! # Checked Constructs
//!
//! 1. Standard-syntax declarations inside any enclosing at-rule that does not support
//!    general selector nesting (`NESTING_SUPPORTED_AT_KEYWORDS`), provided the declaration's
//!    property is a known descriptor for that at-rule. Unknown descriptor names are ignored
//!    here (they are reported by `at-rule-descriptor-no-unknown`).
//! 2. Like Stylelint, the descriptor is looked up by the name of the enclosing at-rule even
//!    when the declaration sits in a nested at-rule such as a `@page` margin at-rule.
//! 3. `var()` / `env()` substitutions are rejected inside descriptor values unless the
//!    enclosing at-rule is in `VAR_FUNCTION_ACCEPTING_AT_KEYWORDS` (`@function`,
//!    `@position-try`) or the declaration is a page-context property inside `@page`.
//! 4. Descriptor values in `@property`, `@counter-style`, `@view-transition`, `@font-face`,
//!    `@font-feature-values`, and `@page` are validated against hand-written approximations
//!    of their W3C grammars; descriptors without an approximation accept any value.
//!
//! The rule works on the raw source and never looks at the AST, so it runs once per
//! file and only when the source contains an `@` at all.
use serde_json::Value;

use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{
        LENGTH_UNITS, PAGE_CONTEXT_PROPERTIES, for_each_at_rule_descriptor_declaration,
        in_set_ignore_case,
        text::{skip_comment, skip_quoted},
    },
};

/// At-rules whose declarations accept `var()` / `env()` substitutions even though
/// their properties are modeled as descriptors.
const VAR_FUNCTION_ACCEPTING_AT_KEYWORDS: &[&str] = &["function", "position-try"];

/// Page size keywords valid for the `size` descriptor inside `@page`.
const PAGE_SIZE_KEYWORDS: &[&str] = &[
    "a3", "a4", "a5", "b4", "b5", "jis-b4", "jis-b5", "ledger", "legal", "letter",
];

/// Keywords valid for the `orientation` / `page-orientation` descriptors inside `@page`.
const PAGE_ORIENTATION_KEYWORDS: &[&str] = &[
    "upright",
    "rotate-left",
    "rotate-right",
    "portrait",
    "landscape",
];

/// Keywords valid for the `font-display` descriptor inside `@font-face` and
/// `@font-feature-values`.
const FONT_DISPLAY_KEYWORDS: &[&str] = &["auto", "block", "fallback", "optional", "swap"];

/// Keywords valid for the `font-stretch` / `font-width` descriptors inside
/// `@font-face`.
const FONT_STRETCH_DESCRIPTOR_KEYWORDS: &[&str] = &[
    "auto",
    "condensed",
    "expanded",
    "extra-condensed",
    "extra-expanded",
    "normal",
    "semi-condensed",
    "semi-expanded",
    "ultra-condensed",
    "ultra-expanded",
];

/// Keywords valid for the `system` descriptor inside `@counter-style`.
const COUNTER_STYLE_SYSTEM_KEYWORDS: &[&str] = &[
    "additive",
    "alphabetic",
    "cyclic",
    "fixed",
    "numeric",
    "symbolic",
];

/// Keywords valid for the `speak-as` descriptor inside `@counter-style`.
const COUNTER_STYLE_SPEAK_AS_KEYWORDS: &[&str] =
    &["auto", "bullets", "numbers", "spell-out", "words"];

/// Formats the diagnostic message when `value` is invalid for `descriptor`.
#[inline]
#[must_use]
fn rejected_message(descriptor: &str, value: &str) -> String {
    format!("Unknown value \"{value}\" for descriptor \"{descriptor}\"")
}

crate::define_oxstyle_rule! {
    /// Disallows unknown values for descriptors within at-rules.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/at-rule-descriptor-value-no-unknown>
    ///
    /// ### What it does
    ///
    /// Validates descriptor values inside `@property`, `@counter-style`, `@view-transition`,
    /// `@font-face`, `@font-feature-values`, and `@page` against their W3C grammars, and
    /// rejects `var()` / `env()` substitutions in descriptors outside `@function` and
    /// `@position-try`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid values unknown to their descriptor. Browsers
    /// [ignore them](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Syntax/Error_handling#grammar_check),
    /// so the at-rule behaves as if the descriptor were missing.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @counter-style foo {
    ///   system: unknown;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @counter-style foo {
    ///   system: numeric;
    /// }
    /// ```
    "at-rule-descriptor-value-no-unknown", correctness, recommended = true,
    short_description = "Disallow unknown values for descriptors within at-rules.";
    #[derive(Debug, Default, Clone, Copy)]
    pub struct AtRuleDescriptorValueNoUnknown;
}

impl CssRule for AtRuleDescriptorValueNoUnknown {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        matches!(primary, Some(Value::Bool(true))).then_some(Self)
    }

    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        memchr::memchr(b'@', ctx.source.as_bytes()).is_some()
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        for_each_at_rule_descriptor_declaration(source, |decl| {
            // Only validate descriptors that are actually known for this at-rule.
            if !in_set_ignore_case(decl.descriptors, decl.prop) {
                return;
            }
            let valid = if contains_var_or_env_function(decl.value) {
                accepts_var_function(decl.at_rule_name, decl.prop)
            } else {
                is_valid_descriptor_value(decl.at_rule_name, decl.prop, decl.value)
            };
            if !valid {
                ctx.report(
                    Self::NAME,
                    decl.val_span,
                    rejected_message(decl.prop, decl.value),
                );
            }
        });
    }
}

crate::impl_rule_runner!(AtRuleDescriptorValueNoUnknown, run_once);

/// Checks whether a `var()` / `env()` substitution is acceptable in `prop` of `at_rule_name`.
#[inline]
#[must_use]
fn accepts_var_function(at_rule_name: &str, prop: &str) -> bool {
    in_set_ignore_case(VAR_FUNCTION_ACCEPTING_AT_KEYWORDS, at_rule_name)
        || (at_rule_name.eq_ignore_ascii_case("page")
            && in_set_ignore_case(PAGE_CONTEXT_PROPERTIES, prop))
}

/// Checks whether `value` contains 1 or 2 whitespace-separated tokens that all
/// satisfy `pred`, without allocating a `Vec`.
#[inline]
#[must_use]
fn check_one_or_two_tokens(value: &str, mut pred: impl FnMut(&str) -> bool) -> bool {
    let mut iter = value.split_ascii_whitespace();
    let Some(first) = iter.next() else {
        return false;
    };
    if !pred(first) {
        return false;
    }
    match (iter.next(), iter.next()) {
        (None, _) => true,
        (Some(second), None) => pred(second),
        (Some(_), Some(_)) => false,
    }
}

/// Checks whether `value` matches the W3C specification grammar for `descriptor`
/// inside `at_rule_name`.
#[must_use]
fn is_valid_descriptor_value(at_rule_name: &str, descriptor: &str, value: &str) -> bool {
    if at_rule_name.eq_ignore_ascii_case("property") {
        if descriptor.eq_ignore_ascii_case("syntax") {
            return is_single_quoted_string(value);
        }
        if descriptor.eq_ignore_ascii_case("inherits") {
            return value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false");
        }
        if descriptor.eq_ignore_ascii_case("initial-value") {
            return !value.is_empty();
        }
    } else if at_rule_name.eq_ignore_ascii_case("counter-style") {
        if descriptor.eq_ignore_ascii_case("system") {
            return is_valid_counter_style_system(value);
        }
        if descriptor.eq_ignore_ascii_case("symbols") {
            return value
                .split_ascii_whitespace()
                .all(is_valid_counter_style_symbol);
        }
        if descriptor.eq_ignore_ascii_case("prefix") || descriptor.eq_ignore_ascii_case("suffix") {
            return is_valid_counter_style_symbol(value);
        }
        if descriptor.eq_ignore_ascii_case("negative") {
            return check_one_or_two_tokens(value, is_valid_counter_style_symbol);
        }
        if descriptor.eq_ignore_ascii_case("fallback") {
            return !value.eq_ignore_ascii_case("none") && is_custom_ident(value);
        }
        if descriptor.eq_ignore_ascii_case("speak-as") {
            return in_set_ignore_case(COUNTER_STYLE_SPEAK_AS_KEYWORDS, value)
                || is_custom_ident(value);
        }
    } else if at_rule_name.eq_ignore_ascii_case("view-transition") {
        if descriptor.eq_ignore_ascii_case("navigation") {
            return value.eq_ignore_ascii_case("auto") || value.eq_ignore_ascii_case("none");
        }
        if descriptor.eq_ignore_ascii_case("types") {
            return value.eq_ignore_ascii_case("none")
                || value.split_ascii_whitespace().all(is_custom_ident);
        }
    } else if at_rule_name.eq_ignore_ascii_case("font-face") {
        if descriptor.eq_ignore_ascii_case("font-display") {
            return in_set_ignore_case(FONT_DISPLAY_KEYWORDS, value);
        }
        if descriptor.eq_ignore_ascii_case("ascent-override")
            || descriptor.eq_ignore_ascii_case("descent-override")
            || descriptor.eq_ignore_ascii_case("line-gap-override")
        {
            return check_one_or_two_tokens(value, |p| {
                p.eq_ignore_ascii_case("normal") || is_non_negative_percentage(p)
            });
        }
        if descriptor.eq_ignore_ascii_case("size-adjust") {
            return is_non_negative_percentage(value);
        }
        if descriptor.eq_ignore_ascii_case("font-weight") {
            return is_valid_font_weight_descriptor(value);
        }
        if descriptor.eq_ignore_ascii_case("font-stretch")
            || descriptor.eq_ignore_ascii_case("font-width")
        {
            return check_one_or_two_tokens(value, |p| {
                in_set_ignore_case(FONT_STRETCH_DESCRIPTOR_KEYWORDS, p)
                    || is_non_negative_percentage(p)
            });
        }
        if descriptor.eq_ignore_ascii_case("font-style") {
            return value.eq_ignore_ascii_case("auto")
                || value.eq_ignore_ascii_case("normal")
                || value.eq_ignore_ascii_case("italic")
                || value
                    .get(..7)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("oblique"));
        }
        if descriptor.eq_ignore_ascii_case("font-named-instance") {
            return value.eq_ignore_ascii_case("auto") || is_single_quoted_string(value);
        }
        if descriptor.eq_ignore_ascii_case("font-language-override") {
            return value.eq_ignore_ascii_case("normal") || is_single_quoted_string(value);
        }
        if descriptor.eq_ignore_ascii_case("font-family") {
            return is_single_quoted_string(value)
                || value.split_ascii_whitespace().all(is_custom_ident);
        }
    } else if at_rule_name.eq_ignore_ascii_case("font-feature-values") {
        if descriptor.eq_ignore_ascii_case("font-display") {
            return in_set_ignore_case(FONT_DISPLAY_KEYWORDS, value);
        }
    } else if at_rule_name.eq_ignore_ascii_case("page") {
        if descriptor.eq_ignore_ascii_case("size") {
            return is_valid_page_size(value);
        }
        if descriptor.eq_ignore_ascii_case("orientation")
            || descriptor.eq_ignore_ascii_case("page-orientation")
        {
            return in_set_ignore_case(PAGE_ORIENTATION_KEYWORDS, value);
        }
        if descriptor.eq_ignore_ascii_case("marks") {
            return value.eq_ignore_ascii_case("none")
                || value
                    .split_ascii_whitespace()
                    .all(|p| p.eq_ignore_ascii_case("crop") || p.eq_ignore_ascii_case("cross"));
        }
        if descriptor.eq_ignore_ascii_case("bleed") {
            return value.eq_ignore_ascii_case("auto") || is_length(value);
        }
    }
    true
}

/// Validates the `system` descriptor value in `@counter-style`.
#[must_use]
fn is_valid_counter_style_system(value: &str) -> bool {
    let mut iter = value.split_ascii_whitespace();
    match (iter.next(), iter.next(), iter.next()) {
        (Some(single), None, _) => in_set_ignore_case(COUNTER_STYLE_SYSTEM_KEYWORDS, single),
        (Some(first), Some(second), None) if first.eq_ignore_ascii_case("fixed") => {
            second.parse::<i64>().is_ok()
        }
        (Some(first), Some(second), None) if first.eq_ignore_ascii_case("extends") => {
            is_custom_ident(second)
        }
        _ => false,
    }
}

/// Validates a `<symbol>` token (`<string> | <image> | <custom-ident>`) in
/// `@counter-style`.
#[must_use]
fn is_valid_counter_style_symbol(token: &str) -> bool {
    if is_single_quoted_string(token) {
        return true;
    }
    if token
        .get(..4)
        .is_some_and(|p| p.eq_ignore_ascii_case("url("))
        && token.ends_with(')')
    {
        return true;
    }
    is_custom_ident(token)
}

/// Validates the `font-weight` descriptor in `@font-face`.
#[must_use]
fn is_valid_font_weight_descriptor(value: &str) -> bool {
    if value.eq_ignore_ascii_case("auto") {
        return true;
    }
    check_one_or_two_tokens(value, |p| {
        p.eq_ignore_ascii_case("normal")
            || p.eq_ignore_ascii_case("bold")
            || p.parse::<f64>().is_ok_and(|n| (1.0..=1000.0).contains(&n))
    })
}

/// Validates the `size` descriptor in `@page`.
#[must_use]
fn is_valid_page_size(value: &str) -> bool {
    if value.eq_ignore_ascii_case("auto") {
        return true;
    }
    check_one_or_two_tokens(value, is_length)
        || check_one_or_two_tokens(value, |p| {
            p.eq_ignore_ascii_case("portrait")
                || p.eq_ignore_ascii_case("landscape")
                || in_set_ignore_case(PAGE_SIZE_KEYWORDS, p)
        })
}

/// Checks whether `s` is a single quoted CSS string literal (`"..."` or `'...'`).
#[must_use]
fn is_single_quoted_string(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() < 2 {
        return false;
    }
    let first = bytes[0];
    if (first != b'"' && first != b'\'') || bytes[bytes.len() - 1] != first {
        return false;
    }
    let mut i = 1;
    while i + 1 < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
        } else if bytes[i] == first {
            return false;
        } else {
            i += 1;
        }
    }
    true
}

/// Checks whether `s` is a non-negative `<percentage>` token (e.g. `0%`, `100%`).
#[inline]
#[must_use]
fn is_non_negative_percentage(s: &str) -> bool {
    let Some(num_part) = s.strip_suffix('%') else {
        return false;
    };
    num_part.parse::<f64>().is_ok_and(|n| n >= 0.0)
}

/// Checks whether `s` is a `<length>` token or `0`.
#[must_use]
fn is_length(s: &str) -> bool {
    if s == "0" {
        return true;
    }
    let unit_start = s
        .bytes()
        .position(|b| b.is_ascii_alphabetic())
        .unwrap_or(s.len());
    if unit_start == 0 || unit_start == s.len() {
        return false;
    }
    let (num_part, unit_part) = s.split_at(unit_start);
    num_part.parse::<f64>().is_ok() && in_set_ignore_case(LENGTH_UNITS, unit_part)
}

/// Checks whether `s` is a valid CSS `<custom-ident>`.
#[inline]
#[must_use]
fn is_custom_ident(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Scans `value` and returns `true` if a `var(` or `env(` function call occurs
/// outside of string literals and comments.
#[must_use]
fn contains_var_or_env_function(value: &str) -> bool {
    let bytes = value.as_bytes();
    let end = bytes.len();
    let mut pos = 0;
    while pos < end {
        let b = bytes[pos];
        if b == b'/' && pos + 1 < end && bytes[pos + 1] == b'*' {
            pos = skip_comment(bytes, pos);
            continue;
        }
        if b == b'"' || b == b'\'' {
            pos = skip_quoted(bytes, pos);
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'-' || b == b'_' {
            let ident_start = pos;
            pos += 1;
            while pos < end
                && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'-' || bytes[pos] == b'_')
            {
                pos += 1;
            }
            if pos < end && bytes[pos] == b'(' {
                let ident = &value[ident_start..pos];
                if ident.eq_ignore_ascii_case("var") || ident.eq_ignore_ascii_case("env") {
                    return true;
                }
            }
            continue;
        }
        pos += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        AtRuleDescriptorValueNoUnknown, accepts_var_function, contains_var_or_env_function,
        rejected_message,
    };
    use crate::rules::CssRule;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = AtRuleDescriptorValueNoUnknown::NAME;

    #[test]
    fn stylelint_default_config() {
        let pass = &[
            "a { color: 0; }",
            "@counter-style foo { system: cyclic; symbols: url(bar.svg); suffix: \" \"; }",
            "@property --foo { syntax: \"<integer>\"; inherits: false; initial-value: 0; }",
            "@view-transition { navigation: auto; }",
            "@foo { bar: 0 }",
            "@media (width > 400px) { a { color: red; } }",
            "a { @media (width > 400px) { color: red; } }",
            "@property --foo { system: bar; }",
            "@page { margin: var(--foo); }",
            "@function --foo() { result: var(--bar); }",
            "@font-face { font-family: \"var(--foo)\"; }",
        ];
        let fail = &[
            reject(
                "@counter-style foo { system: bar; }",
                None,
                rejected_message("system", "bar"),
                (1, 30, 1, 33),
            ),
            reject(
                "@property --foo { syntax: bar; }",
                None,
                rejected_message("syntax", "bar"),
                (1, 27, 1, 30),
            ),
            reject_warnings(
                "@property --foo { syntax: bar; inherits: baz; }",
                None,
                vec![
                    (rejected_message("syntax", "bar"), (1, 27, 1, 30)),
                    (rejected_message("inherits", "baz"), (1, 42, 1, 45)),
                ],
            ),
            reject(
                "@property --foo { syntax: cyclic; }",
                None,
                rejected_message("syntax", "cyclic"),
                (1, 27, 1, 33),
            ),
            reject(
                "@font-face { font-weight: var(--foo); }",
                None,
                rejected_message("font-weight", "var(--foo)"),
                (1, 27, 1, 37),
            ),
            reject(
                "@page { size: var(--foo); }",
                None,
                rejected_message("size", "var(--foo)"),
                (1, 15, 1, 25),
            ),
            reject(
                "@font-face { @supports (foo: 0) { ascent-override: baz } }",
                None,
                rejected_message("ascent-override", "baz"),
                (1, 52, 1, 55),
            ),
            reject(
                "@mixin --qux-baz(@contents) {\n\t@supports (overflow-anchor: auto) {\n\t\t@contents;\n\t}\n}\n\nbody {\n\t@apply --qux-baz {\n\t\t@font-face {\n\t\t  ascent-override: foo;\n\t\t}\n\t}\n}",
                None,
                rejected_message("ascent-override", "foo"),
                (10, 22, 10, 25),
            ),
        ];
        Tester::new(NAME, json!(true), pass, fail).test();
    }

    /// Stylelint skips this case (`TODO: unskip once we support @mixin indirection`):
    /// a descriptor reached only through `@apply` is not attributed to `@font-face`.
    #[test]
    fn stylelint_mixin_indirection_is_not_resolved() {
        let pass = &[
            "@mixin --qux-baz(@contents) {\n\t@supports (overflow-anchor: auto) {\n\t\t@font-face {\n\t\t\t@contents;\n\t\t}\n\t}\n}\n\nbody {\n\t@apply --qux-baz {\n\t\tascent-override: foo;\n\t}\n}",
        ];
        Tester::new(NAME, json!(true), pass, &[]).test();
    }

    #[test]
    fn valid_counter_style_values_are_accepted() {
        let pass = &[
            "@counter-style foo { system: fixed 1; negative: \"(\" \")\"; fallback: decimal; speak-as: numbers; }",
            "@counter-style foo { system: extends decimal; }",
        ];
        Tester::new(NAME, json!(true), pass, &[]).test();
    }

    #[test]
    fn valid_font_face_values_are_accepted() {
        let pass = &[
            "@font-face { font-display: swap; font-weight: 100 900; font-stretch: 50% 200%; font-style: oblique 10deg; size-adjust: 100%; }",
            "@FONT-FACE { FONT-DISPLAY: SWAP; }",
        ];
        Tester::new(NAME, json!(true), pass, &[]).test();
    }

    #[test]
    fn valid_page_and_view_transition_values_are_accepted() {
        let pass = &[
            "@page { size: a4 landscape; marks: crop cross; bleed: 6pt; page-orientation: rotate-left; }",
            "@view-transition { navigation: none; types: slide fade; }",
        ];
        Tester::new(NAME, json!(true), pass, &[]).test();
    }

    #[test]
    fn at_rules_that_accept_var_are_not_checked_for_substitutions() {
        let pass = &["@position-try --foo { top: var(--offset); }"];
        Tester::new(NAME, json!(true), pass, &[]).test();
    }

    #[test]
    fn descriptors_unknown_to_the_at_rule_are_left_to_the_other_rule() {
        let pass = &["@font-face { bar: baz; }"];
        Tester::new(NAME, json!(true), pass, &[]).test();
    }

    #[test]
    fn invalid_values_are_reported_over_the_value_range() {
        let fail = &[
            reject(
                "@font-face { font-display: fast; }",
                None,
                rejected_message("font-display", "fast"),
                (1, 28, 1, 32),
            ),
            reject(
                "@font-face { font-weight: 0; }",
                None,
                rejected_message("font-weight", "0"),
                (1, 27, 1, 28),
            ),
            reject(
                "@font-face { size-adjust: -10%; }",
                None,
                rejected_message("size-adjust", "-10%"),
                (1, 27, 1, 31),
            ),
            reject(
                "@counter-style foo { fallback: none; }",
                None,
                rejected_message("fallback", "none"),
                (1, 32, 1, 36),
            ),
            reject(
                "@view-transition { navigation: invalid; }",
                None,
                rejected_message("navigation", "invalid"),
                (1, 32, 1, 39),
            ),
            reject(
                "@page { marks: invalid; }",
                None,
                rejected_message("marks", "invalid"),
                (1, 16, 1, 23),
            ),
            reject(
                "@page { bleed: 10%; }",
                None,
                rejected_message("bleed", "10%"),
                (1, 16, 1, 19),
            ),
        ];
        Tester::new(NAME, json!(true), [], fail).test();
    }

    #[test]
    fn a_multibyte_string_before_the_value_does_not_shift_the_range() {
        let fail = &[reject(
            "@counter-style foo { symbols: \"★\" \"☆\"; system: bar; }",
            None,
            rejected_message("system", "bar"),
            (1, 48, 1, 51),
        )];
        Tester::new(NAME, json!(true), [], fail).test();
    }

    #[test]
    fn the_at_rule_name_is_matched_ignoring_case() {
        let fail = &[reject(
            "@FONT-FACE { font-display: fast; }",
            None,
            rejected_message("font-display", "fast"),
            (1, 28, 1, 32),
        )];
        Tester::new(NAME, json!(true), [], fail).test();
    }

    /// Stylelint has no parent check in this rule: the descriptor is looked up by the
    /// enclosing at-rule's name, so a known descriptor in a margin at-rule is validated.
    #[test]
    fn a_known_descriptor_in_a_page_margin_at_rule_is_validated() {
        let fail = &[reject(
            "@page { @top-center { size: bad; } }",
            None,
            rejected_message("size", "bad"),
            (1, 29, 1, 32),
        )];
        Tester::new(NAME, json!(true), [], fail).test();
    }

    #[test]
    fn a_known_descriptor_in_a_font_feature_type_block_is_validated() {
        let fail = &[reject(
            "@font-feature-values foo { @styleset { font-display: fast; } }",
            None,
            rejected_message("font-display", "fast"),
            (1, 54, 1, 58),
        )];
        Tester::new(NAME, json!(true), [], fail).test();
    }

    #[test]
    fn scss_interpolated_values_are_validated_as_written() {
        let pass = &["@font-face { font-display: swap; }"];
        Tester::new(NAME, json!(true), pass, &[])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn page_context_properties_accept_var_only_inside_page() {
        assert!(accepts_var_function("page", "color"));
        assert!(accepts_var_function("PAGE", "COLOR"));
        assert!(!accepts_var_function("page", "size"));
        assert!(!accepts_var_function("font-face", "color"));
        assert!(accepts_var_function("function", "result"));
        assert!(accepts_var_function("Position-Try", "top"));
    }

    #[test]
    fn substitutions_are_found_outside_strings_and_comments_only() {
        assert!(contains_var_or_env_function("var(--a)"));
        assert!(contains_var_or_env_function("1px ENV(safe-area-inset-top)"));
        assert!(!contains_var_or_env_function("\"var(--a)\""));
        assert!(!contains_var_or_env_function("/* var(--a) */ bold"));
        assert!(!contains_var_or_env_function("variable(1) --var(2)"));
    }

    #[test]
    fn only_true_enables_the_rule() {
        for primary in [
            json!(false),
            json!(null),
            json!("true"),
            json!(1),
            json!([true]),
            json!({}),
        ] {
            assert!(
                AtRuleDescriptorValueNoUnknown::from_configuration(Some(&primary), None).is_none(),
                "{primary} must not enable the rule"
            );
        }
        assert!(AtRuleDescriptorValueNoUnknown::from_configuration(None, None).is_none());
        assert!(
            AtRuleDescriptorValueNoUnknown::from_configuration(Some(&json!(true)), None).is_some()
        );
    }
}
