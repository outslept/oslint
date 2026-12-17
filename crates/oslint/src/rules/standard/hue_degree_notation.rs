//! Enforces number or angle notation for degree hues in CSS color functions (`hue-degree-notation`).
//!

//! # Checked Constructs
//!
//! 1. **Hue color functions**: Checks `hsl()`, `hsla()`, `hwb()` (hue at channel index `0`) and
//!    `lch()`, `oklch()` (hue at channel index `2`), case-insensitively, in pre-order across
//!    standard CSS declarations, custom properties, and preprocessor variable declarations.
//! 2. **Relative color syntax**: When the first argument word is `from` (case-insensitively),
//!    such as `oklch(from red l c 10)` or `hsl(FROM lch(0 0 10) 0 s l)`, the channel index is
//!    offset by `2` (`from` + origin color word or function).
//! 3. **Units and non-standard syntax**: Only bare numbers (`120`) and `deg` dimensions (`120deg`,
//!    case-insensitively) are reported. Other angle units (`rad`, `turn`, `grad`), CSS variables
//!    (`var(--hue)`), channel keywords (`h`), and preprocessor values (`$a`, `#{...}`) are ignored.

use oxc_css_parser::{Span, ast::Stylesheet};

use crate::{context::LintContext, diagnostic::Fix, utils::is_standard_syntax_value};

/// Primary option mode for [`HueDegreeNotation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HueDegreeMode {
    /// Require `<number>deg` notation (e.g., `hsl(180deg 50% 50%)`).
    Angle,
    /// Require unitless `<number>` notation (e.g., `hsl(180 50% 50%)`).
    Number,
}

crate::define_oslint_rule! {
    /// Enforces unitless or degree notation for hue values in CSS color functions.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/hue-degree-notation>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `"angle"` to add `deg` to a bare hue number,
    /// or `"number"` to remove `deg`. Auto-fix leaves other angle units alone.
    /// The rule checks `hsl()`, `hsla()`, `hwb()`, `lch()`, and `oklch()`,
    /// including relative color forms.
    ///
    /// ```css
    /// a { color: hsl(180 50% 50%); } /* fixes to hsl(180deg 50% 50%) with "angle" */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. A
    /// [hue](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Values/hue) can be an
    /// angle or a number, which is interpreted as degrees.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: hsl(198 28% 50%) }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: hsl(198deg 28% 50%) }
    /// ```
    "hue-degree-notation", style, fix = fix,
    short_description = "Specify number or angle notation for degree hues";

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct HueDegreeNotation {
        /// Configured notation mode (`"angle"` or `"number"`).
        pub mode: HueDegreeMode,
    }
}

impl Default for HueDegreeNotation {
    fn default() -> Self {
        Self {
            mode: HueDegreeMode::Angle,
        }
    }
}

impl HueDegreeNotation {
    /// Constructs the rule from the primary configuration option (`"angle"` | `"number"`).
    #[must_use]
    pub fn from_config(primary: Option<&serde_json::Value>) -> Self {
        let mode = match primary.and_then(serde_json::Value::as_str) {
            Some("number") => HueDegreeMode::Number,
            _ => HueDegreeMode::Angle,
        };
        Self { mode }
    }
}

/// Formats the diagnostic message when a hue value does not match the configured notation.
#[inline]
#[must_use]
pub fn expected_message(unfixed: &str, fixed: &str) -> String {
    format!("Expected \"{unfixed}\" to be \"{fixed}\"")
}

/// A direct child argument node (`word` or `function`) inside a color function call,
/// mirroring `postcss-value-parser`'s `node.nodes.filter(child => isValueWord(child) || isValueFunction(child))`.
#[derive(Debug, Clone, Copy)]
struct ArgNode<'a> {
    raw: &'a str,
    span: Span,
    is_function: bool,
}

/// Parsed numeric portion and unit slice of a hue token, mirroring `valueParser.unit(value)`.
#[derive(Debug, Clone, Copy)]
struct ParsedDimension<'a> {
    number: &'a str,
    unit: &'a str,
}

