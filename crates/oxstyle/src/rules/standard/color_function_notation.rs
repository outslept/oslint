//! Specifies modern or legacy notation for applicable color-functions (`color-function-notation`).
//!
//! # Checked Constructs
//!
//! 1. **Legacy-capable color functions (`rgb`, `rgba`, `hsl`, `hsla`)** inside
//!    declaration values (including SCSS `$variable: ...` declarations): checks
//!    calls with at least 5 `postcss-value-parser` child nodes (three channel
//!    arguments and their separators) and enforces either space-separated modern
//!    syntax (`rgb(0 0 0 / 0.5)`) or comma-separated legacy syntax
//!    (`rgba(0, 0, 0, 0.5)`). When autofixing to `"modern"`, comma separators
//!    are converted to spaces (or `/` before the fourth argument) and any
//!    trailing `a` suffix on `rgba` / `hsla` is removed.
//! 2. **Ignored constructs**:
//!    - Non-standard preprocessor calls whose top-level arguments start with `#`
//!      (hex color or SCSS interpolation), start with `$` (Sass variable), or
//!      contain `.$` (SCSS module-namespaced variable), per Stylelint's
//!      `isStandardSyntaxColorFunction`.
//!    - Module-namespaced calls such as `color.rgb(...)`.
//!    - Calls with fewer than 5 child nodes (e.g. `rgb(white, 0.5)`).
//!    - Calls containing a direct `var()` argument when
//!      `ignore: ["with-var-inside"]` is configured.
//!    - Function calls outside declaration values (at-rule parameters,
//!      selectors, mixin arguments).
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
        options::secondary_has_flag,
        reference::{
            LEGACY_NOTATION_COLOR_FUNCTIONS, WITH_ALPHA_ALIAS_COLOR_FUNCTIONS, in_set_ignore_case,
        },
        skip_block_comment_bounded, skip_line_comment_bounded, skip_string_bounded,
    },
};

/// Primary option mode for [`ColorFunctionNotation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Space-separated channels with optional `/ <alpha>` and canonical `rgb`/`hsl` names.
    Modern,
    /// Comma-separated arguments (`rgb(r, g, b)` / `rgba(r, g, b, a)`).
    Legacy,
}

impl Mode {
    #[inline]
    #[must_use]
    fn as_str(self) -> &'static str {
        match self {
            Self::Modern => "modern",
            Self::Legacy => "legacy",
        }
    }
}

crate::define_oxstyle_rule! {
    /// Specify modern or legacy notation for applicable color-functions.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/color-function-notation>
    ///
    /// ### What it does
    ///
    /// Enforces either `"modern"` (space-separated channels with optional `/ <alpha>`) or
    /// `"legacy"` (comma-separated channels) notation for `rgb()`, `rgba()`, `hsl()`, and `hsla()`,
    /// with optional `ignore: ["with-var-inside"]` support and autofix for `"modern"`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. `rgb()` and `hsl()` accept a
    /// [modern syntax](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Values/color_value/rgb#syntax)
    /// and a legacy syntax. The modern syntax follows the rest of CSS, where values are
    /// space-separated, the alpha value follows a slash, and commas separate repetitions only,
    /// while the legacy syntax separates every argument with commas.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: rgb(0, 0, 0) }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: rgb(0 0 0) }
    /// ```
    "color-function-notation", style, fix = conditional,
    short_description = "Specify modern or legacy notation for applicable color-functions.";
    #[derive(Debug, Clone, Copy)]
    pub struct ColorFunctionNotation {
        /// Configured notation mode (`"modern"` or `"legacy"`).
        mode: Mode,
        /// Whether to ignore color functions containing a direct `var()` argument.
        ignore_with_var_inside: bool,
    }
}

/// A comma divider with the whitespace around it, mirroring a
/// `postcss-value-parser` `div` node (`before` / `after`).
#[derive(Debug, Clone, Copy)]
struct CommaSpan {
    /// Start of the whitespace before the comma.
    before_start: usize,
    /// Position of the comma itself.
    comma: usize,
    /// End of the whitespace after the comma.
    after_end: usize,
}

