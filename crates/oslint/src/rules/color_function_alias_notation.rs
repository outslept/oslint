//! Specifies alias notation for color-functions with an identical syntax (`color-function-alias-notation`).
//!
//! # Checked Constructs
//!
//! 1. **Legacy alias color functions (`rgb` / `rgba`, `hsl` / `hsla`)**: Inspects
//!    every standard color function call inside declaration values (matched
//!    case-insensitively) and enforces either the `a`-suffixed alias (`rgba()`,
//!    `hsla()`) or the non-alias form (`rgb()`, `hsl()`), regardless of whether
//!    an alpha channel argument is present.
//! 2. **Ignored non-standard preprocessor calls**: In accordance with Stylelint's
//!    `isStandardSyntaxColorFunction`, calls whose top-level arguments contain a
//!    hex color (`rgba(#fff, 0.5)`), a Sass variable (`rgba($color, 0.5)` or
//!    `rgba(module.$color, 0.5)`), or SCSS interpolation (`rgba(#{$color}, 0.5)`)
//!    are ignored.

use oxc_css_parser::{Span, ast::Declaration};
use serde_json::Value;

use crate::{
    context::LintContext,
    fix::Fix,
    rules::Rule,
    utils::{
        ast::decl_value_span,
        for_each_function_call_in_range, is_standard_syntax_color_function,
        reference::{
            WITH_ALPHA_ALIAS_COLOR_FUNCTIONS, WITHOUT_ALPHA_ALIAS_COLOR_FUNCTIONS,
            in_set_ignore_case,
        },
    },
};

/// Primary option mode for [`ColorFunctionAliasNotation`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Require the `a`-suffixed alias (`rgba()`, `hsla()`).
    WithAlpha,
    /// Require the non-alias form without trailing `a` (`rgb()`, `hsl()`).
    #[default]
    WithoutAlpha,
}

crate::define_stx_lint! {
    /// Specify alias notation for color-functions with an identical syntax.
    ///
    /// Enforces either `"with-alpha"` (`rgba()`, `hsla()`) or `"without-alpha"` (`rgb()`, `hsl()`)
    /// for color functions with identical syntax, ignoring non-standard preprocessor calls with
    /// top-level hex or Sass variable arguments.
    "color-function-alias-notation", style, fix = fix,
    short_description = "Specify alias notation for color-functions with an identical syntax.";

    #[derive(Debug, Default, Clone)]
    pub struct ColorFunctionAliasNotation {
        /// Configured alias notation mode.
        mode: Mode,
    }
}

impl ColorFunctionAliasNotation {
    /// Constructs [`ColorFunctionAliasNotation`] from the rule's primary option.
    ///
    /// Returns `None` if the primary option is neither `"with-alpha"` nor `"without-alpha"`.
    #[must_use]
    pub fn from_primary(primary: &Value) -> Option<Self> {
        let mode = match primary.as_str()? {
            "with-alpha" => Mode::WithAlpha,
            "without-alpha" => Mode::WithoutAlpha,
            _ => return None,
        };
        Some(Self { mode })
    }

    #[inline]
    #[must_use]
    fn expected_message(unfixed: &str, fixed: &str) -> String {
        format!("Expected \"{unfixed}\" to be \"{fixed}\"")
    }
}

impl Rule for ColorFunctionAliasNotation {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(val_span) = decl_value_span(ctx.source, decl) else {
            return;
        };
        let start = val_span.start as usize;
        let end = (val_span.end as usize).min(ctx.source.len());
        let target_set = match self.mode {
            Mode::WithAlpha => WITHOUT_ALPHA_ALIAS_COLOR_FUNCTIONS,
            Mode::WithoutAlpha => WITH_ALPHA_ALIAS_COLOR_FUNCTIONS,
        };
        let bytes = ctx.source.as_bytes();
        let source = ctx.source;

