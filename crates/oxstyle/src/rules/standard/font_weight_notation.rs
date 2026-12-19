//! Enforces numeric or named weight notation in `font-weight` and `font` declarations
//! (`font-weight-notation`).
//!

//! # Checked Constructs
//!
//! 1. **`font-weight` and `font` shorthand declarations**: Inspects top-level word/number tokens in
//!    `font-weight` (including `@font-face` range descriptors like `font-weight: 400 700`) and
//!    `font` shorthand declarations.
//! 2. **`<font-size>/<line-height>` exclusion**: Ignores tokens adjacent to `/` dividers (such as
//!    `16px/400` or `16px / 700`) so numeric `line-height` values are never mistaken for
//!    `font-weight`.
//! 3. **`normal` disambiguation in `font` shorthands**: When a `font` shorthand contains another
//!    explicit weight token (such as `400`, `bold`, or `lighter`), any `normal` tokens in that
//!    shorthand represent `font-style`, `font-variant`, or `font-stretch` and are skipped. When all
//!    candidate tokens are `normal`, only the first `normal` is checked/fixed.
//! 4. **Variables and functions**: Ignores preprocessor variables (`$sass`, `@less`), custom
//!    properties, and tokens inside function calls (such as `var(--w, normal)`).

use oxc_css_parser::ast::Declaration;

use crate::{
    context::LintContext,
    diagnostic::Fix,
    utils::{
        FONT_WEIGHT_NON_NUMERIC_KEYWORDS, FONT_WEIGHT_RELATIVE_KEYWORDS, ValueToken,
        ValueTokenKind, decl_value_span, ident_name, is_standard_syntax_value, secondary_has_flag,
        tokenize_value,
    },
};

/// Primary mode for `font-weight-notation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontWeightMode {
    /// Require numeric `font-weight` values (e.g. `400`, `700`).
    Numeric,
    /// Require keyword `font-weight` values where an exact keyword equivalent exists (`normal` for
    /// `400`, `bold` for `700`).
    NamedWherePossible,
}

crate::define_oxstyle_rule! {
    /// Enforces numeric or named weight notation in `font-weight` and `font` declarations.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/font-weight-notation>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `"numeric"` to require numbers or
    /// `"named-where-possible"` to require `normal` and `bold` in place of `400`
    /// and `700`. Other numeric weights are allowed in the latter mode.
    ///
    /// Auto-fix converts `normal` and `bold` to and from their numeric
    /// equivalents. With `"numeric"`, `bolder` and `lighter` are reported without
    /// a fix unless `ignore` is `"relative"` or an array containing it.
    ///
    /// ```css
    /// a { font-weight: normal; } /* fixes to 400 with "numeric" */
    /// a { font-weight: 400; } /* fixes to normal with "named-where-possible" */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. `normal` and `bold` are
    /// [names for `400` and `700`](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Properties/font-weight#common_weight_name_mapping).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { font-weight: bold; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { font-weight: 700; }
    /// ```
    "font-weight-notation", style,
    fix = conditional,
    short_description = "Specify numeric or named notation for font-weight";
        #[derive(Debug, Clone)]
    pub struct FontWeightNotation {
        mode: FontWeightMode,
        ignore_relative: bool,
    }
}