/// A direct child node of a color function's argument list, mirroring
/// `postcss-value-parser` node segmentation.
#[derive(Debug, Clone, Copy)]
enum ArgNode {
    /// A comma `,` divider.
    Comma(CommaSpan),
    /// A slash `/` divider.
    Slash,
    /// A `var(...)` function call.
    VarFunction,
    /// A word that disqualifies the call as a standard CSS color function
    /// (starts with `#` or `$`, or contains `.$`).
    NonStandardWord,
    /// Any other node (`word`, `function`, `string`, `comment`, `space`).
    Other,
}

/// Facts about the argument list that the checks need, gathered without allocating.
#[derive(Debug, Default)]
struct ArgSummary {
    nodes: u32,
    commas: u32,
    has_slash: bool,
    has_var: bool,
    non_standard: bool,
}

impl ArgSummary {
    fn record(&mut self, node: &ArgNode) {
        self.nodes += 1;
        match node {
            ArgNode::Comma(_) => self.commas += 1,
            ArgNode::Slash => self.has_slash = true,
            ArgNode::VarFunction => self.has_var = true,
            ArgNode::NonStandardWord => self.non_standard = true,
            ArgNode::Other => {}
        }
    }

    /// Stylelint's `isLikelyLegacy`: any slash means modern, otherwise 2 or 3 commas mean legacy.
    fn is_likely_legacy(&self) -> bool {
        !self.has_slash && (self.commas == 2 || self.commas == 3)
    }
}

impl ColorFunctionNotation {
    #[inline]
    #[must_use]
    fn expected_message(self) -> String {
        format!("Expected {} color-function notation", self.mode.as_str())
    }

    /// Checks every color function call inside the declaration value at `span`.
    fn check_value<'a>(&self, span: Span, decl_span: Span, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        let bytes = source.as_bytes();
        let start = span.start as usize;
        let end = (span.end as usize).min(bytes.len());
        if start >= end {
            return;
        }
        let value = &bytes[start..end];
        if memchr(b'(', value).is_none()
            || (self.mode == Mode::Modern && memchr(b',', value).is_none())
        {
            return;
        }
        for_each_function_call_in_range(source, start, end, |fn_start, fn_end, fn_name| {
            if !in_set_ignore_case(LEGACY_NOTATION_COLOR_FUNCTIONS, fn_name) {
                return;
            }
            if let Some(close) = find_matching_paren_bounded(bytes, fn_end, end) {
                self.check_call(ctx, decl_span, fn_start, fn_end, close);
            }
        });
    }

    /// Inspects one call: `fn_start..fn_end` is the name, `close` the index of `)`.
    fn check_call<'a>(
        &self,
        ctx: &mut LintContext<'a>,
        decl_span: Span,
        fn_start: usize,
        fn_end: usize,
        close: usize,
    ) {
        let source = ctx.source;
        let mut summary = ArgSummary::default();
        scan_args(source, fn_end + 1, close, |node| summary.record(&node));

        if summary.non_standard
            || summary.nodes < 5
            || (self.ignore_with_var_inside && summary.has_var)
        {
            return;
        }
        let likely_legacy = summary.is_likely_legacy();
        let violates = match self.mode {
            Mode::Modern => likely_legacy,
            Mode::Legacy => !likely_legacy,
        };
        if !violates {
            return;
        }

        let span = Span {
            start: fn_start as u32,
            end: (close + 1) as u32,
        };
        let fix = match self.mode {
            Mode::Modern => {
                Some(modern_fix(source, span, fn_start, fn_end, close).with_node(decl_span))
            }
            Mode::Legacy => None,
        };
        ctx.report_with_fix(Self::NAME, span, self.expected_message(), fix);
    }
}

impl CssRule for ColorFunctionNotation {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let mode = match primary?.as_str()? {
            "modern" => Mode::Modern,
            "legacy" => Mode::Legacy,
            _ => return None,
        };
        let ignore_with_var_inside = secondary_has_flag(
            secondary.and_then(Value::as_object),
            "ignore",
            "with-var-inside",
        );
        Some(Self {
            mode,
            ignore_with_var_inside,
        })
    }

    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        let bytes = ctx.source.as_bytes();
        memchr(b'(', bytes).is_some()
            && (self.mode == Mode::Legacy || memchr(b',', bytes).is_some())
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let (value_span, decl_span) = match node.kind() {
            AstKind::Declaration(decl) => (decl_value_span(ctx.source, decl), decl.span),
            AstKind::SassVariableDeclaration(decl) => {
                (sass_variable_value_span(ctx.source, decl), decl.span)
            }
            _ => return,
        };
        let Some(span) = value_span else {
            return;
        };
        self.check_value(span, decl_span, ctx);
    }
}

