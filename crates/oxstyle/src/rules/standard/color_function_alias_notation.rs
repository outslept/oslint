//! Specifies alias notation for color-functions with an identical syntax (`color-function-alias-notation`).
//!
//! # Checked Constructs
//!
//! 1. **Legacy alias color functions (`rgb` / `rgba`, `hsl` / `hsla`)**: Inspects
//!    every standard color function call inside declaration values (including
//!    SCSS `$variable: ...` declarations; matched case-insensitively) and enforces
//!    either the `a`-suffixed alias (`rgba()`, `hsla()`) or the non-alias form
//!    (`rgb()`, `hsl()`), regardless of whether an alpha channel argument is present.
//! 2. **Ignored non-standard preprocessor calls**: In accordance with Stylelint's
//!    `isStandardSyntaxColorFunction`, calls whose top-level arguments contain a
//!    hex color (`rgba(#fff, 0.5)`), a Sass variable (`rgba($color, 0.5)` or
//!    `rgba(module.$color, 0.5)`), or SCSS interpolation (`rgba(#{$color}, 0.5)`)
//!    are ignored.
//! 3. **Not checked**: function calls outside declaration values (at-rule
//!    parameters, selectors, mixin arguments).
use memchr::memchr;
use oxc_css_parser::Span;
use serde_json::Value;

use crate::{
    context::LintContext,
    diagnostic::Fix,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        ast::{decl_value_span, sass_variable_value_span},
        find_matching_paren_bounded, for_each_function_call_in_range,
        is_standard_syntax_color_function,
        reference::{
            WITH_ALPHA_ALIAS_COLOR_FUNCTIONS, WITHOUT_ALPHA_ALIAS_COLOR_FUNCTIONS,
            in_set_ignore_case,
        },
    },
};

/// Primary option mode for [`ColorFunctionAliasNotation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Require the `a`-suffixed alias (`rgba()`, `hsla()`).
    WithAlpha,
    /// Require the non-alias form without trailing `a` (`rgb()`, `hsl()`).
    WithoutAlpha,
}

crate::define_oxstyle_rule! {
    /// Specify alias notation for color-functions with an identical syntax.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/color-function-alias-notation>
    ///
    /// ### What it does
    ///
    /// Enforces either `"with-alpha"` (`rgba()`, `hsla()`) or `"without-alpha"` (`rgb()`, `hsl()`)
    /// for color functions with identical syntax, ignoring non-standard preprocessor calls with
    /// top-level hex or Sass variable arguments.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. `rgba()` and `hsla()` are
    /// [aliases of `rgb()` and `hsl()`](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Values/color_value/rgb),
    /// which accept an alpha value themselves.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: rgba(0 0 0) }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: rgb(0 0 0) }
    /// ```
    "color-function-alias-notation", style, fix = fix,
    short_description = "Specify alias notation for color-functions with an identical syntax.";
    #[derive(Debug, Clone, Copy)]
    pub struct ColorFunctionAliasNotation {
        /// Configured alias notation mode.
        mode: Mode,
    }
}

impl ColorFunctionAliasNotation {
    #[inline]
    #[must_use]
    fn expected_message(unfixed: &str, fixed: &str) -> String {
        format!("Expected \"{unfixed}\" to be \"{fixed}\"")
    }

    /// Checks every color function call inside the declaration value at `span`.
    fn check_value<'a>(&self, span: Span, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        let bytes = source.as_bytes();
        let start = span.start as usize;
        let end = (span.end as usize).min(bytes.len());
        if start >= end || memchr(b'(', &bytes[start..end]).is_none() {
            return;
        }
        let target_set = match self.mode {
            Mode::WithAlpha => WITHOUT_ALPHA_ALIAS_COLOR_FUNCTIONS,
            Mode::WithoutAlpha => WITH_ALPHA_ALIAS_COLOR_FUNCTIONS,
        };
        for_each_function_call_in_range(source, start, end, |fn_start, fn_end, fn_name| {
            if !in_set_ignore_case(target_set, fn_name) {
                return;
            }
            let call_end = find_matching_paren_bounded(bytes, fn_end, end).map_or(end, |c| c + 1);
            if !is_standard_syntax_color_function(bytes, fn_end + 1, call_end) {
                return;
            }
            // The names in both sets are ASCII, so slicing by byte is safe.
            let last = fn_name.len() - 1;
            let (fixed, replacement) = match self.mode {
                Mode::WithAlpha => (format!("{fn_name}a"), format!("{}a", &fn_name[last..])),
                Mode::WithoutAlpha => (fn_name[..last].to_string(), String::new()),
            };
            let name_end = fn_end as u32;
            ctx.report_with_fix(
                Self::NAME,
                Span {
                    start: fn_start as u32,
                    end: name_end,
                },
                Self::expected_message(fn_name, &fixed),
                Some(Fix::single(
                    Span {
                        start: name_end - 1,
                        end: name_end,
                    },
                    replacement,
                )),
            );
        });
    }
}