impl FontWeightNotation {
    /// Constructs the rule from primary and optional secondary configuration values.
    #[must_use]
    pub fn from_config(
        primary: &serde_json::Value,
        secondary: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Option<Self> {
        let mode = match primary.as_str()? {
            "numeric" => FontWeightMode::Numeric,
            "named-where-possible" => FontWeightMode::NamedWherePossible,
            _ => return None,
        };
        Some(Self {
            mode,
            ignore_relative: secondary_has_flag(secondary, "ignore", "relative"),
        })
    }
}

/// Formats the diagnostic message when an unfixable relative keyword is used with `"numeric"`.
#[must_use]
pub fn expected_message(kind: &str) -> String {
    format!("Expected {kind} font-weight notation")
}

/// Formats the diagnostic message when a weight token should be replaced with `expected`.
#[must_use]
pub fn expected_with_actual_message(actual: &str, expected: &str) -> String {
    format!("Expected \"{actual}\" to be \"{expected}\"")
}

/// Returns `true` if `value` parses as a finite number (`isNumbery` in Stylelint).
#[inline]
#[must_use]
fn is_numbery(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty() && trimmed.parse::<f64>().is_ok()
}

/// Returns `true` if `lower` is one of `normal`, `bold`, `bolder`, or `lighter`.
#[inline]
#[must_use]
fn is_non_numeric_keyword(lower: &str) -> bool {
    FONT_WEIGHT_NON_NUMERIC_KEYWORDS.contains(&lower)
}

/// Returns `true` if `lower` is `bolder` or `lighter`.
#[inline]
#[must_use]
fn is_relative_keyword(lower: &str) -> bool {
    FONT_WEIGHT_RELATIVE_KEYWORDS.contains(&lower)
}

/// Returns `true` if `token` is a divider (`/`, `,`, `:`) or adjacent slash in `tokenize_value`.
#[inline]
#[must_use]
fn is_div_token(token: &ValueToken<'_>) -> bool {
    matches!(
        token.kind,
        ValueTokenKind::Slash | ValueTokenKind::Comma | ValueTokenKind::Colon
    ) || token.raw == "/"
}

/// Retains only top-level tokens in-place (excluding tokens inside function calls and parentheses),
/// mirroring `postcss-value-parser`'s top-level `parsedValue.nodes`.
fn retain_top_level_tokens(tokens: &mut Vec<ValueToken<'_>>) {
    let mut depth = 0usize;
    tokens.retain(|tok| match tok.kind {
        ValueTokenKind::Function => {
            let is_top = depth == 0;
            depth += 1;
            is_top
        }
        ValueTokenKind::CloseParen => {
            depth = depth.saturating_sub(1);
            false
        }
        _ if tok.raw == "(" => {
            depth += 1;
            false
        }
        _ => depth == 0,
    });
}

/// Returns `true` if `tokens[index]` is a top-level word/number not adjacent to a divider.
#[inline]
#[must_use]
fn is_possible_font_weight_node(tokens: &[ValueToken<'_>], index: usize) -> bool {
    let tok = &tokens[index];
    if !matches!(tok.kind, ValueTokenKind::Ident | ValueTokenKind::Number) {
        return false;
    }
    if tok.raw.contains('/') {
        return false;
    }
    if index > 0 {
        let prev = &tokens[index - 1];
        if is_div_token(prev) || prev.raw.ends_with('/') {
            return false;
        }
    }
    if let Some(next) = tokens.get(index + 1)
        && (is_div_token(next) || next.raw.starts_with('/'))
    {
        return false;
    }
    true
}

impl crate::rules::CssRule for FontWeightNotation {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        FontWeightNotation::from_config(primary, secondary_map)
    }

    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        self.check_declaration(decl, ctx);
    }
}

crate::impl_rule_runner!(FontWeightNotation, run = [Declaration]);

impl FontWeightNotation {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        let is_shorthand = prop.eq_ignore_ascii_case("font");
        if !is_shorthand && !prop.eq_ignore_ascii_case("font-weight") {
            return;
        }

        let Some(value_span) = decl_value_span(ctx.source, decl) else {
            return;
        };

        let mut tokens = tokenize_value(ctx.source, value_span);
        retain_top_level_tokens(&mut tokens);

        let has_other = (0..tokens.len()).any(|index| {
            is_possible_font_weight_node(&tokens, index) && {
                let lower = tokens[index].raw.to_ascii_lowercase();
                lower != "normal" && (is_numbery(&lower) || is_non_numeric_keyword(&lower))
            }
        });

        for index in 0..tokens.len() {
            if !is_possible_font_weight_node(&tokens, index) {
                continue;
            }
            let token = &tokens[index];
            if is_shorthand {
                if has_other && token.raw.eq_ignore_ascii_case("normal") {
                    continue;
                }
                if self.check_weight(token, decl.span, ctx) {
                    break;
                }
            }
            self.check_weight(token, decl.span, ctx);
        }
    }
}