crate::impl_rule_runner!(
    ColorFunctionNotation,
    run = [Declaration, SassVariableDeclaration]
);

/// Builds the autofix for a legacy-notation call as a minimal edit.
fn modern_fix(source: &str, span: Span, fn_start: usize, fn_end: usize, close: usize) -> Fix {
    let mut commas = Vec::with_capacity(3);
    scan_args(source, fn_end + 1, close, |node| {
        if let ArgNode::Comma(comma) = node {
            commas.push(comma);
        }
    });
    let fixed = build_modern_fixed_call(source, fn_start, fn_end, close, &commas);
    minimal_edit_fix(span, &source[fn_start..=close], &fixed)
}

/// Constructs the autofixed modern call: the first two commas become spaces,
/// later ones become `/`, and the `a` of `rgba` / `hsla` is dropped.
#[must_use]
fn build_modern_fixed_call(
    source: &str,
    fn_start: usize,
    fn_end: usize,
    close: usize,
    commas: &[CommaSpan],
) -> String {
    // The alias names are ASCII, so slicing off the last byte is safe.
    let fn_name = &source[fn_start..fn_end];
    let fixed_name = if in_set_ignore_case(WITH_ALPHA_ALIAS_COLOR_FUNCTIONS, fn_name) {
        &fn_name[..fn_name.len() - 1]
    } else {
        fn_name
    };
    let mut out = String::with_capacity(close - fn_start + 4);
    out.push_str(fixed_name);
    out.push('(');
    let mut cursor = fn_end + 1;
    for (index, comma) in commas.iter().enumerate() {
        out.push_str(&source[cursor..comma.before_start]);
        let before = &source[comma.before_start..comma.comma];
        let after = &source[comma.comma + 1..comma.after_end];
        if index < 2 {
            out.push_str(at_least_one_space(after));
        } else {
            out.push_str(at_least_one_space(before));
            out.push('/');
            out.push_str(at_least_one_space(after));
        }
        cursor = comma.after_end;
    }
    out.push_str(&source[cursor..=close]);
    out
}

#[inline]
#[must_use]
fn at_least_one_space(whitespace: &str) -> &str {
    if whitespace.is_empty() {
        " "
    } else {
        whitespace
    }
}