/// Parses `value` into a numeric prefix and unit suffix, returning `None` if `value` does not
/// start with a valid CSS number.
#[must_use]
fn parse_dimension(value: &str) -> Option<ParsedDimension<'_>> {
    let bytes = value.as_bytes();
    if bytes.is_empty() {
        return None;
    }

    let mut i = 0;
    if matches!(bytes[i], b'+' | b'-') {
        i += 1;
    }

    let int_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let has_int = i > int_start;

    let mut has_frac = false;
    if i < bytes.len() && bytes[i] == b'.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        has_frac = true;
    }

    if !has_int && !has_frac {
        return None;
    }

    // Optional scientific notation exponent (`e`/`E` followed by optional sign and digits).
    if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
        let mut exp_i = i + 1;
        if exp_i < bytes.len() && matches!(bytes[exp_i], b'+' | b'-') {
            exp_i += 1;
        }
        let exp_digits_start = exp_i;
        while exp_i < bytes.len() && bytes[exp_i].is_ascii_digit() {
            exp_i += 1;
        }
        if exp_i > exp_digits_start {
            i = exp_i;
        }
    }

    Some(ParsedDimension {
        number: &value[..i],
        unit: &value[i..],
    })
}

/// Returns `true` if `b` can be part of a CSS/preprocessor identifier name.
#[inline]
#[must_use]
const fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_') || b >= 0x80
}

/// Advances past a quoted string literal starting at `quote_idx` (`'` or `"`).
#[must_use]
fn skip_string(source: &str, quote_idx: usize) -> usize {
    let bytes = source.as_bytes();
    let quote = bytes[quote_idx];
    let mut i = quote_idx + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = skip_escape(source, i);
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

/// Advances past a `/* ... */` block comment starting at `start`.
#[must_use]
fn skip_block_comment(source: &str, start: usize) -> usize {
    source[start + 2..]
        .find("*/")
        .map_or(source.len(), |pos| start + 2 + pos + 2)
}

/// Advances past a `// ...` single-line comment starting at `start`.
#[must_use]
fn skip_line_comment(source: &str, start: usize) -> usize {
    source[start + 2..]
        .find('\n')
        .map_or(source.len(), |pos| start + 2 + pos + 1)
}

/// Finds the byte index immediately after the matching `)` for an opening `(` at `open_paren`.
/// Returns `None` if the parenthesis is unclosed.
#[must_use]
fn find_matching_paren(source: &str, open_paren: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut depth = 1usize;
    let mut i = open_paren + 1;

    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = skip_escape(source, i),
            b'\'' | b'"' => i = skip_string(source, i),
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i = skip_block_comment(source, i);
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'/' => {
                i = skip_line_comment(source, i);
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }

    None
}

/// Collects the direct `word` and `function` child nodes inside `source[start..end]`,
/// matching `postcss-value-parser`'s `node.nodes.filter(child => isValueWord(child) || isValueFunction(child))`.
#[must_use]
fn collect_function_args(source: &str, start: usize, end: usize) -> Vec<ArgNode<'_>> {
    let bytes = source.as_bytes();
    let mut args = Vec::new();
    let mut i = start;

    while i < end {
        let b = bytes[i];

        // Skip whitespace and `postcss-value-parser` dividers (`,`, `/`, `:`).
        if b.is_ascii_whitespace() || matches!(b, b',' | b':') {
            i += 1;
            continue;
        }

        // Handle comments or `/` divider.
        if b == b'/' {
            if i + 1 < end && bytes[i + 1] == b'*' {
                i = skip_block_comment(source, i).min(end);
                continue;
            }
            if i + 1 < end && bytes[i + 1] == b'/' {
                i = skip_line_comment(source, i).min(end);
                continue;
            }
            // Standalone `/` divider.
            i += 1;
            continue;
        }

        // Skip string nodes (`isValueWord` and `isValueFunction` are both false for strings).
        if matches!(b, b'\'' | b'"') {
            i = skip_string(source, i).min(end);
            continue;
        }

        // Anonymous parenthesized group `(...)` is treated as a function node in `postcss-value-parser`.
        if b == b'(' {
            let close = find_matching_paren(source, i).unwrap_or(end).min(end);
            args.push(ArgNode {
                raw: "",
                span: Span {
                    start: i as u32,
                    end: (close + 1).min(end) as u32,
                },
                is_function: true,
            });
            i = (close + 1).min(end);
            continue;
        }

        if b == b')' {
            i += 1;
            continue;
        }

        // Scan a `word` token until whitespace, comment, divider, quote, or paren.
        let word_start = i;
        while i < end {
            let cur = bytes[i];
            if cur == b'\\' {
                i = skip_escape(source, i).min(end);
                continue;
            }
            if cur.is_ascii_whitespace()
                || matches!(cur, b',' | b':' | b'\'' | b'"' | b'(' | b')')
                || cur == b'/'
            {
                break;
            }
            i += 1;
        }

        let word_end = i;
        if i < end && bytes[i] == b'(' {
            // It's a function node (`name(...)`).
            let close = find_matching_paren(source, i).unwrap_or(end).min(end);
            args.push(ArgNode {
                raw: &source[word_start..word_end],
                span: Span {
                    start: word_start as u32,
                    end: (close + 1).min(end) as u32,
                },
                is_function: true,
            });
            i = (close + 1).min(end);
        } else {
            args.push(ArgNode {
                raw: &source[word_start..word_end],
                span: Span {
                    start: word_start as u32,
                    end: word_end as u32,
                },
                is_function: false,
            });
        }
    }

    args
}