impl FontWeightNotation {
    /// Checks a single candidate weight token and returns `true` if it matched a font-weight rule.
    fn check_weight<'a>(
        &self,
        token: &ValueToken<'a>,
        node_span: oxc_css_parser::Span,
        ctx: &mut LintContext<'a>,
    ) -> bool {
        let weight = token.raw;
        if !is_standard_syntax_value(weight)
            || weight.starts_with('$')
            || weight.starts_with('@')
            || weight.starts_with("--")
            || weight.to_ascii_lowercase().starts_with("var(")
        {
            return false;
        }

        let lower = weight.to_ascii_lowercase();
        if self.ignore_relative && is_relative_keyword(&lower) {
            return false;
        }

        match self.mode {
            FontWeightMode::Numeric => {
                if !is_numbery(&lower) && is_non_numeric_keyword(&lower) {
                    if lower == "normal" || lower == "bold" {
                        let numeric = if lower == "normal" { "400" } else { "700" };
                        ctx.report_with_fix(
                            Self::NAME,
                            token.span,
                            expected_with_actual_message(weight, numeric),
                            Fix::single(token.span, numeric.to_string()).with_node(node_span),
                        );
                    } else {
                        ctx.report(Self::NAME, token.span, expected_message("numeric"));
                    }
                    return true;
                }
            }
            FontWeightMode::NamedWherePossible => {
                if is_numbery(&lower) && (lower == "400" || lower == "700") {
                    let named = if lower == "400" { "normal" } else { "bold" };
                    ctx.report_with_fix(
                        Self::NAME,
                        token.span,
                        expected_with_actual_message(weight, named),
                        Fix::single(token.span, named.to_string()).with_node(node_span),
                    );
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn numeric() {
        let pass = vec![
            "a { font-weight: $sassy-font-weight; }",
            "a { font: italic @less-666 20px; }",
            "a { font-weight: var(--ff1); }",
            "a { font-weight: 100; }",
            "a { fOnT-wEiGhT: 100; }",
            "a { FONT-WEIGHT: 100; }",
            "a { font-weight: 700; }",
            "a { font-weight: 850; }",
            "a { font-weight: 900; }",
            "a { font: italic small-caps 400 16px/3 cursive; }",
            "a { fOnT: italic small-caps 400 16px/3 cursive; }",
            "a { FONT: italic small-caps 400 16px/3 cursive; }",
            "a { font: italic small-caps 400 16px/500 cursive; }",
            "a { font: italic small-caps 400 16px/500 \"bold font name\"; }",
            "a { font: italic small-caps 400 16px/500 boldfontname; }",
            "a { font: normal 400 normal 16px serif; }",
            "a { font: 400 normal 16px serif; }",
            "a { font: 400 16px serif; }",
            "a { font-weight: inherit; }",
            "a { font-weight: initial; }",
            "a { font-weight: iNiTiAl; }",
            "a { font-weight: INITIAL; }",
            "a { font-weight: /* bold */ 400; }",
            "@font-face { font-weight: 400; }",
            "@font-face { font-weight: 400.5; }",
            "@font-face { font-weight: 400 700; }",
            "@font-face { font-weight: 100.5 400; }",
            "@font-face { font-weight: 400.5 700.5; }",
            "@font-face { font-weight: 400.5 /* 700 */ 700.5; }",
            "@font-face { font-weight: 400.5 /* 700 */700.5; }",
            "@font-face { font-weight: 400 /*700*/700; }",
            "@font-face { font-weight: 400.5/*700*/ 700.5; }",
        ];
        let fail = vec![
            reject(
                "a { font-weight: normal; }",
                "a { font-weight: 400; }",
                expected_with_actual_message("normal", "400"),
                (1, 18, 1, 24),
            )
            .with_edit_info(0, (17, 23, "400")),
            reject(
                "a { fOnT-wEiGhT: normal; }",
                "a { fOnT-wEiGhT: 400; }",
                expected_with_actual_message("normal", "400"),
                (1, 18, 1, 24),
            )
            .with_edit_info(0, (17, 23, "400")),
            reject(
                "a { FONT-WEIGHT: normal; }",
                "a { FONT-WEIGHT: 400; }",
                expected_with_actual_message("normal", "400"),
                (1, 18, 1, 24),
            )
            .with_edit_info(0, (17, 23, "400")),
            reject(
                "a { font-weight: nOrMaL; }",
                "a { font-weight: 400; }",
                expected_with_actual_message("nOrMaL", "400"),
                (1, 18, 1, 24),
            )
            .with_edit_info(0, (17, 23, "400")),
            reject(
                "a { font-weight: NORMAL; }",
                "a { font-weight: 400; }",
                expected_with_actual_message("NORMAL", "400"),
                (1, 18, 1, 24),
            )
            .with_edit_info(0, (17, 23, "400")),
            reject(
                "a { font-weight: /* bold */ normal; }",
                "a { font-weight: /* bold */ 400; }",
                expected_with_actual_message("normal", "400"),
                (1, 29, 1, 35),
            )
            .with_edit_info(0, (28, 34, "400")),
            reject(
                "a { font: italic small-caps bolder 16px/3 cursive; }",
                None,
                expected_message("numeric"),
                (1, 29, 1, 35),
            ),
            reject(
                "a { font: normal 16px/3 cursive; }",
                "a { font: 400 16px/3 cursive; }",
                expected_with_actual_message("normal", "400"),
                (1, 11, 1, 17),
            )
            .with_edit_info(0, (10, 16, "400")),
            reject(
                "a { font: normal normal 16px/3 cursive; }",
                "a { font: 400 normal 16px/3 cursive; }",
                expected_with_actual_message("normal", "400"),
                (1, 11, 1, 17),
            )
            .with_edit_info(0, (10, 16, "400")),
            reject(
                "a { font: normal normal normal 16px/3 cursive; }",
                "a { font: 400 normal normal 16px/3 cursive; }",
                expected_with_actual_message("normal", "400"),
                (1, 11, 1, 17),
            )
            .with_edit_info(0, (10, 16, "400")),
            reject(
                "a { font: normal bold 16px/3 cursive; }",
                "a { font: normal 700 16px/3 cursive; }",
                expected_with_actual_message("bold", "700"),
                (1, 18, 1, 22),
            )
            .with_edit_info(0, (17, 21, "700")),
            reject_warnings(
                "@font-face { font-weight: normal bold; }",
                "@font-face { font-weight: 400 700; }",
                vec![
                    (
                        expected_with_actual_message("normal", "400"),
                        (1, 27, 1, 33),
                    ),
                    (expected_with_actual_message("bold", "700"), (1, 34, 1, 38)),
                ],
            )
            .with_edit_info(0, (26, 32, "400")),
            reject(
                "@font-face { font-weight: 400 bold; }",
                "@font-face { font-weight: 400 700; }",
                expected_with_actual_message("bold", "700"),
                (1, 31, 1, 35),
            )
            .with_edit_info(0, (30, 34, "700")),
            reject(
                "@font-face { font-weight: normal 700; }",
                "@font-face { font-weight: 400 700; }",
                expected_with_actual_message("normal", "400"),
                (1, 27, 1, 33),
            )
            .with_edit_info(0, (26, 32, "400")),
            reject(
                "@font-face { font-weight: /* 400 */ normal 700; }",
                "@font-face { font-weight: /* 400 */ 400 700; }",
                expected_with_actual_message("normal", "400"),
                (1, 37, 1, 43),
            )
            .with_edit_info(0, (36, 42, "400")),
            reject(
                "@font-face { font-weight: normal /* 400 */700; }",
                "@font-face { font-weight: 400 /* 400 */700; }",
                expected_with_actual_message("normal", "400"),
                (1, 27, 1, 33),
            )
            .with_edit_info(0, (26, 32, "400")),
            reject(
                "@font-face { font-weight: normal/* 400 */ 700; }",
                "@font-face { font-weight: 400/* 400 */ 700; }",
                expected_with_actual_message("normal", "400"),
                (1, 27, 1, 33),
            )
            .with_edit_info(0, (26, 32, "400")),
        ];
        Tester::new("font-weight-notation", json!(["numeric"]), &pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn numeric_ignore_relative() {
        let pass = vec![
            "a { font-weight: 700; }",
            "a { font-weight: bolder; }",
            "a { font-weight: bOlDeR; }",
            "a { font-weight: BOLDER; }",
            "a { font-weight: lighter; }",
            "a { font: italic small-caps lighter 16px/3 cursive; }",
            "a { font: normal lighter 16px/3 cursive; }",
        ];
        let fail = vec![
            reject(
                "a { font-weight: normal; }",
                "a { font-weight: 400; }",
                expected_with_actual_message("normal", "400"),
                (1, 18, 1, 24),
            )
            .with_edit_info(0, (17, 23, "400")),
        ];
        Tester::new(
            "font-weight-notation",
            json!(["numeric", { "ignore": ["relative"] }]),
            &pass,
            &fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn named_where_possible() {
        let pass = vec![
            "a { font-weight: $sassy-font-weight; }",
            "a { font: italic @less-666 20px; }",
            "a { font-weight: var(--ff1); }",
            "a { font-weight: bold; }",
            "a { font-weight: BoLd; }",
            "a { font-weight: BOLD; }",
            "a { font-weight: bolder; }",
            "a { font-weight: normal; }",
            "a { font-weight: lighter; }",
            "a { font: italic small-caps bold 16px/500 cursive; }",
            "a { font: italic small-caps bold 16px/500 \"cursive 100 font\"; }",
            "a { font: italic small-caps bold 16px/500 100cursivefont; }",
            "a { font: normal 16px/3 cursive; }",
            "a { font: normal normal 16px/3 cursive; }",
            "a { font: normal normal normal 16px/3 cursive; }",
            "a { font-weight: 300; }",
            "a { font: italic small-caps 600 16px/3 cursive; }",
            "a { font-weight: inherit; }",
            "a { font-weight: iNhErIt; }",
            "a { font-weight: INHERIT; }",
        ];
        let fail = vec![
            reject(
                "a { font-weight: 400; }",
                "a { font-weight: normal; }",
                expected_with_actual_message("400", "normal"),
                (1, 18, 1, 21),
            )
            .with_edit_info(0, (17, 20, "normal")),
            reject(
                "a { font: italic small-caps 700 16px/3 cursive; }",
                "a { font: italic small-caps bold 16px/3 cursive; }",
                expected_with_actual_message("700", "bold"),
                (1, 29, 1, 32),
            )
            .with_edit_info(0, (28, 31, "bold")),
            reject(
                "a { font: normal 400 normal 16px serif; }",
                "a { font: normal normal normal 16px serif; }",
                expected_with_actual_message("400", "normal"),
                (1, 18, 1, 21),
            )
            .with_edit_info(0, (17, 20, "normal")),
            reject(
                "a { font: 400 normal 16px serif; }",
                "a { font: normal normal 16px serif; }",
                expected_with_actual_message("400", "normal"),
                (1, 11, 1, 14),
            )
            .with_edit_info(0, (10, 13, "normal")),
            reject(
                "a { font: 400 16px serif; }",
                "a { font: normal 16px serif; }",
                expected_with_actual_message("400", "normal"),
                (1, 11, 1, 14),
            )
            .with_edit_info(0, (10, 13, "normal")),
        ];
        Tester::new(
            "font-weight-notation",
            json!(["named-where-possible"]),
            &pass,
            &fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_syntax() {
        let pass = vec![
            "@mixin font-face($weight) { a { font-weight: #{$weight}; } }",
            "a { font-weight: $foo }",
            "a { font-weight: map-deep-get($theme, typography, weight, semibold); }",
            "a { font-weight: /*comment*/ map-deep-get($theme, typography, weight, semibold); }",
        ];
        Tester::new("font-weight-notation", json!(["numeric"]), &pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn extra_functions_slash_spacing_and_edge_cases() {
        let numeric_pass = vec![
            "a { font-weight: var(--w, normal); }",
            "a { font-weight: var(--w, bold); }",
            "a { font: italic small-caps 400 16px/ 700 cursive; }",
            "a { font: italic small-caps 400 16px /700 cursive; }",
            "a { font: italic small-caps 400 16px / 700 cursive; }",
        ];
        let numeric_fail = vec![
            reject(
                "a { font-weight: lighter; }",
                None,
                expected_message("numeric"),
                (1, 18, 1, 25),
            ),
            reject(
                "a { font-weight: bold !important; }",
                "a { font-weight: 700 !important; }",
                expected_with_actual_message("bold", "700"),
                (1, 18, 1, 22),
            ),
        ];
        Tester::new(
            "font-weight-notation",
            json!(["numeric"]),
            &numeric_pass,
            &numeric_fail,
        )
        .with_fix(true)
        .test();

        let named_pass = vec![
            "a { font-weight: var(--w, 400); }",
            "a { font-weight: var(--w, 700); }",
            "a { font: italic small-caps bold 16px/400 cursive; }",
            "a { font: italic small-caps bold 16px / 400 cursive; }",
            "a { font: italic small-caps bold 16px/ 700 cursive; }",
        ];
        let named_fail = vec![reject_warnings(
            "@font-face { font-weight: 400 700; }",
            "@font-face { font-weight: normal bold; }",
            vec![
                (
                    expected_with_actual_message("400", "normal"),
                    (1, 27, 1, 30),
                ),
                (expected_with_actual_message("700", "bold"), (1, 31, 1, 34)),
            ],
        )];
        Tester::new(
            "font-weight-notation",
            json!(["named-where-possible"]),
            &named_pass,
            &named_fail,
        )
        .with_fix(true)
        .test();

        Tester::new(
            "font-weight-notation",
            json!(["numeric"]),
            ["a { font-weight: map-deep-get($theme, typography, weight, bold); }"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