/// Computes the minimal edit between `orig` (located at `orig_span`) and `fixed`
/// by trimming their longest common prefix and suffix on UTF-8 character boundaries.
#[must_use]
fn minimal_edit_fix(orig_span: Span, orig: &str, fixed: &str) -> Fix {
    let ob = orig.as_bytes();
    let fb = fixed.as_bytes();
    let mut prefix = 0;
    while prefix < ob.len() && prefix < fb.len() && ob[prefix] == fb[prefix] {
        prefix += 1;
    }
    while prefix > 0 && !(orig.is_char_boundary(prefix) && fixed.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let mut suffix = 0;
    while suffix < ob.len() - prefix
        && suffix < fb.len() - prefix
        && ob[ob.len() - 1 - suffix] == fb[fb.len() - 1 - suffix]
    {
        suffix += 1;
    }
    while suffix > 0
        && !(orig.is_char_boundary(ob.len() - suffix) && fixed.is_char_boundary(fb.len() - suffix))
    {
        suffix -= 1;
    }
    Fix::single(
        Span {
            start: orig_span.start + prefix as u32,
            end: orig_span.end - suffix as u32,
        },
        fixed[prefix..fb.len() - suffix].to_string(),
    )
}

/// Walks the direct child nodes of an argument list (`args_start..args_end`,
/// exclusive of the parentheses) the way `postcss-value-parser` segments them.
///
/// Whitespace right after `(` and right before `)` belongs to the function
/// (`before` / `after`), not to its nodes. Works on bytes only, so escapes
/// followed by multi-byte characters cannot cause a slicing panic.
fn scan_args(source: &str, args_start: usize, args_end: usize, mut visit: impl FnMut(ArgNode)) {
    let bytes = source.as_bytes();
    let mut pos = args_start;
    while pos < args_end && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    let mut end = args_end;
    while end > pos && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }

    while pos < end {
        let ws_start = pos;
        while pos < end && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= end {
            break;
        }
        let byte = bytes[pos];
        let next = if pos + 1 < end { bytes[pos + 1] } else { 0 };

        if byte == b',' {
            let comma = pos;
            pos += 1;
            while pos < end && bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            visit(ArgNode::Comma(CommaSpan {
                before_start: ws_start,
                comma,
                after_end: pos,
            }));
            continue;
        }
        if byte == b'/' && next != b'*' && next != b'/' {
            pos += 1;
            while pos < end && bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            visit(ArgNode::Slash);
            continue;
        }
        if pos > ws_start {
            // Whitespace between two nodes is a `space` node.
            visit(ArgNode::Other);
        }
        match byte {
            b'/' if next == b'*' => {
                pos = skip_block_comment_bounded(bytes, pos, end);
                visit(ArgNode::Other);
            }
            b'/' => {
                pos = skip_line_comment_bounded(bytes, pos, end);
                visit(ArgNode::Other);
            }
            b'"' | b'\'' => {
                pos = skip_string_bounded(bytes, pos, end);
                visit(ArgNode::Other);
            }
            b'(' => {
                pos = find_matching_paren_bounded(bytes, pos, end).map_or(end, |c| c + 1);
                visit(ArgNode::Other);
            }
            _ => pos = scan_word(bytes, pos, end, &mut visit),
        }
    }
}