        for_each_function_call_in_range(source, start, end, |fn_start, fn_end, fn_name| {
            if !in_set_ignore_case(target_set, fn_name)
                || !is_standard_syntax_color_function(bytes, fn_end + 1, end)
            {
                return;
            }
            let fn_start_u32 = fn_start as u32;
            let fn_end_u32 = fn_end as u32;
            let (fixed_name, fix) = match self.mode {
                Mode::WithAlpha => {
                    let fixed = format!("{fn_name}a");
                    let last_char = &source[fn_end - 1..fn_end];
                    let fix = Fix::single(
                        Span {
                            start: fn_end_u32 - 1,
                            end: fn_end_u32,
                        },
                        format!("{last_char}a"),
                    );
                    (fixed, fix)
                }
                Mode::WithoutAlpha => {
                    let fixed = source[fn_start..fn_end - 1].to_string();
                    let fix = Fix::single(
                        Span {
                            start: fn_end_u32 - 1,
                            end: fn_end_u32,
                        },
                        String::new(),
                    );
                    (fixed, fix)
                }
            };
            ctx.report_with_fix(
                self.name(),
                Span {
                    start: fn_start_u32,
                    end: fn_end_u32,
                },
                Self::expected_message(fn_name, &fixed_name),
                Some(fix),
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::ColorFunctionAliasNotation;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = ColorFunctionAliasNotation::NAME;

    fn expected(unfixed: &str, fixed: &str) -> String {
        ColorFunctionAliasNotation::expected_message(unfixed, fixed)
    }

    #[test]
    fn with_alpha() {
        let pass = &[
            "a { color: rgba(0 0 0) }",
            "a { color: hsla(4.71239rad 60% 70%) }",
            "a { color: HSLA(270 60% 70%) }",
            "a { color: RGBA(240 0 0 / 50%) }",
            "a {\n\tcolor: hsla(\n\t\t270 /* comment */\n\t\t60%\n\t\t50%\n\t\t/* comment */ / 15%\n\t)\n}",
        ];

        let fail = &[
            reject(
                "a { color: rgb(0 0 0) }",
                "a { color: rgba(0 0 0) }",
                expected("rgb", "rgba"),
                (1, 12, 1, 15),
            )
            .with_edit_info(0, (13, 14, "ba")),
            reject(
                "a { color: hsl(270 60% 70%) }",
                "a { color: hsla(270 60% 70%) }",
                expected("hsl", "hsla"),
                (1, 12, 1, 15),
            )
            .with_edit_info(0, (13, 14, "la")),
            reject(
                "a {\n\tcolor: HSL(\n\t\tcalc(var(--hue) + 30)\n\t\t28% 50% /\n\t\t0.2\n\t);\n}",
                "a {\n\tcolor: HSLa(\n\t\tcalc(var(--hue) + 30)\n\t\t28% 50% /\n\t\t0.2\n\t);\n}",
                expected("HSL", "HSLa"),
                (2, 9, 2, 12),
            )
            .with_edit_info(0, (14, 15, "La")),
        ];

        Tester::new(NAME, json!(["with-alpha"]), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn without_alpha() {
        let pass = &[
            "a { color: rgb(0 0 0) }",
            "a { color: hsl(4.71239rad 60% 70%) }",
            "a { color: HSL(270 60% 70%) }",
            "a { color: RGB(240 0 0 / 50%) }",
            "a {\n\tcolor: hsl(\n\t\t270 /* comment */\n\t\t60%\n\t\t50%\n\t\t/* comment */ / 15%\n\t)\n}",
        ];

        let fail = &[
            reject(
                "a { color: rgba(0 0 0) }",
                "a { color: rgb(0 0 0) }",
                expected("rgba", "rgb"),
                (1, 12, 1, 16),
            )
            .with_edit_info(0, (14, 15, "")),
            reject(
                "a { color: hsla(270 60% 70%) }",
                "a { color: hsl(270 60% 70%) }",
                expected("hsla", "hsl"),
                (1, 12, 1, 16),
            )
            .with_edit_info(0, (14, 15, "")),
            reject(
                "a {\n\tcolor: HSLA(\n\t\tcalc(var(--hue) + 30)\n\t\t28% 50% /\n\t\t0.2\n\t);\n}",
                "a {\n\tcolor: HSL(\n\t\tcalc(var(--hue) + 30)\n\t\t28% 50% /\n\t\t0.2\n\t);\n}",
                expected("HSLA", "HSL"),
                (2, 9, 2, 13),
            )
            .with_edit_info(0, (15, 16, "")),
        ];

        Tester::new(NAME, json!(["without-alpha"]), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn edge_cases_utf8_and_preprocessors() {
        let pass = &[
            "a { content: \"rgba(0, 0, 0, 0.5)\"; }",
            "a { color: /* rgba(0, 0, 0, 0.5) */ rgb(0 0 0); }",
            "a { color: var(--цвет, rgb(0 0 0)); }",
            "a { color: custom-rgba(0 0 0); }",
        ];

        let fail = &[
            reject(
                "a { color: /* 日本語 */ rgba(0 0 0); }",
                "a { color: /* 日本語 */ rgb(0 0 0); }",
                expected("rgba", "rgb"),
                (1, 22, 1, 26),
            ),
            reject(
                "a { color: var(--цвет, rgba(0 0 0)); }",
                "a { color: var(--цвет, rgb(0 0 0)); }",
                expected("rgba", "rgb"),
                (1, 24, 1, 28),
            ),
            reject_warnings(
                "a { background: linear-gradient(rgba(0 0 0), hsla(0 0% 0%)); }",
                "a { background: linear-gradient(rgb(0 0 0), hsl(0 0% 0%)); }",
                vec![
                    (expected("rgba", "rgb"), (1, 33, 1, 37)),
                    (expected("hsla", "hsl"), (1, 46, 1, 50)),
                ],
            ),
        ];

        Tester::new(NAME, json!(["without-alpha"]), pass, fail)
            .with_fix(true)
            .test();

        let scss_pass = &[
            "a { color: rgba(#fff, 0.5); }",
            "a { color: rgba($color, 0.5); }",
            "a { color: rgba(module.$color, 0.5); }",
            "a { color: rgba(#{$color}, 0.5); }",
            "a { color: module.rgba(0, 0, 0, 0.5); }",
        ];

        let scss_fail = &[
            reject(
                "a {\n  color: rgba(\n    0, 0, 0 // $comment\n  );\n}",
                "a {\n  color: rgb(\n    0, 0, 0 // $comment\n  );\n}",
                expected("rgba", "rgb"),
                (2, 10, 2, 14),
            ),
            reject(
                "a { color: rgba(var(--r, $fallback), 0, 0, 0.5); }",
                "a { color: rgb(var(--r, $fallback), 0, 0, 0.5); }",
                expected("rgba", "rgb"),
                (1, 12, 1, 16),
            ),
        ];

        Tester::new(NAME, json!(["without-alpha"]), scss_pass, scss_fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
}