impl HueDegreeNotation {
    /// Inspects a single color function call (`fn_name` with arguments in `source[args_start..args_end]`)
    /// and reports its hue channel if it violates the configured mode.
    fn check_color_function<'a>(
        &self,
        fn_name_lower: &str,
        source: &'a str,
        args_start: usize,
        args_end: usize,
        has_emitted_fix_in_decl: &mut bool,
        ctx: &mut LintContext<'a>,
    ) {
        let base_hue_index = match fn_name_lower {
            "hsl" | "hsla" | "hwb" => 0usize,
            "lch" | "oklch" => 2usize,
            _ => return,
        };
        let args = collect_function_args(source, args_start, args_end);
        let is_relative = args
            .first()
            .is_some_and(|first| first.raw.eq_ignore_ascii_case("from"));
        let offset = if is_relative { 2 } else { 0 };
        let Some(hue) = args.get(base_hue_index + offset) else {
            return;
        };
        if hue.is_function {
            return;
        }
        let value = hue.raw;
        if !is_standard_syntax_value(value) {
            return;
        }
        let Some(dimension) = parse_dimension(value) else {
            return;
        };
        let is_degree = dimension.unit.eq_ignore_ascii_case("deg");
        let is_number = dimension.unit.is_empty();
        if !is_degree && !is_number {
            return;
        }
        match self.mode {
            HueDegreeMode::Angle => {
                if is_degree {
                    return;
                }
                let fixed = format!("{}deg", dimension.number);
                let fix = (!*has_emitted_fix_in_decl).then(|| Fix::single(hue.span, fixed.clone()));
                *has_emitted_fix_in_decl = true;
                ctx.report_with_fix(Self::NAME, hue.span, expected_message(value, &fixed), fix);
            }
            HueDegreeMode::Number => {
                if is_number {
                    return;
                }
                let fixed = dimension.number;
                let fix =
                    (!*has_emitted_fix_in_decl).then(|| Fix::single(hue.span, fixed.to_string()));
                *has_emitted_fix_in_decl = true;
                ctx.report_with_fix(Self::NAME, hue.span, expected_message(value, fixed), fix);
            }
        }
    }
}

impl crate::rules::CssRule for HueDegreeNotation {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let mode = if primary.as_str() == Some("number") {
            HueDegreeMode::Number
        } else {
            HueDegreeMode::Angle
        };
        Some(HueDegreeNotation { mode })
    }

    fn run_once<'a>(&self, ctx: &mut crate::lint::context::LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
    }
}

crate::impl_rule_runner!(HueDegreeNotation, run_once);