/// Scans a word or a function call starting at `start` and returns the position after it.
fn scan_word(bytes: &[u8], start: usize, end: usize, visit: &mut impl FnMut(ArgNode)) -> usize {
    let mut pos = start;
    while pos < end {
        match bytes[pos] {
            b'\\' => pos = (pos + 2).min(end),
            b',' | b'/' | b'(' | b')' | b'"' | b'\'' => break,
            b if b.is_ascii_whitespace() => break,
            _ => pos += 1,
        }
    }
    if pos == start {
        // A stray `)`: consume it so the scan always makes progress.
        visit(ArgNode::Other);
        return start + 1;
    }
    if pos < end && bytes[pos] == b'(' {
        let is_var = bytes[start..pos].eq_ignore_ascii_case(b"var");
        visit(if is_var {
            ArgNode::VarFunction
        } else {
            ArgNode::Other
        });
        return find_matching_paren_bounded(bytes, pos, end).map_or(end, |c| c + 1);
    }
    let word = &bytes[start..pos];
    let non_standard = matches!(word[0], b'#' | b'$') || word.windows(2).any(|w| w == b".$");
    visit(if non_standard {
        ArgNode::NonStandardWord
    } else {
        ArgNode::Other
    });
    pos
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{ColorFunctionNotation, Mode};
    use crate::rules::CssRule;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = ColorFunctionNotation::NAME;
    const MODERN_MESSAGE: &str = "Expected modern color-function notation";
    const LEGACY_MESSAGE: &str = "Expected legacy color-function notation";

    #[test]
    fn stylelint_modern() {
        let pass = &[
            "a { color: rgb(0 0 0) }",
            "a { color: rgb(12 122 231 / 0.2) }",
            "a { color: rgb(51 170 51 / 20%) }",
            "a { color: hsl(4.71239rad 60% 70%) }",
            "a { color: hsl(.75turn 60% 70%) }",
            "a { color: hsl(270 60% 50% / .15) }",
            "a { color: hsl(270 60% 50% / 15%) }",
            "a { color: HSL(270 60% 70%) }",
            "a { color: RgB(240 0 0 / 50%) }",
            "a { color: hsl(var(--hue) var(--sat) var(--sat) / var(--alpha)) }",
            "a {\n\tcolor: hsl(270 60% 50%\n\t\t/ 15%)\n}",
            "a {\n\tcolor: hsl(\n\t\t270\n\t\t60%\n\t\t50%\n\t\t/ 15%\n\t)\n}",
            "a {\n\tcolor: hsl(\n\t\t270 /* comment */\n\t\t60%\n\t\t50%\n\t\t/* comment */ / 15%\n\t)\n}",
        ];
        let fail = &[
            reject(
                "a { color: rgb(0, 0, 0) }",
                "a { color: rgb(0 0 0) }",
                MODERN_MESSAGE,
                (1, 12, 1, 24),
            )
            .with_edit_info(0, (16, 20, " 0")),
            reject(
                "a { color: rgba(0, 0, 0, 0) }",
                "a { color: rgb(0 0 0 / 0) }",
                MODERN_MESSAGE,
                (1, 12, 1, 28),
            )
            .with_edit_info(0, (14, 24, "(0 0 0 /")),
            reject(
                "a { color: rgba(0, 0, 0, 50%) }",
                "a { color: rgb(0 0 0 / 50%) }",
                MODERN_MESSAGE,
                (1, 12, 1, 30),
            )
            .with_edit_info(0, (14, 24, "(0 0 0 /")),
            reject(
                "a { color: rgba(0 , 0 , 0 , 50%) }",
                "a { color: rgb(0 0 0 / 50%) }",
                MODERN_MESSAGE,
                (1, 12, 1, 33),
            )
            .with_edit_info(0, (14, 27, "(0 0 0 /")),
            reject(
                "a { color: rgba(0,0,0,50%) }",
                "a { color: rgb(0 0 0 / 50%) }",
                MODERN_MESSAGE,
                (1, 12, 1, 27),
            )
            .with_edit_info(0, (14, 22, "(0 0 0 / ")),
            reject(
                "a { color: rgba(var(--r, 20), var(--g), var(--b), 0.6); }",
                "a { color: rgb(var(--r, 20) var(--g) var(--b) / 0.6); }",
                MODERN_MESSAGE,
                (1, 12, 1, 55),
            )
            .with_edit_info(0, (14, 49, "(var(--r, 20) var(--g) var(--b) /")),
            reject(
                "a {\n\tcolor: HSLA(\n\t\tcalc(var(--hue) + 30),\n\t\t28%, 50%, 0.2\n\t);\n}",
                "a {\n\tcolor: HSL(\n\t\tcalc(var(--hue) + 30)\n\t\t28% 50% / 0.2\n\t);\n}",
                MODERN_MESSAGE,
                (2, 9, 5, 3),
            )
            .with_edit_info(0, (15, 54, "(\n\t\tcalc(var(--hue) + 30)\n\t\t28% 50% /")),
            reject(
                "a {\n\tcolor: HSLA(\n\t\tcalc(var(--hue) + 30),\n\t\t28%, 50%,\n\t\t0.2\n\t);\n}",
                "a {\n\tcolor: HSL(\n\t\tcalc(var(--hue) + 30)\n\t\t28% 50% /\n\t\t0.2\n\t);\n}",
                MODERN_MESSAGE,
                (2, 9, 6, 3),
            )
            .with_edit_info(0, (15, 54, "(\n\t\tcalc(var(--hue) + 30)\n\t\t28% 50% /")),
            reject(
                "a {\n\tcolor: HSLA(\n\t\tcalc(var(--hue) + 30),\n\t\t28%,\n\t\t50%, 0.2\n\t);\n}",
                "a {\n\tcolor: HSL(\n\t\tcalc(var(--hue) + 30)\n\t\t28%\n\t\t50% / 0.2\n\t);\n}",
                MODERN_MESSAGE,
                (2, 9, 6, 3),
            )
            .with_edit_info(0, (15, 56, "(\n\t\tcalc(var(--hue) + 30)\n\t\t28%\n\t\t50% /")),
            reject(
                "a {\n\tcolor: HSLA(\n\t\tcalc(var(--hue) + 30) /* comment */,\n\t\t28%, 50% /* comment */, 0.2\n\t);\n}",
                "a {\n\tcolor: HSL(\n\t\tcalc(var(--hue) + 30) /* comment */\n\t\t28% 50% /* comment */ / 0.2\n\t);\n}",
                MODERN_MESSAGE,
                (2, 9, 5, 3),
            )
            .with_edit_info(
                0,
                (
                    15,
                    82,
                    "(\n\t\tcalc(var(--hue) + 30) /* comment */\n\t\t28% 50% /* comment */ /",
                ),
            ),
            reject(
                "a {\n\tcolor: HSLA(\n\t\tcalc(var(--hue) + 30) /* comment */,\n\t\t28%, 50% /* comment */\n\t\t, 0.2\n\t);\n}",
                "a {\n\tcolor: HSL(\n\t\tcalc(var(--hue) + 30) /* comment */\n\t\t28% 50% /* comment */\n\t\t/ 0.2\n\t);\n}",
                MODERN_MESSAGE,
                (2, 9, 6, 3),
            )
            .with_edit_info(
                0,
                (
                    15,
                    85,
                    "(\n\t\tcalc(var(--hue) + 30) /* comment */\n\t\t28% 50% /* comment */\n\t\t/",
                ),
            ),
        ];
        Tester::new(NAME, json!(["modern"]), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn stylelint_legacy() {
        let pass = &[
            "a { color: rgb(0, 0, 0) }",
            "a { color: rgba(12, 122, 231, 0.2) }",
            "a { color: rgba(51,170,51,20%) }",
            "a { color: hsl(4.71239rad, 60%, 70%) }",
            "a { color: hsl(.75turn, 60%, 70%) }",
            "a { color: hsla(270, 60%, 50%, .15) }",
            "a { color: hsla(270, 60%, 50%, 15%) }",
            "a { color: HSL(270, 60%, 70%) }",
            "a { color: RgBA(240, 0, 0, 50%) }",
            "a { color: hsla(var(--hue), var(--sat), var(--sat), var(--alpha)) }",
            "a {\n\tcolor: hsla(270, 60%, 50%\n\t\t, 15%)\n}",
            "a {\n\tcolor: hsla(\n\t\t270,\n\t\t60%,\n\t\t50%,\n\t\t15%\n\t)\n}",
            "a {\n\tcolor: hsla(\n\t\t270, /* comment */\n\t\t60%,\n\t\t50%,\n\t\t/* comment */ 15%\n\t)\n}",
        ];
        let fail = &[
            reject(
                "a { color: rgb(0 0 0) }",
                None,
                LEGACY_MESSAGE,
                (1, 12, 1, 22),
            ),
            reject(
                "a { color: rgb(0 0 0 0) }",
                None,
                LEGACY_MESSAGE,
                (1, 12, 1, 24),
            ),
            reject(
                "a { color: rgb(0 0 0 / 50%) }",
                None,
                LEGACY_MESSAGE,
                (1, 12, 1, 28),
            ),
            reject(
                "a {\n\tcolor: HSL(\n\t\tcalc(var(--hue) + 30)\n\t\t28% 50% / 0.2\n\t);\n}",
                None,
                LEGACY_MESSAGE,
                (2, 9, 5, 3),
            ),
            reject_warnings(
                "a {\n\tbackground-image: linear-gradient(\n\t\tto right,\n\t\trgb(30 75 115 / 1),\n\t\thsl(255 255 255)\n\t);\n}",
                None,
                vec![
                    (LEGACY_MESSAGE.to_string(), (4, 3, 4, 21)),
                    (LEGACY_MESSAGE.to_string(), (5, 3, 5, 19)),
                ],
            ),
        ];
        Tester::new(NAME, json!(["legacy"]), pass, fail).test();
    }

    #[test]
    fn stylelint_modern_scss() {
        let pass = &[
            "a { color: rgb(white, .5); }",
            "$a: rgb(0 0 0);",
            "$a: rgb(0 0 0 / 0);",
            "a { color: rgb($a $b $c / $d) }",
            "a { color: rgb($a, $b, $c, $d) }",
            "a { color: rgb($color-var, 50%); }",
            "a { color: rgba(color.mix(#000, #fff, 35%), 0.6); }",
            "a { color: rgba(#fff, 0.85) }",
            "a { color: rgba($a, $b, $c, $d) }",
            "a { color: rgb(color.$var, 0.1) }",
            "a { color: rgba(color.$var, 0.1) }",
        ];
        let fail = &[
            reject(
                "$a: rgb(0, 0, 0);",
                "$a: rgb(0 0 0);",
                MODERN_MESSAGE,
                (1, 5, 1, 17),
            )
            .with_edit_info(0, (9, 13, " 0")),
            reject(
                "$a: rgb(0, 0, 0, 0);",
                "$a: rgb(0 0 0 / 0);",
                MODERN_MESSAGE,
                (1, 5, 1, 20),
            )
            .with_edit_info(0, (9, 16, " 0 0 /")),
        ];
        Tester::new(NAME, json!(["modern"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn stylelint_modern_ignore_with_var_inside() {
        // Upstream cases have only 3 nodes, so they pass without the option too;
        // `ignore_with_var_inside_takes_a_string_or_an_array` checks the option itself.
        let pass = &[
            "a { color: rgba(var(--bar), 0.5); }",
            "a { color: rgba(VaR(--bar), 0.5); }",
        ];
        let fail = &[];
        Tester::new(
            NAME,
            json!(["modern", { "ignore": "with-var-inside" }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_legacy_ignore_with_var_inside() {
        let pass = &[
            "a { color: rgb(var(--foo) / 0.5); }",
            "a { color: rgb(VaR(--foo) / 0.5); }",
        ];
        let fail = &[];
        Tester::new(
            NAME,
            json!(["legacy", { "ignore": "with-var-inside" }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_legacy_scss() {
        let pass = &[
            "$a: rgb(0, 0, 0);",
            "$a: rgba(0, 0, 0, 0);",
            "a { color: rgba($a, $b, $c, $d) }",
            "a { color: rgb($a $b $c / $d) }",
            "a { color: rgb(color.$a color.$b color.$c / color.$d) }",
        ];
        let fail = &[reject(
            "$a: rgb(0 0 0 / 0);",
            None,
            LEGACY_MESSAGE,
            (1, 5, 1, 19),
        )];
        Tester::new(NAME, json!(["legacy"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn two_warnings_in_one_declaration_attach_edit_info_to_the_first_only() {
        // `fix.node` is the declaration, so `computeEditInfo` skips the second fix:
        // its node overlaps the range recorded for the first one.
        let pass = &["a { color: rgb(0 0 0) }"];
        let fail = &[reject_warnings(
            "a {\n\tbackground-image: linear-gradient(\n\t\tto right,\n\t\trgba(30, 75, 115, 1),\n\t\thsl(255, 255, 255)\n\t);\n}",
            "a {\n\tbackground-image: linear-gradient(\n\t\tto right,\n\t\trgb(30 75 115 / 1),\n\t\thsl(255 255 255)\n\t);\n}",
            vec![
                (MODERN_MESSAGE.to_string(), (4, 3, 4, 23)),
                (MODERN_MESSAGE.to_string(), (5, 3, 5, 21)),
            ],
        )
        .with_edit_info(0, (57, 71, "(30 75 115 /"))];
        Tester::new(NAME, json!(["modern"]), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn ignore_with_var_inside_takes_a_string_or_an_array() {
        let call = "a { color: rgba(var(--r), 0, 0, 0.5) }";
        let fail = &[reject(
            call,
            "a { color: rgb(var(--r) 0 0 / 0.5) }",
            MODERN_MESSAGE,
            (1, 12, 1, 37),
        )];
        Tester::new(NAME, json!(["modern"]), ["a { color: rgb(0 0 0) }"], fail)
            .with_fix(true)
            .test();
        for secondary in [
            json!({ "ignore": "with-var-inside" }),
            json!({ "ignore": ["with-var-inside"] }),
        ] {
            let pass = &[call];
            let fail = &[];
            Tester::new(NAME, json!(["modern", secondary]), pass, fail)
                .with_fix(true)
                .test();
        }

        let call = "a { color: rgb(var(--r) 0 0 / 0.5) }";
        let fail = &[reject(call, None, LEGACY_MESSAGE, (1, 12, 1, 35))];
        Tester::new(NAME, json!(["legacy"]), ["a { color: rgb(0, 0, 0) }"], fail).test();
        let pass = &[call];
        let fail = &[];
        Tester::new(
            NAME,
            json!(["legacy", { "ignore": ["with-var-inside"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn only_a_direct_var_argument_is_ignored() {
        let pass = &["a { color: rgba(var(--r), 0, 0, 0.5) }"];
        let fail = &[reject(
            "a { color: rgba(calc(var(--r) + 1), 0, 0, 0.5) }",
            "a { color: rgb(calc(var(--r) + 1) 0 0 / 0.5) }",
            MODERN_MESSAGE,
            (1, 12, 1, 47),
        )];
        Tester::new(
            NAME,
            json!(["modern", { "ignore": ["with-var-inside"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn whitespace_inside_the_parentheses_is_not_a_node() {
        let pass = &[
            "a { color: rgb( var(--x) ) }",
            "a { color: rgb(\n\tvar(--x)\n) }",
        ];
        let fail = &[];
        Tester::new(NAME, json!(["legacy"]), pass, fail).test();

        let pass = &["a { color: rgb( 0 0 0 ) }"];
        let fail = &[reject(
            "a { color: rgb( 0 , 0 , 0 ) }",
            "a { color: rgb( 0 0 0 ) }",
            MODERN_MESSAGE,
            (1, 12, 1, 28),
        )];
        Tester::new(NAME, json!(["modern"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn function_calls_outside_declarations_are_not_checked() {
        let pass = &[
            "@mixin m { @include foo(rgb(0, 0, 0)); }",
            "@function f() { @return rgb(0, 0, 0); }",
        ];
        let fail = &[];
        Tester::new(NAME, json!(["modern"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn namespaced_calls_are_not_color_functions() {
        let pass = &["a { color: color.rgb(0, 0, 0, 0.5); }"];
        let fail = &[];
        Tester::new(NAME, json!(["modern"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn non_ascii_text_does_not_shift_columns() {
        let pass = &[
            "/* 日本語 rgba(0, 0, 0, 0.5) */ a { color: rgb(0 0 0); }",
            "a { content: \"rgba(0, 0, 0, 0.5)\"; }",
            "a { color: custom-rgba(0, 0, 0, 0.5); }",
        ];
        let fail = &[reject(
            "/* Кириллица */ a { color: rgba(var(--цвет-r), var(--цвет-g), var(--цвет-b), 0.5); }",
            "/* Кириллица */ a { color: rgb(var(--цвет-r) var(--цвет-g) var(--цвет-b) / 0.5); }",
            MODERN_MESSAGE,
            (1, 28, 1, 82),
        )];
        Tester::new(NAME, json!(["modern"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn an_escaped_non_ascii_character_in_a_word_does_not_break_the_scan() {
        let pass = &["a { color: rgb(0\\é 0 0) }"];
        let fail = &[reject(
            "a { color: rgb(0\\é, 0, 0) }",
            "a { color: rgb(0\\é 0 0) }",
            MODERN_MESSAGE,
            (1, 12, 1, 26),
        )];
        Tester::new(NAME, json!(["modern"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_line_comments_between_arguments_are_skipped() {
        // Pending Compare (P7): Stylelint's value parser sees `//` as two slashes,
        // which makes the call "likely modern" and therefore not reported.
        let pass = &[
            "a {\n  color: rgb(\n    0 // red\n    0 // green\n    0 // blue\n  );\n}",
            "a { color: rgba(#{$r}, #{$g}, #{$b}, 0.5); }",
        ];
        let fail = &[reject(
            "a {\n  color: rgba(\n    0, // red\n    0, // green\n    0, // blue\n    0.5\n  );\n}",
            "a {\n  color: rgb(\n    0 // red\n    0 // green\n    0 / // blue\n    0.5\n  );\n}",
            MODERN_MESSAGE,
            (2, 10, 7, 4),
        )];
        Tester::new(NAME, json!(["modern"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn only_modern_and_legacy_enable_the_rule() {
        let mode = |primary: Value| {
            ColorFunctionNotation::from_configuration(Some(&primary), None).map(|r| r.mode)
        };
        assert_eq!(mode(json!("modern")), Some(Mode::Modern));
        assert_eq!(mode(json!("legacy")), Some(Mode::Legacy));
        assert_eq!(mode(json!("always")), None);
        assert_eq!(mode(json!(true)), None);
        assert!(ColorFunctionNotation::from_configuration(None, None).is_none());
    }
}
