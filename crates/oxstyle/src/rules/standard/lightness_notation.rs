//! Specifies percentage or number notation for lightness (`lightness-notation`).
//!

//!
//! # Checked Constructs
//! 1. **Lightness color functions**: Inspects the lightness channel of `lab()`,
//!    `lch()`, `oklab()`, and `oklch()` function calls in declaration values
//!    (`lightnessColorFunctions`).
//! 2. **Relative color syntax**: Supports `from <color>` relative colors (e.g.,
//!    `lch(from red 52.9 c h)` and `lch(from lch(52.9 0 0) l c h)`), inspecting
//!    both the outer lightness argument and any nested color functions.
//! 3. **Channel scaling**:
//!    - In `lab()` and `lch()` (`lightnessZeroToHundredColorFunctions`), `1`
//!      corresponds to `1%` (`[0, 100]` scale).
//!    - In `oklab()` and `oklch()` (`lightnessZeroToOneColorFunctions`), `1`
//!      corresponds to `100%` (`[0, 1]` scale).
//! 4. **Ignored constructs**: Non-numeric lightness expressions (such as
//!    `var(--lightness)`, `calc(...)`, or channel keywords `l`), other color
//!    functions (`hsl()`, `rgb()`, etc.), and SCSS module-namespaced calls.

use crate::{
    context::LintContext,
    diagnostic::Fix,
    utils::{
        ValueToken, ValueTokenKind, declaration_value_span, format_clean_float, ident_span,
        tokenize_value,
    },
};
use oxc_css_parser::{Span, ast::Declaration};

/// Primary configuration mode for `lightness-notation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LightnessMode {
    /// Require percentage notation (`%`) for lightness values.
    #[default]
    Percentage,
    /// Require unitless number notation for lightness values.
    Number,
}

crate::define_oxstyle_rule! {
    /// Require percentage or number notation for literal lightness channels.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/lightness-notation>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `"percentage"` or `"number"`. There are no
    /// rule-specific secondary options. This checks `lab()`, `lch()`, `oklab()`,
    /// and `oklch()`, including relative colors, but leaves expressions alone.
    /// A number of `1` means `1%` in Lab/LCH and `100%` in OKLab/OKLCH.
    ///
    /// With `"percentage"`, `a { color: oklch(0.5 0.1 30); }` is fixed to
    /// `a { color: oklch(50% 0.1 30); }`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. Lightness can be a number or a percentage. In
    /// `oklch()` and `oklab()` the
    /// [number runs from `0` to `1`](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Values/color_value/oklch#values),
    /// while in `lch()` and `lab()` it runs from `0` to `100`.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: oklch(0.85 0.17 88) }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: oklch(85% 0.17 88) }
    /// ```
    "lightness-notation", style, fix = fix, short_description = "Specify percentage or number notation for lightness";
    #[derive(Default, Debug, Clone)]
    pub struct LightnessNotation {
        /// Configured notation mode (`"percentage"` or `"number"`).
        pub mode: LightnessMode,
    }
}

/// Formats the diagnostic message when a lightness channel does not match the configured notation.
#[inline]
#[must_use]
fn expected_message(unfixed: &str, fixed: &str) -> String {
    format!("Expected \"{unfixed}\" to be \"{fixed}\"")
}