impl CssRule for ColorFunctionAliasNotation {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let mode = match primary?.as_str()? {
            "with-alpha" => Mode::WithAlpha,
            "without-alpha" => Mode::WithoutAlpha,
            _ => return None,
        };
        Some(Self { mode })
    }

    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        memchr(b'(', ctx.source.as_bytes()).is_some()
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let value_span = match node.kind() {
            AstKind::Declaration(decl) => decl_value_span(ctx.source, decl),
            AstKind::SassVariableDeclaration(decl) => sass_variable_value_span(ctx.source, decl),
            _ => None,
        };
        let Some(span) = value_span else {
            return;
        };
        self.check_value(span, ctx);
    }
}

crate::impl_rule_runner!(
    ColorFunctionAliasNotation,
    run = [Declaration, SassVariableDeclaration]
);

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{ColorFunctionAliasNotation, Mode};
    use crate::rules::CssRule;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = ColorFunctionAliasNotation::NAME;

    fn expected(unfixed: &str, fixed: &str) -> String {
        ColorFunctionAliasNotation::expected_message(unfixed, fixed)
    }

    #[test]
    fn stylelint_with_alpha() {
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
    fn stylelint_without_alpha() {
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
    fn names_keep_their_case_in_the_message_and_the_fix() {
        let pass = &["a { color: Rgba(0 0 0) }"];
        let fail = &[reject(
            "a { color: Hsl(0 0% 0%) }",
            "a { color: Hsla(0 0% 0%) }",
            expected("Hsl", "Hsla"),
            (1, 12, 1, 15),
        )];
        Tester::new(NAME, json!(["with-alpha"]), pass, fail)
            .with_fix(true)
            .test();

        let pass = &["a { color: Rgb(0 0 0) }"];
        let fail = &[reject(
            "a { color: Rgba(0 0 0) }",
            "a { color: Rgb(0 0 0) }",
            expected("Rgba", "Rgb"),
            (1, 12, 1, 16),
        )];
        Tester::new(NAME, json!(["without-alpha"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn sass_variable_declarations_are_checked() {
        let pass = &["$a: rgba(0 0 0);"];
        let fail = &[reject(
            "$a: rgb(0 0 0);",
            "$a: rgba(0 0 0);",
            expected("rgb", "rgba"),
            (1, 5, 1, 8),
        )];
        Tester::new(NAME, json!(["with-alpha"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn function_calls_outside_declarations_are_not_checked() {
        let pass = &[
            "@mixin m { @include foo(rgba(0, 0, 0, 0.5)); }",
            "@function f() { @return rgba(0, 0, 0, 0.5); }",
        ];
        let fail = &[];
        Tester::new(NAME, json!(["without-alpha"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn non_ascii_text_does_not_shift_columns() {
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
    }

    #[test]
    fn non_standard_scss_arguments_are_ignored() {
        let pass = &[
            "a { color: rgba(#fff, 0.5); }",
            "a { color: rgba($color, 0.5); }",
            "a { color: rgba(module.$color, 0.5); }",
            "a { color: rgba(#{$color}, 0.5); }",
            "a { color: module.rgba(0, 0, 0, 0.5); }",
        ];
        let fail = &[reject(
            "a { color: rgba(var(--r, $fallback), 0, 0, 0.5); }",
            "a { color: rgb(var(--r, $fallback), 0, 0, 0.5); }",
            expected("rgba", "rgb"),
            (1, 12, 1, 16),
        )];
        Tester::new(NAME, json!(["without-alpha"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_line_comments_inside_a_value_are_skipped() {
        // Pending Compare (O5): Stylelint parses the raw value, where `$comment`
        // could make the call non-standard.
        let pass = &["a { color: rgb(0 0 0); }"];
        let fail = &[reject(
            "a {\n  color: rgba(\n    0, 0, 0 // $comment\n  );\n}",
            "a {\n  color: rgb(\n    0, 0, 0 // $comment\n  );\n}",
            expected("rgba", "rgb"),
            (2, 10, 2, 14),
        )];
        Tester::new(NAME, json!(["without-alpha"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn only_the_two_keywords_enable_the_rule() {
        let mode = |primary: Value| {
            ColorFunctionAliasNotation::from_configuration(Some(&primary), None).map(|r| r.mode)
        };
        assert_eq!(mode(json!("with-alpha")), Some(Mode::WithAlpha));
        assert_eq!(mode(json!("without-alpha")), Some(Mode::WithoutAlpha));
        assert_eq!(mode(json!("always")), None);
        assert_eq!(mode(json!(true)), None);
        assert!(ColorFunctionAliasNotation::from_configuration(None, None).is_none());
    }
}