impl HueDegreeNotation {
    fn check_stylesheet<'a>(&self, _stylesheet: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        let bytes = source.as_bytes();
        let mut i = 0;
        let mut paren_depth = 0usize;
        let mut has_emitted_fix_in_decl = false;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => {
                    i = skip_escape(source, i);
                }
                b'\'' | b'"' => {
                    i = skip_string(source, i);
                }
                b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                    i = skip_block_comment(source, i);
                }
                b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'/' => {
                    i = skip_line_comment(source, i);
                }
                b'(' => {
                    paren_depth += 1;
                    i += 1;
                }
                b')' => {
                    paren_depth = paren_depth.saturating_sub(1);
                    i += 1;
                }
                b';' | b'{' | b'}' if paren_depth == 0 => {
                    has_emitted_fix_in_decl = false;
                    i += 1;
                }
                b if is_ident_byte(b) => {
                    let ident_start = i;
                    while i < bytes.len() && is_ident_byte(bytes[i]) {
                        if bytes[i] == b'\\' {
                            i = skip_escape(source, i);
                        } else {
                            i += 1;
                        }
                    }
                    let ident_end = i;
                    if i < bytes.len() && bytes[i] == b'(' {
                        let open_paren = i;
                        let preceded_by_qualifier = ident_start > 0
                            && matches!(bytes[ident_start - 1], b'.' | b'#' | b'$' | b'@');
                        if !preceded_by_qualifier {
                            let fn_name = &source[ident_start..ident_end];
                            let lower = fn_name.to_ascii_lowercase();
                            if lower == "url"
                                && let Some(close_paren) = find_matching_paren(source, open_paren)
                            {
                                i = close_paren + 1;
                                continue;
                            }
                            if matches!(lower.as_str(), "hsl" | "hsla" | "hwb" | "lch" | "oklch")
                                && let Some(close_paren) = find_matching_paren(source, open_paren)
                            {
                                self.check_color_function(
                                    &lower,
                                    source,
                                    open_paren + 1,
                                    close_paren,
                                    &mut has_emitted_fix_in_decl,
                                    ctx,
                                );
                            }
                        }
                        paren_depth += 1;
                        i = open_paren + 1;
                    }
                }
                _ => {
                    i += 1;
                }
            }
        }
    }
}