/// Returns the token index immediately after the function call starting at `open`.
#[must_use]
fn after_function(tokens: &[ValueToken<'_>], open: usize) -> usize {
    let mut depth = 1usize;
    let mut i = open + 1;
    while i < tokens.len() {
        if tokens[i].kind == ValueTokenKind::Function
            || (tokens[i].kind == ValueTokenKind::Other && tokens[i].raw == "(")
        {
            depth += 1;
        } else if tokens[i].kind == ValueTokenKind::CloseParen {
            depth -= 1;
            if depth == 0 {
                return i + 1;
            }
        }
        i += 1;
    }
    tokens.len()
}

/// Fast ASCII case-insensitive check for `lab(`, `lch(`, `oklab(`, or `oklch(`.
#[inline]
#[must_use]
fn may_include_lightness_function(s: &str) -> bool {
    s.as_bytes()
        .windows(4)
        .any(|w| w.eq_ignore_ascii_case(b"lab(") || w.eq_ignore_ascii_case(b"lch("))
}

/// Builds a [`Fix`] whose edit range matches Stylelint's `computeEditInfo`.
#[must_use]
fn build_lightness_fix(span: Span, raw: &str, expected: &str) -> Fix {
    if expected.strip_suffix('%') == Some(raw) && !raw.is_empty() {
        let last_char = &raw[raw.len() - 1..];
        Fix::single(
            Span {
                start: span.end - 1,
                end: span.end,
            },
            format!("{last_char}%"),
        )
    } else if raw.strip_suffix('%') == Some(expected) {
        Fix::single(
            Span {
                start: span.end - 1,
                end: span.end,
            },
            "",
        )
    } else {
        Fix::single(span, expected)
    }
}

impl crate::rules::CssRule for LightnessNotation {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let mode = if primary.as_str() == Some("number") {
            LightnessMode::Number
        } else {
            LightnessMode::Percentage
        };
        Some(LightnessNotation { mode })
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

crate::impl_rule_runner!(LightnessNotation, run = [Declaration]);

impl LightnessNotation {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(val_span) = declaration_value_span(
            ctx.source,
            ident_span(&decl.name).end,
            decl.span.end,
            decl.important.as_ref().map(|imp| imp.span.start),
        ) else {
            return;
        };
        let val_raw = ctx.slice(val_span);
        if !may_include_lightness_function(val_raw) {
            return;
        }

        let tokens = tokenize_value(ctx.source, val_span);
        for (idx, tok) in tokens.iter().enumerate() {
            if tok.kind != ValueTokenKind::Function {
                continue;
            }
            let fn_name = tok.raw.strip_suffix('(').unwrap_or(tok.raw);
            let is_ok = if fn_name.eq_ignore_ascii_case("lab")
                || fn_name.eq_ignore_ascii_case("lch")
            {
                false
            } else if fn_name.eq_ignore_ascii_case("oklab") || fn_name.eq_ignore_ascii_case("oklch")
            {
                true
            } else {
                continue;
            };

            let arg0_idx = idx + 1;
            let Some(arg0) = tokens.get(arg0_idx) else {
                continue;
            };
            if arg0.kind == ValueTokenKind::CloseParen {
                continue;
            }

            let relative =
                arg0.kind == ValueTokenKind::Ident && arg0.raw.eq_ignore_ascii_case("from");
            let lightness_idx = if relative {
                let origin_idx = arg0_idx + 1;
                let Some(origin) = tokens.get(origin_idx) else {
                    continue;
                };
                if origin.kind == ValueTokenKind::CloseParen {
                    continue;
                }
                if origin.kind == ValueTokenKind::Function {
                    after_function(&tokens, origin_idx)
                } else {
                    origin_idx + 1
                }
            } else {
                arg0_idx
            };

            let Some(first) = tokens.get(lightness_idx) else {
                continue;
            };
            if first.kind == ValueTokenKind::CloseParen {
                continue;
            }

            match self.mode {
                LightnessMode::Percentage => {
                    if first.kind == ValueTokenKind::Number
                        && let Ok(num) = first.raw.parse::<f64>()
                    {
                        let pct = if is_ok { num * 100.0 } else { num };
                        let expected = format!("{}%", format_clean_float(pct));
                        let fix = build_lightness_fix(first.span, first.raw, &expected)
                            .with_node(decl.span);
                        ctx.report_with_fix(
                            Self::NAME,
                            first.span,
                            expected_message(first.raw, &expected),
                            fix,
                        );
                    }
                }
                LightnessMode::Number => {
                    if first.kind == ValueTokenKind::Percentage {
                        let num_part = &first.raw[..first.raw.len() - 1];
                        if let Ok(pct) = num_part.parse::<f64>() {
                            let num = if is_ok { pct / 100.0 } else { pct };
                            let expected = format_clean_float(num);
                            let fix = build_lightness_fix(first.span, first.raw, &expected)
                                .with_node(decl.span);
                            ctx.report_with_fix(
                                Self::NAME,
                                first.span,
                                expected_message(first.raw, &expected),
                                fix,
                            );
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::expected_message;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = "lightness-notation";

    #[test]
    fn stylelint_percentage() {
        let pass = [
            "a { color: oklch(70% 0.1 241) }",
            "a { color: lch(70% 0.1 241) }",
            "a { color: oklab(70% 0.1 241) }",
            "a { color: lab(70% 0.1 241) }",
            "a { color: lch(56.29% 19.86 200) }",
            "a { color: lch(_ 19.86 200) }",
            "a { color: oklch(56.29% 0.1 241) }",
            "a { color: hsl(170deg 60% 50% / 15%) }",
            "a { color: lch(56.29% 19.86 200/ 100%) }",
            "a { color: oklch(var(--lightness) var(--chroma) var(--hue) / var(--alpha)) }",
            "a { color: lch(var(--lightness) 19.86 200 / 100%) }",
            "a { color: oklch(/*comment*/56.29% 0.1 241) }",
            "a { color: lch(56.29% 0.1 241/*comment*/) }",
            "a { color: hsl(170deg 60% 0.5 / 15%) }",
            "a { color: lch(from red 50% c h) }",
            "a { color: lab(FROM red 50% a b) }",
            "a { color: oklch(from lch(50% 0 0) l c h) }",
        ];

        let fail = [
            reject(
                "a { color: oklch(0.7 0.1 241) }",
                "a { color: oklch(70% 0.1 241) }",
                expected_message("0.7", "70%"),
                (1, 18, 1, 21),
            )
            .with_edit_info(0, (17, 20, "70%")),
            reject(
                "a { color: lch(70 0.1 241) }",
                "a { color: lch(70% 0.1 241) }",
                expected_message("70", "70%"),
                (1, 16, 1, 18),
            )
            .with_edit_info(0, (16, 17, "0%")),
            reject(
                "a { color: oklab(0.7 0.1 241) }",
                "a { color: oklab(70% 0.1 241) }",
                expected_message("0.7", "70%"),
                (1, 18, 1, 21),
            )
            .with_edit_info(0, (17, 20, "70%")),
            reject(
                "a { color: lab(70 0.1 241) }",
                "a { color: lab(70% 0.1 241) }",
                expected_message("70", "70%"),
                (1, 16, 1, 18),
            )
            .with_edit_info(0, (16, 17, "0%")),
            reject(
                "a { color: lch(56.29 19.86 200) }",
                "a { color: lch(56.29% 19.86 200) }",
                expected_message("56.29", "56.29%"),
                (1, 16, 1, 21),
            )
            .with_edit_info(0, (19, 20, "9%")),
            reject(
                "a { color: oklch(0.5629 0.1 241) }",
                "a { color: oklch(56.29% 0.1 241) }",
                expected_message("0.5629", "56.29%"),
                (1, 18, 1, 24),
            )
            .with_edit_info(0, (17, 23, "56.29%")),
            reject(
                "a { color: lch(56.29 19.86 200/ 100%) }",
                "a { color: lch(56.29% 19.86 200/ 100%) }",
                expected_message("56.29", "56.29%"),
                (1, 16, 1, 21),
            )
            .with_edit_info(0, (19, 20, "9%")),
            reject(
                "a { color: oklch(/*comment*/0.5629 0.1 241) }",
                "a { color: oklch(/*comment*/56.29% 0.1 241) }",
                expected_message("0.5629", "56.29%"),
                (1, 29, 1, 35),
            )
            .with_edit_info(0, (28, 34, "56.29%")),
            reject(
                "a { color: lch(52.9 0.1 241/*comment*/) }",
                "a { color: lch(52.9% 0.1 241/*comment*/) }",
                expected_message("52.9", "52.9%"),
                (1, 16, 1, 20),
            )
            .with_edit_info(0, (18, 19, "9%")),
            reject(
                "a { color: lch(from red 52.9 c h) }",
                "a { color: lch(from red 52.9% c h) }",
                expected_message("52.9", "52.9%"),
                (1, 25, 1, 29),
            )
            .with_edit_info(0, (27, 28, "9%")),
            reject(
                "a { color: lch(from lch(52.9 0 0) l c h) }",
                "a { color: lch(from lch(52.9% 0 0) l c h) }",
                expected_message("52.9", "52.9%"),
                (1, 25, 1, 29),
            )
            .with_edit_info(0, (27, 28, "9%")),
            reject_warnings(
                "a {\n\tbackground-image: linear-gradient(\n\t\tto right,\n\t\tlab(29.2345 39.3825 20.0664);\n\t\tlch(56.29 19.86 236.62)\n\t);\n}",
                "a {\n\tbackground-image: linear-gradient(\n\t\tto right,\n\t\tlab(29.2345% 39.3825 20.0664);\n\t\tlch(56.29% 19.86 236.62)\n\t);\n}",
                vec![
                    (expected_message("29.2345", "29.2345%"), (4, 7, 4, 14)),
                    (expected_message("56.29", "56.29%"), (5, 7, 5, 12)),
                ],
            )
            .with_edit_info(0, (64, 65, "5%")),
            reject(
                "a { color: oklab(0 0.1 241) }",
                "a { color: oklab(0% 0.1 241) }",
                expected_message("0", "0%"),
                (1, 18, 1, 19),
            )
            .with_edit_info(0, (17, 18, "0%")),
            reject(
                "a { color: oklch(0.57 0 0) }",
                "a { color: oklch(57% 0 0) }",
                expected_message("0.57", "57%"),
                (1, 18, 1, 22),
            )
            .with_edit_info(0, (17, 21, "57%")),
        ];

        Tester::new(RULE_NAME, json!("percentage"), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_number() {
        let pass = [
            "a { color: oklch(0.7 0.1 241) }",
            "a { color: lch(0.7 0.1 241) }",
            "a { color: oklab(0.7 0.1 241) }",
            "a { color: lab(0.7 0.1 241) }",
            "a { color: lch(0.5629 19.86 200) }",
            "a { color: oklch(0.5629 0.1 241) }",
            "a { color: lch(0.5629 19.86 200/ 100%) }",
            "a { color: oklch(/*comment*/0.5629 0.1 241) }",
            "a { color: lch(0.529 0.1 241/*comment*/) }",
            "a {\n\tbackground-image: linear-gradient(\n\t\tto right,\n\t\tlab(0.292345 39.3825 20.0664);\n\t\tlch(0.5629 19.86 236.62)\n\t);\n}",
            "a { color: lch(from red .5 c h) }",
            "a { color: lab(FROM red .5 a b) }",
            "a { color: oklch(from lch(.5 0 0) l c h) }",
        ];

        let fail = [
            reject(
                "a { color: oklch(70% 0.1 241) }",
                "a { color: oklch(0.7 0.1 241) }",
                expected_message("70%", "0.7"),
                (1, 18, 1, 21),
            )
            .with_edit_info(0, (17, 20, "0.7")),
            reject(
                "a { color: lch(70% 0.1 241) }",
                "a { color: lch(70 0.1 241) }",
                expected_message("70%", "70"),
                (1, 16, 1, 19),
            )
            .with_edit_info(0, (17, 18, "")),
            reject(
                "a { color: oklab(70% 0.1 241) }",
                "a { color: oklab(0.7 0.1 241) }",
                expected_message("70%", "0.7"),
                (1, 18, 1, 21),
            )
            .with_edit_info(0, (17, 20, "0.7")),
            reject(
                "a { color: lab(70% 0.1 241) }",
                "a { color: lab(70 0.1 241) }",
                expected_message("70%", "70"),
                (1, 16, 1, 19),
            )
            .with_edit_info(0, (17, 18, "")),
            reject(
                "a { color: lch(56.29% 19.86 200) }",
                "a { color: lch(56.29 19.86 200) }",
                expected_message("56.29%", "56.29"),
                (1, 16, 1, 22),
            )
            .with_edit_info(0, (20, 21, "")),
            reject(
                "a { color: oklch(56.29% 0.1 241) }",
                "a { color: oklch(0.5629 0.1 241) }",
                expected_message("56.29%", "0.5629"),
                (1, 18, 1, 24),
            )
            .with_edit_info(0, (17, 23, "0.5629")),
            reject(
                "a { color: lch(56.29% 19.86 200/ 100%) }",
                "a { color: lch(56.29 19.86 200/ 100%) }",
                expected_message("56.29%", "56.29"),
                (1, 16, 1, 22),
            )
            .with_edit_info(0, (20, 21, "")),
            reject(
                "a { color: oklch(/*comment*/56.29% 0.1 241) }",
                "a { color: oklch(/*comment*/0.5629 0.1 241) }",
                expected_message("56.29%", "0.5629"),
                (1, 29, 1, 35),
            )
            .with_edit_info(0, (28, 34, "0.5629")),
            reject(
                "a { color: lch(52.9% 0.1 241/*comment*/) }",
                "a { color: lch(52.9 0.1 241/*comment*/) }",
                expected_message("52.9%", "52.9"),
                (1, 16, 1, 21),
            )
            .with_edit_info(0, (19, 20, "")),
            reject_warnings(
                "a {\n\tbackground-image: linear-gradient(\n\t\tto right,\n\t\tlab(29.2345% 39.3825 20.0664);\n\t\tlch(56.29% 19.86 236.62deg)\n\t);\n}",
                "a {\n\tbackground-image: linear-gradient(\n\t\tto right,\n\t\tlab(29.2345 39.3825 20.0664);\n\t\tlch(56.29 19.86 236.62deg)\n\t);\n}",
                vec![
                    (expected_message("29.2345%", "29.2345"), (4, 7, 4, 15)),
                    (expected_message("56.29%", "56.29"), (5, 7, 5, 13)),
                ],
            )
            .with_edit_info(0, (65, 66, "")),
            reject(
                "a { color: oklab(5% -100% 0.4) }",
                "a { color: oklab(0.05 -100% 0.4) }",
                expected_message("5%", "0.05"),
                (1, 18, 1, 20),
            )
            .with_edit_info(0, (17, 19, "0.05")),
            reject(
                "a { color: oklab(0% -100% 0.4) }",
                "a { color: oklab(0 -100% 0.4) }",
                expected_message("0%", "0"),
                (1, 18, 1, 20),
            )
            .with_edit_info(0, (18, 19, "")),
            reject(
                "a { color: lch(from red 52.9% c h) }",
                "a { color: lch(from red 52.9 c h) }",
                expected_message("52.9%", "52.9"),
                (1, 25, 1, 30),
            )
            .with_edit_info(0, (28, 29, "")),
            reject(
                "a { color: lch(from lch(52.9% 0 0) l c h) }",
                "a { color: lch(from lch(52.9 0 0) l c h) }",
                expected_message("52.9%", "52.9"),
                (1, 25, 1, 30),
            )
            .with_edit_info(0, (28, 29, "")),
        ];

        Tester::new(RULE_NAME, json!("number"), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn checks_lightness_in_relative_color_functions_and_edge_cases() {
        let fail_pct = [
            reject(
                "a { color: lab(from var(--base) 50 0 0); }",
                "a { color: lab(from var(--base) 50% 0 0); }",
                expected_message("50", "50%"),
                (1, 33, 1, 35),
            )
            .with_edit_info(0, (33, 34, "0%")),
            // Custom property declaration with uppercase OKLCH and multi-byte UTF-8 comment
            reject(
                "a { --brand: /* кириллица 🚀 */ OKLCH(0.5 0.1 241); }",
                "a { --brand: /* кириллица 🚀 */ OKLCH(50% 0.1 241); }",
                expected_message("0.5", "50%"),
                (1, 38, 1, 41),
            )
            .with_edit_info(0, (38, 41, "50%")),
        ];
        Tester::new(RULE_NAME, json!("percentage"), [], fail_pct)
            .with_fix(true)
            .test();

        let fail_num = [reject(
            "a { color: oklab(from red 50% 0 0); }",
            "a { color: oklab(from red 0.5 0 0); }",
            expected_message("50%", "0.5"),
            (1, 27, 1, 30),
        )
        .with_edit_info(0, (26, 29, "0.5"))];
        Tester::new(RULE_NAME, json!("number"), [], fail_num)
            .with_fix(true)
            .test();
    }
}
