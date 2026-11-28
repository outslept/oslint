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

    /// Formats the diagnostic message matching Stylelint's `messages.expected`.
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
        if start >= end {
            return;
        }

        let target_set = match self.mode {
            Mode::WithAlpha => WITHOUT_ALPHA_ALIAS_COLOR_FUNCTIONS,
            Mode::WithoutAlpha => WITH_ALPHA_ALIAS_COLOR_FUNCTIONS,
        };

        let bytes = ctx.source.as_bytes();
        let mut i = start;

        while i < end {
            let b = bytes[i];

            // Skip escape sequences.
            if b == b'\\' {
                i = (i + 2).min(end);
                continue;
            }

            // Skip block comments `/* ... */`.
            if b == b'/' && i + 1 < end && bytes[i + 1] == b'*' {
                i = skip_block_comment(bytes, i, end);
                continue;
            }

            // Skip single-line comments `// ...` when not part of a URL scheme (`://`).
            if b == b'/'
                && i + 1 < end
                && bytes[i + 1] == b'/'
                && (i == start || bytes[i - 1] != b':')
            {
                i = skip_line_comment(bytes, i, end);
                continue;
            }

            // Skip quoted string literals.
            if b == b'"' || b == b'\'' {
                i = skip_string(bytes, i, end);
                continue;
            }

            // Scan CSS identifiers that start on a clean word boundary and check if followed by `(`.
            if is_ident_start(b) && (i == start || !is_word_prefix_char(bytes[i - 1])) {
                let fn_start = i;
                let mut fn_end = i + 1;
                while fn_end < end && is_ident_char(bytes[fn_end]) {
                    fn_end += 1;
                }

                // Check for a function call `<ident>(`.
                if fn_end < end && bytes[fn_end] == b'(' {
                    let fn_name = &ctx.source[fn_start..fn_end];
                    if in_set_ignore_case(target_set, fn_name)
                        && is_standard_syntax_color_function(bytes, fn_end + 1, end)
                    {
                        let fn_start_u32 = fn_start as u32;
                        let fn_end_u32 = fn_end as u32;

                        let (fixed_name, fix) = match self.mode {
                            Mode::WithAlpha => {
                                let fixed = format!("{fn_name}a");
                                let last_char = &ctx.source[fn_end - 1..fn_end];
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
                                let fixed = ctx.source[fn_start..fn_end - 1].to_string();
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
                    }
                }

                i = fn_end;
                continue;
            }

            i += 1;
        }
    }
}

/// Checks Stylelint's `isStandardSyntaxColorFunction(node)`: returns `false` if any
/// top-level argument token inside the function call starts with `#` (hex color or
/// SCSS `#{...}` interpolation), starts with `$` (Sass variable), or contains `.$`
/// (SCSS module-namespaced variable, e.g. `rgba(module.$color, 0.5)`).
#[must_use]
fn is_standard_syntax_color_function(bytes: &[u8], args_start: usize, limit: usize) -> bool {
    let mut pos = args_start;
    let mut paren_depth: usize = 0;

    while pos < limit {
        let b = bytes[pos];

        if b == b'\\' {
            pos = (pos + 2).min(limit);
            continue;
        }

        if b == b'/' && pos + 1 < limit && bytes[pos + 1] == b'*' {
            pos = skip_block_comment(bytes, pos, limit);
            continue;
        }

        if b == b'/'
            && pos + 1 < limit
            && bytes[pos + 1] == b'/'
            && (pos == args_start || bytes[pos - 1] != b':')
        {
            pos = skip_line_comment(bytes, pos, limit);
            continue;
        }

        if b == b'"' || b == b'\'' {
            pos = skip_string(bytes, pos, limit);
            continue;
        }

        if b == b'(' {
            paren_depth += 1;
            pos += 1;
            continue;
        }

        if b == b')' {
            if paren_depth == 0 {
                return true;
            }
            paren_depth -= 1;
            pos += 1;
            continue;
        }

        if paren_depth == 0 && (b == b'#' || b == b'$') {
            return false;
        }

        pos += 1;
    }

    true
}

/// Skips a `/* ... */` block comment starting at `pos`.
#[inline]
#[must_use]
fn skip_block_comment(bytes: &[u8], mut pos: usize, len: usize) -> usize {
    pos += 2;
    while pos + 1 < len && !(bytes[pos] == b'*' && bytes[pos + 1] == b'/') {
        pos += 1;
    }
    (pos + 2).min(len)
}

/// Skips a `// ...` line comment starting at `pos`.
#[inline]
#[must_use]
fn skip_line_comment(bytes: &[u8], mut pos: usize, len: usize) -> usize {
    pos += 2;
    while pos < len && bytes[pos] != b'\n' {
        pos += 1;
    }
    pos
}

/// Skips a quoted string literal starting at `pos`.
#[inline]
#[must_use]
fn skip_string(bytes: &[u8], mut pos: usize, len: usize) -> usize {
    let quote = bytes[pos];
    pos += 1;
    while pos < len {
        let cur = bytes[pos];
        if cur == b'\\' {
            pos = (pos + 2).min(len);
            continue;
        }
        if cur == quote {
            return pos + 1;
        }
        pos += 1;
    }
    len
}

/// Returns `true` if `b` can start a CSS identifier.
#[inline]
#[must_use]
fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'-' || b >= 0x80
}

/// Returns `true` if `b` can continue a CSS identifier.
#[inline]
#[must_use]
fn is_ident_char(b: u8) -> bool {
    is_ident_start(b) || b.is_ascii_digit()
}

/// Returns `true` if `b` immediately before an identifier means the identifier is
/// part of a larger `postcss-value-parser` word (such as `module.rgba(...)`,
/// `$rgba(...)`, `#rgba(...)`, or `10rgb(...)`).
#[inline]
#[must_use]
fn is_word_prefix_char(b: u8) -> bool {
    is_ident_char(b) || matches!(b, b'.' | b'#' | b'$' | b'@' | b'\\')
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