/// Advances past a backslash escape sequence in a UTF-8 string.
#[inline]
#[must_use]
fn skip_escape(s: &str, backslash_idx: usize) -> usize {
    if backslash_idx + 1 >= s.len() {
        return s.len();
    }
    backslash_idx
        + 1
        + s[backslash_idx + 1..]
            .chars()
            .next()
            .map_or(1, char::len_utf8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn angle_mode() {
        let pass = vec![
            "a { color: hsl(270deg 60% 50%) }",
            "a { color: hwb(120deg 0% 0%) }",
            "a { color: lch(56.29% 19.86 10deg) }",
            "a { color: lch(56.29% 19.86) }",
            "a { color: oklch(56.29% 19.86 10deg) }",
            "a { color: hsl(170deg 60% 50% / 15%) }",
            "a { color: lch(56.29% 19.86 10deg / 100%) }",
            "a { color: hsl(4.71239rad 60% 70%) }",
            "a { color: hsl(.75turn 60% 70%) }",
            "a { color: hsl(270deg, 60%, 50%) }",
            "a { color: hsla(270deg, 60%, 50%, 15%) }",
            "a { color: HSL(270deg 60% 70%) }",
            "a { color: hsl(270DEG 60% 70%) }",
            "a { color: hsl(var(--hue) var(--sat) var(--sat) / var(--alpha)) }",
            "a { color: lch(56.29% 19.86 var(--hue) / 100%) }",
            "a { color: hsl(/*comment*/270deg 60% 50%) }",
            "a { color: lch(56.29% 19.86 10deg/*comment*/) }",
            "a { color: lch(from red 1 1 1deg) }",
            "a { color: hsl(from red 1deg 1 1) }",
            "a { color: oklch(from red 1 1 1deg) }",
            "a { color: oklch(from red l c h) }",
            "a { color: oklch(from hsl(270deg 60% 50%) l c h) }",
        ];

        let fail = vec![
            reject(
                "a { color: hsl(120 60% 70%) }",
                Some("a { color: hsl(120deg 60% 70%) }"),
                expected_message("120", "120deg"),
                (1, 16, 1, 19),
            )
            .with_edit_info(0, (17, 18, "0deg")),
            reject(
                "a { color: HSL(120 60% 70% / 10%) }",
                Some("a { color: HSL(120deg 60% 70% / 10%) }"),
                expected_message("120", "120deg"),
                (1, 16, 1, 19),
            )
            .with_edit_info(0, (17, 18, "0deg")),
            reject(
                "a { color: hwb(180 0% 0%) }",
                Some("a { color: hwb(180deg 0% 0%) }"),
                expected_message("180", "180deg"),
                (1, 16, 1, 19),
            )
            .with_edit_info(0, (17, 18, "0deg")),
            reject(
                "a { color: lch(56.29% 19.86 10) }",
                Some("a { color: lch(56.29% 19.86 10deg) }"),
                expected_message("10", "10deg"),
                (1, 29, 1, 31),
            )
            .with_edit_info(0, (29, 30, "0deg")),
            reject(
                "a { color: oklch(56.29% 19.86 10) }",
                Some("a { color: oklch(56.29% 19.86 10deg) }"),
                expected_message("10", "10deg"),
                (1, 31, 1, 33),
            )
            .with_edit_info(0, (31, 32, "0deg")),
            reject(
                "a { color: oklch(from red l c 10) }",
                Some("a { color: oklch(from red l c 10deg) }"),
                expected_message("10", "10deg"),
                (1, 31, 1, 33),
            )
            .with_edit_info(0, (31, 32, "0deg")),
            reject(
                "a { color: hsl(from red 10 s l) }",
                Some("a { color: hsl(from red 10deg s l) }"),
                expected_message("10", "10deg"),
                (1, 25, 1, 27),
            )
            .with_edit_info(0, (25, 26, "0deg")),
            reject_warnings(
                "a { color: hsl(FROM lch(0 0 10) 0 s l) }",
                Some("a { color: hsl(FROM lch(0 0 10deg) 0deg s l) }"),
                vec![
                    (expected_message("0", "0deg"), (1, 33, 1, 34)),
                    (expected_message("10", "10deg"), (1, 29, 1, 31)),
                ],
            )
            .with_edit_info(0, (32, 33, "0deg")),
            reject(
                "a { color: hsl(/*comment*/120 60% 70%) }",
                Some("a { color: hsl(/*comment*/120deg 60% 70%) }"),
                expected_message("120", "120deg"),
                (1, 27, 1, 30),
            )
            .with_edit_info(0, (28, 29, "0deg")),
            reject_warnings(
                "a {\n\tbackground-image: linear-gradient(\n\t\tto right,\n\t\thsl(270 60% 70%)\n\t\tlch(56.29% 19.86 236.62)\n\t);\n}",
                Some(
                    "a {\n\tbackground-image: linear-gradient(\n\t\tto right,\n\t\thsl(270deg 60% 70%)\n\t\tlch(56.29% 19.86 236.62deg)\n\t);\n}",
                ),
                vec![
                    (expected_message("270", "270deg"), (4, 7, 4, 10)),
                    (expected_message("236.62", "236.62deg"), (5, 20, 5, 26)),
                ],
            )
            .with_edit_info(0, (60, 61, "0deg")),
        ];

        Tester::new("hue-degree-notation", json!("angle"), &pass, &fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn number_mode() {
        let pass = vec![
            "a { color: hsl(270 60% 50%) }",
            "a { color: lch(56.29% 19.86 10) }",
            "a { color: hsla(270, 60%, 50%, 15%) }",
            "a { color: hsl(from red 270 60% 50%) }",
            "a { color: hsl(from red h s l) }",
            "a { color: oklch(from red l c 40) }",
        ];

        let fail = vec![
            reject(
                "a { color: hsl(120deg 60% 70%) }",
                Some("a { color: hsl(120 60% 70%) }"),
                expected_message("120deg", "120"),
                (1, 16, 1, 22),
            )
            .with_edit_info(0, (18, 21, "")),
            reject(
                "a { color: HSL(120deg 60% 70% / 10%) }",
                Some("a { color: HSL(120 60% 70% / 10%) }"),
                expected_message("120deg", "120"),
                (1, 16, 1, 22),
            )
            .with_edit_info(0, (18, 21, "")),
            reject(
                "a { color: HSLA(120DEG, 60%, 70%, 10%) }",
                Some("a { color: HSLA(120, 60%, 70%, 10%) }"),
                expected_message("120DEG", "120"),
                (1, 17, 1, 23),
            )
            .with_edit_info(0, (19, 22, "")),
            reject(
                "a { color: lch(56.29% 19.86 10deg) }",
                Some("a { color: lch(56.29% 19.86 10) }"),
                expected_message("10deg", "10"),
                (1, 29, 1, 34),
            )
            .with_edit_info(0, (30, 33, "")),
            reject(
                "a { color: oklch(56.29% 19.86 10deg) }",
                Some("a { color: oklch(56.29% 19.86 10) }"),
                expected_message("10deg", "10"),
                (1, 31, 1, 36),
            )
            .with_edit_info(0, (32, 35, "")),
            reject(
                "a { color: oklch(from red l c 10deg) }",
                Some("a { color: oklch(from red l c 10) }"),
                expected_message("10deg", "10"),
                (1, 31, 1, 36),
            )
            .with_edit_info(0, (32, 35, "")),
            reject(
                "a { color: hsl(from red 120deg s l) }",
                Some("a { color: hsl(from red 120 s l) }"),
                expected_message("120deg", "120"),
                (1, 25, 1, 31),
            )
            .with_edit_info(0, (27, 30, "")),
            reject_warnings(
                "a {\n\tbackground-image: linear-gradient(\n\t\tto right,\n\t\thsl(270deg 60% 70%)\n\t\tlch(56.29% 19.86 236.62deg)\n\t);\n}",
                Some(
                    "a {\n\tbackground-image: linear-gradient(\n\t\tto right,\n\t\thsl(270 60% 70%)\n\t\tlch(56.29% 19.86 236.62)\n\t);\n}",
                ),
                vec![
                    (expected_message("270deg", "270"), (4, 7, 4, 13)),
                    (expected_message("236.62deg", "236.62"), (5, 20, 5, 29)),
                ],
            )
            .with_edit_info(0, (61, 64, "")),
        ];

        Tester::new("hue-degree-notation", json!("number"), &pass, &fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn scss_angle_and_number() {
        let pass_angle = vec!["$a: hsl(0deg 0 0);", "a { color: hsl($a 0 0) }"];
        let fail_angle = vec![
            reject(
                "$a: hsl(0 0 0);",
                Some("$a: hsl(0deg 0 0);"),
                expected_message("0", "0deg"),
                (1, 9, 1, 10),
            )
            .with_edit_info(0, (8, 9, "0deg")),
        ];

        Tester::new(
            "hue-degree-notation",
            json!("angle"),
            &pass_angle,
            &fail_angle,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();

        let pass_number = vec!["$a: hsl(0 0 0);", "a { color: hsl($a 0 0) }"];
        let fail_number = vec![
            reject(
                "$a: hsl(0deg 0 0);",
                Some("$a: hsl(0 0 0);"),
                expected_message("0deg", "0"),
                (1, 9, 1, 13),
            )
            .with_edit_info(0, (9, 12, "")),
        ];

        Tester::new(
            "hue-degree-notation",
            json!("number"),
            &pass_number,
            &fail_number,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn checks_hues_in_relative_color_functions() {
        let pass = vec![
            // Ignore color functions inside comments and strings
            "a { /* hsl(120 60% 70%) */ content: 'hsl(120 60% 70%)'; }",
            // Ignore hyphenated or module-prefixed non-standard function names
            "a { color: custom-hsl(120 60% 70%); }",
            "a { color: color.hsl(120, 60%, 70%); }",
            // Ignore `url(...)` with `//` and `hsl(...)` in query string
            "a { background: url(https://example.com/?color=hsl(120)); }",
            // In `lch($l 19.86 10deg)`, `$l` is a single word node so `10deg` is the 3rd channel
            "a { color: lch($l 19.86 10deg); }",
            // `calc(...)` as hue argument is a function node and ignored
            "a { color: hsl(calc(180deg + 10deg) 50% 50%); }",
            // `none` keyword as hue argument is ignored
            "a { color: hsl(none 50% 50%); }",
        ];

        let fail = vec![
            reject(
                "a { color: hsl(from var(--base) 180 50% 50%); }",
                Some("a { color: hsl(from var(--base) 180deg 50% 50%); }"),
                expected_message("180", "180deg"),
                (1, 33, 1, 36),
            ),
            reject(
                "a { color: oklch(from red 50% .2 30); }",
                Some("a { color: oklch(from red 50% .2 30deg); }"),
                expected_message("30", "30deg"),
                (1, 34, 1, 36),
            ),
            // Signed and decimal hue numbers
            reject(
                "a { color: hsl(-45.5 50% 50%); }",
                Some("a { color: hsl(-45.5deg 50% 50%); }"),
                expected_message("-45.5", "-45.5deg"),
                (1, 16, 1, 21),
            ),
            // Custom property declaration with color function
            reject(
                ":root { --brand: hwb(210 10% 20%); }",
                Some(":root { --brand: hwb(210deg 10% 20%); }"),
                expected_message("210", "210deg"),
                (1, 22, 1, 25),
            ),
            // Multi-byte UTF-8 comment before color function preserves exact column
            reject(
                "/* привет */ a { color: hsl(90 50% 50%); }",
                Some("/* привет */ a { color: hsl(90deg 50% 50%); }"),
                expected_message("90", "90deg"),
                (1, 29, 1, 31),
            ),
        ];

        Tester::new("hue-degree-notation", json!("angle"), &pass, &fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }
}
