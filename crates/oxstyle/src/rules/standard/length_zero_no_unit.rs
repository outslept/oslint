//! Disallows units for zero lengths (`length-zero-no-unit`).
//!

//!
//! # Checked Constructs
//! 1. **Declarations**: Inspects dimension tokens in standard CSS declaration
//!    values (`isStandardSyntaxDeclaration`).
//! 2. **At-rule preludes**: Inspects dimension tokens in standard CSS at-rule
//!    preludes (`isStandardSyntaxAtRule`), such as `@media (min-width: 0px)`.
//! 3. **Ignored constructs**:
//!    - Non-length units (`%`, `s`, `ms`, `deg`, `grad`, `rad`, `turn`, `dpi`,
//!      `dpcm`, `dppx`, `fr`, etc.).
//!    - CSS math functions (`calc()`, `calc-size()`, `min()`, `max()`,
//!      `clamp()`, `round()`, `mod()`, `rem()`, `abs()`, `sign()`, `sin()`,
//!      `cos()`, `tan()`, `asin()`, `acos()`, `atan()`, `atan2()`, `pow()`,
//!      `sqrt()`, `hypot()`, `log()`, `exp()`).
//!    - `line-height` and `flex` properties, as well as the `/ <line-height>`
//!      component of the `font` shorthand.
//!    - Preprocessor variables (`$var`, `@var`) and Less detached rulesets.

use crate::{
    context::LintContext,
    diagnostic::Fix,
    utils::{
        OptionMatcher, ValueTokenKind, at_rule_prelude_span, declaration_value_span,
        options_matches, parse_option_matchers, secondary_has_flag, tokenize_value,
    },
};
use oxc_css_parser::{
    Span,
    ast::{AtRule, Declaration, InterpolableIdent, Stylesheet},
};
use serde_json::{Map, Value};

crate::define_oxstyle_rule! {
    /// Disallow length units on zero values in declarations and at-rule preludes.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/length-zero-no-unit>
    ///
    /// ### What it does
    ///
    /// Enable with `true`. Set `ignore` to `"custom-properties"` or include it
    /// in the array to skip custom property declarations. `ignoreFunctions`
    /// and `ignorePreludeOfAtRules` accept a string or array of literal names
    /// and `/regex/` patterns. Function names are lowercased before matching;
    /// omit `@` from at-rule names.
    /// Non-length units, CSS math functions such as `calc()`, `flex`,
    /// `line-height`, and the line-height component of `font` are exempt.
    /// Declarations in Less detached rulesets are also skipped.
    ///
    /// Example: `a { margin: 0px; }` is fixed to `a { margin: 0; }`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention, as `0` means the same in every unit.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { top: 0px }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { top: 0 } /* no unit */
    /// ```
    "length-zero-no-unit", style, fix = fix, short_description = "Disallow units for zero lengths";
    #[derive(Default, Debug, Clone)]
    pub struct LengthZeroNoUnit {
        /// Whether `ignore: ["custom-properties"]` is enabled.
        ignore_custom_properties: bool,
        /// Function name matchers from `ignoreFunctions`.
        ignore_functions: Vec<OptionMatcher>,
        /// At-rule name matchers from `ignorePreludeOfAtRules`.
        ignore_at_rules: Vec<OptionMatcher>,
    }
}

/// Diagnostic message reported when a zero length has a unit.
const REJECTED_MESSAGE: &str = "Disallowed unit";

/// Recognized CSS length units from Stylelint's `lengthUnits` reference.
const LENGTH_UNITS: &[&str] = &[
    // Font-relative lengths
    "cap", "ch", "em", "ex", "ic", "lh", "rcap", "rch", "rem", "rex", "ric", "rlh",
    // Viewport-percentage lengths
    "dvb", "dvh", "dvi", "dvmax", "dvmin", "dvw", "lvb", "lvh", "lvi", "lvmax", "lvmin", "lvw",
    "svb", "svh", "svi", "svmax", "svmin", "svw", "vb", "vh", "vi", "vmax", "vmin", "vw", "vm",
    // Container query lengths
    "cqb", "cqh", "cqi", "cqmax", "cqmin", "cqw", // Absolute lengths
    "cm", "mm", "q", "in", "pc", "pt", "px", "mozmm",
];

/// Returns `true` if `name` (lowercased) is a CSS math function.
#[inline]
#[must_use]
fn is_math_function(name: &str) -> bool {
    matches!(
        name,
        "calc"
            | "calc-size"
            | "min"
            | "max"
            | "clamp"
            | "round"
            | "mod"
            | "rem"
            | "abs"
            | "sign"
            | "sin"
            | "cos"
            | "tan"
            | "asin"
            | "acos"
            | "atan"
            | "atan2"
            | "pow"
            | "sqrt"
            | "hypot"
            | "log"
            | "exp"
    )
}

impl LengthZeroNoUnit {
    /// Constructs the rule from optional secondary configuration options.
    #[must_use]
    pub fn from_config(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore_custom_properties: secondary_has_flag(secondary, "ignore", "custom-properties"),
            ignore_functions: parse_option_matchers(secondary, "ignoreFunctions"),
            ignore_at_rules: parse_option_matchers(secondary, "ignorePreludeOfAtRules"),
        }
    }

    /// Scans `span` for zero-valued length dimensions and reports any disallowed units.
    ///
    /// `node` is the span of the declaration or at-rule that owns `span` (the declaration
    /// text in the raw fallback). Every fix names it as its node, like Stylelint's
    /// `fix.node`, so edit info is dropped per owner instead of per warning.
    fn check_span(&self, span: Span, is_font: bool, node: Span, ctx: &mut LintContext<'_>) {
        let mut ignored_functions = Vec::new();
        let mut skip_font_line_height = false;
        for tok in tokenize_value(ctx.source, span) {
            match tok.kind {
                ValueTokenKind::Function => {
                    let raw_name = tok.raw[..tok.raw.len() - 1].trim_start_matches(['$', '@']);
                    let lower_name = raw_name.to_ascii_lowercase();
                    ignored_functions.push(
                        ignored_functions.last().copied().unwrap_or(false)
                            || is_math_function(&lower_name)
                            || options_matches(&self.ignore_functions, raw_name)
                            || options_matches(&self.ignore_functions, &lower_name),
                    );
                    continue;
                }
                ValueTokenKind::Other if tok.raw == "(" => {
                    ignored_functions.push(ignored_functions.last().copied().unwrap_or(false));
                    continue;
                }
                ValueTokenKind::CloseParen => {
                    ignored_functions.pop();
                    continue;
                }
                ValueTokenKind::Slash if is_font => {
                    skip_font_line_height = true;
                    continue;
                }
                _ => {}
            }
            if skip_font_line_height {
                skip_font_line_height = false;
                if matches!(tok.kind, ValueTokenKind::Dimension { .. }) {
                    continue;
                }
            }
            if ignored_functions.last().copied().unwrap_or(false) {
                continue;
            }
            if let ValueTokenKind::Dimension { num_len } = tok.kind {
                let num_str = &tok.raw[..num_len];
                let unit_str = &tok.raw[num_len..];
                if !LENGTH_UNITS
                    .iter()
                    .any(|u| u.eq_ignore_ascii_case(unit_str))
                {
                    continue;
                }
                if num_str.parse::<f64>().is_ok_and(|value| value == 0.0) {
                    let unit_span = Span {
                        start: tok.span.start + num_len as u32,
                        end: tok.span.end,
                    };
                    let fix = if let Some(stripped) = num_str.strip_prefix('.') {
                        Fix::single(tok.span, stripped)
                    } else {
                        Fix::single(unit_span, "")
                    };
                    ctx.report_with_fix(
                        Self::NAME,
                        unit_span,
                        REJECTED_MESSAGE,
                        fix.with_node(node),
                    );
                }
            }
        }
    }

    /// Fallback scanner for declarations when the stylesheet fails full CSS parsing.
    fn check_raw_declarations(&self, ctx: &mut LintContext<'_>) {
        let src = ctx.source;
        let bytes = src.as_bytes();
        let len = bytes.len();
        let mut seg_start = 0usize;
        let mut i = 0usize;
        while i <= len {
            let is_delim = if i == len {
                true
            } else {
                match bytes[i] {
                    b'"' | b'\'' => {
                        let q = bytes[i];
                        i += 1;
                        while i < len {
                            if bytes[i] == b'\\' {
                                i += 2;
                            } else if bytes[i] == q {
                                break;
                            } else {
                                i += 1;
                            }
                        }
                        false
                    }
                    b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                        i += 2;
                        while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                            i += 1;
                        }
                        i += 1;
                        false
                    }
                    b'{' | b'}' | b';' => true,
                    _ => false,
                }
            };
            if is_delim {
                let seg = &src[seg_start..i];
                let trimmed = seg.trim_start();
                if !trimmed.is_empty()
                    && !trimmed.starts_with('@')
                    && let Some(colon_rel) = trimmed.find(':')
                {
                    let prop = trimmed[..colon_rel].trim();
                    if !prop.is_empty()
                        && !prop.starts_with(['$', '@'])
                        && !(prop.starts_with("--") && self.ignore_custom_properties)
                        && !prop.eq_ignore_ascii_case("line-height")
                        && !prop.eq_ignore_ascii_case("flex")
                    {
                        let trim_offset = seg.len() - trimmed.len();
                        let ident_end = (seg_start + trim_offset + colon_rel) as u32;
                        if let Some(val_span) =
                            declaration_value_span(src, ident_end, i as u32, None)
                        {
                            let node = Span {
                                start: (seg_start + trim_offset) as u32,
                                end: i as u32,
                            };
                            let is_font = prop.eq_ignore_ascii_case("font");
                            self.check_span(val_span, is_font, node, ctx);
                        }
                    }
                }
                seg_start = i + 1;
            }
            i += 1;
        }
    }
}

impl crate::rules::CssRule for LengthZeroNoUnit {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(LengthZeroNoUnit::from_config(secondary_map))
    }
    fn run_once<'a>(&self, ctx: &mut crate::lint::context::LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
    }

    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        match node.kind() {
            crate::lint::semantic::AstKind::Declaration(decl) => {
                self.check_declaration(decl, node, ctx)
            }
            crate::lint::semantic::AstKind::AtRule(at_rule) => self.check_at_rule(at_rule, ctx),
            _ => {}
        }
    }
}

crate::impl_rule_runner!(LengthZeroNoUnit, both = [Declaration, AtRule]);

impl LengthZeroNoUnit {
    fn check_declaration<'a>(
        &self,
        decl: &'a Declaration<'a>,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if node.flags().in_less_detached() {
            return;
        }
        let InterpolableIdent::Literal(ident) = &decl.name else {
            return;
        };
        let prop: &str = ident.name;
        if prop.starts_with(['$', '@'])
            || (ident.span.start > 0
                && matches!(
                    ctx.source.as_bytes()[(ident.span.start - 1) as usize],
                    b'$' | b'@'
                ))
            || (prop.starts_with("--") && self.ignore_custom_properties)
            || prop.eq_ignore_ascii_case("line-height")
            || prop.eq_ignore_ascii_case("flex")
        {
            return;
        }
        let imp_start = decl.important.as_ref().map(|i| i.span.start);
        let Some(val_span) =
            declaration_value_span(ctx.source, ident.span.end, decl.span.end, imp_start)
        else {
            return;
        };
        self.check_span(val_span, prop.eq_ignore_ascii_case("font"), decl.span, ctx);
    }

    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        let after_name = ctx
            .source
            .as_bytes()
            .get(at_rule.name.span.end as usize)
            .copied();
        if matches!(after_name, Some(b':' | b'(')) {
            return;
        }
        if options_matches(&self.ignore_at_rules, at_rule.name.name) {
            return;
        }
        if let Some(span) = at_rule_prelude_span(ctx.source, at_rule) {
            self.check_span(span, false, at_rule.span, ctx);
        }
    }

    fn check_stylesheet<'a>(&self, ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        if ast.statements.is_empty() && !ctx.source.trim().is_empty() {
            self.check_raw_declarations(ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::REJECTED_MESSAGE;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = "length-zero-no-unit";

    #[test]
    fn stylelint_default_config() {
        let pass = [
            "a { top: 0; }",
            "a { padding: calc(0px +\n 0px); }",
            "a { padding: cAlc(0px + 0px); }",
            "a { padding: calc(); }",
            "a { padding: calc(1in + 0in * 2)) 0 calc(0px) 0 }",
            "a { padding: abs(0px) acos(0px) asin(0px) atan(0px) atan2(0px) calc(0px) clamp(0px) cos(0px) exp(0px) hypot(0px) log(0px) max(0px) min(0px) mod(0px) pow(0px) rem(0px) round(0px) sign(0px) sin(0px) sqrt(0px) tan(0px) }",
            "padding: calc(var(--foo, 0px) + 10px) 0",
            "padding: max(10px, var(--foo, 0px)) 0",
            "a { right: max(100vw, 0rem)); }",
            "a { right: calc(max(100vw, 0rem))); }",
            "a { right: min(100vw, 0rem)); }",
            "a { right: calc(min(100vw, 0rem))); }",
            "a { right: clamp(50rem, 50vw, 0rem))); }",
            "a { right: calc(clamp(50rem, 50vw, 0rem)))); }",
            "a { padding: 0 /* 0px */; }",
            "a { top: 10px; }",
            "a { top: 100.00px; }",
            "a { top: 100.010px; }",
            "a { top: 0.10em; }",
            "a { top: .1em; }",
            "a { top: 0.01em; }",
            "a { padding: 1px 0 2px 3px; }",
            "a { padding: 1px 1px 2px 0; }",
            "a { color: pink; }",
            "a { color: #0ac0ac; }",
            "a::before { content: \"0px 0em 0cm\"; }",
            "a { color: color(rgb(0,0,0) lightness(50%)); }",
            "a { color: color(rgb(0,0,0) lightness(0%)); }",
            "a { transition-delay: 0s; }",
            "@media (min-width: 0)",
            "a { transform: translate(0); }",
            "a { transition-duration: 0s; }",
            "a { transition-duration: 0ms; }",
            "a { transition: top 0s; }",
            "a { transition: top 0ms; }",
            "a { margin: 0%; }",
            "@media print and (min-resolution: 0dpi) { }",
            "@media print and (min-resolution: 0dPi) { }",
            "@media print and (min-resolution: 0DPI) { }",
            "@media print and (min-resolution: 0dpcm) { }",
            "@media print and (min-resolution: 0dppx) { }",
            "a { background: linear-gradient(0deg, rgba(7, 29, 73, 0.12) 0%, rgba(7, 29, 73, 0) 80%) #fff; }",
            "a { background: linear-gradient(0grad, rgba(7, 29, 73, 0.12) 0%, rgba(7, 29, 73, 0) 80%) #fff; }",
            "a { background: linear-gradient(0turn, rgba(7, 29, 73, 0.12) 0%, rgba(7, 29, 73, 0) 80%) #fff; }",
            "a { background: linear-gradient(0rad, rgba(7, 29, 73, 0.12) 0%, rgba(7, 29, 73, 0) 80%) #fff; }",
            "a { margin:0; }",
            "a { margin:\n0; }",
            "a { margin:\r\n0; }",
            "a { margin:\t0; }",
            "a { margin :0; }",
            "a { margin : 0; }",
            "a { line-height : 0px; }",
            "a { lIne-hEight: 0px; }",
            "a { flex: 0px; }",
            "a { Flex: 0px; }",
            "a { grid-auto-columns: 0fr; }",
            "a { grid-Auto-cOlUmns: 0fr; }",
            "a { grid-template-columns: repeat(10, 0fr); }",
            "a { Grid-TEMplate-cOlumns : repeat( 10, 0fr ); }",
            "a { grid-template-rows: 0fr 1fr; }",
            "a { grId-tEMplate-Rows:0fr  1fr; }",
            "a { font: normal normal 400 16px/0px cursive; }",
            "a { font: normal normal 400 16px/0 cursive; }",
            "a { font: normal normal 400 0 / 0px cursive; }",
            "a { font: normal normal 400 16px / 0px cursive; }",
            "a { font: normal normal 400 16px/ 0px cursive; }",
            "a { font: normal normal 400 16px /0px cursive; }",
            "a { font: var(--foo, normal normal 400 16px/0px cursive); }",
            "a { font: normal normal 400 1.2em cursive; }",
        ];

        let fail = [
            reject(
                "a { top: 0px; }",
                "a { top: 0; }",
                REJECTED_MESSAGE,
                (1, 11, 1, 13),
            )
            .with_edit_info(0, (10, 12, "")),
            reject(
                "a { top: 0px /* comment */; }",
                "a { top: 0 /* comment */; }",
                REJECTED_MESSAGE,
                (1, 11, 1, 13),
            )
            .with_edit_info(0, (10, 12, "")),
            reject(
                "a { tOp: 0px; }",
                "a { tOp: 0; }",
                REJECTED_MESSAGE,
                (1, 11, 1, 13),
            )
            .with_edit_info(0, (10, 12, "")),
            reject(
                "a { TOP: 0px; }",
                "a { TOP: 0; }",
                REJECTED_MESSAGE,
                (1, 11, 1, 13),
            )
            .with_edit_info(0, (10, 12, "")),
            reject(
                "a { top: 0pX; }",
                "a { top: 0; }",
                REJECTED_MESSAGE,
                (1, 11, 1, 13),
            )
            .with_edit_info(0, (10, 12, "")),
            reject(
                "a { top: 0PX; }",
                "a { top: 0; }",
                REJECTED_MESSAGE,
                (1, 11, 1, 13),
            )
            .with_edit_info(0, (10, 12, "")),
            reject(
                "a { top: 0.000px; }",
                "a { top: 0.000; }",
                REJECTED_MESSAGE,
                (1, 15, 1, 17),
            )
            .with_edit_info(0, (14, 16, "")),
            reject(
                "a { padding: 0px 1px 2px 3px; }",
                "a { padding: 0 1px 2px 3px; }",
                REJECTED_MESSAGE,
                (1, 15, 1, 17),
            )
            .with_edit_info(0, (14, 16, "")),
            reject(
                "a { padding: 1px 0vmax 2px 3px; }",
                "a { padding: 1px 0 2px 3px; }",
                REJECTED_MESSAGE,
                (1, 19, 1, 23),
            )
            .with_edit_info(0, (18, 22, "")),
            reject(
                "a { padding: 1px 2px 0rem 3px; }",
                "a { padding: 1px 2px 0 3px; }",
                REJECTED_MESSAGE,
                (1, 23, 1, 26),
            )
            .with_edit_info(0, (22, 25, "")),
            reject(
                "a { padding: 1px 2px 3px 0em; }",
                "a { padding: 1px 2px 3px 0; }",
                REJECTED_MESSAGE,
                (1, 27, 1, 29),
            )
            .with_edit_info(0, (26, 28, "")),
            reject(
                "padding: calc(var(--foo, 0in) + 10px) 0px;",
                "padding: calc(var(--foo, 0in) + 10px) 0;",
                REJECTED_MESSAGE,
                (1, 40, 1, 42),
            )
            .with_edit_info(0, (39, 41, "")),
            reject(
                "padding: min(1vw, 0in) max(1vw, 0px) clamp(0em, 1vw, 10px) 0px;",
                "padding: min(1vw, 0in) max(1vw, 0px) clamp(0em, 1vw, 10px) 0;",
                REJECTED_MESSAGE,
                (1, 61, 1, 63),
            )
            .with_edit_info(0, (60, 62, "")),
            reject(
                "@media (min-width: 0px) {}",
                "@media (min-width: 0) {}",
                REJECTED_MESSAGE,
                (1, 21, 1, 23),
            )
            .with_edit_info(0, (20, 22, "")),
            reject(
                "@media (min-width: 0px /* comment */) {}",
                "@media (min-width: 0 /* comment */) {}",
                REJECTED_MESSAGE,
                (1, 21, 1, 23),
            )
            .with_edit_info(0, (20, 22, "")),
            reject(
                "@media screen and (min-width: 0px) {}",
                "@media screen and (min-width: 0) {}",
                REJECTED_MESSAGE,
                (1, 32, 1, 34),
            )
            .with_edit_info(0, (31, 33, "")),
            reject(
                "a { transform: translate(0px); }",
                "a { transform: translate(0); }",
                REJECTED_MESSAGE,
                (1, 27, 1, 29),
            )
            .with_edit_info(0, (26, 28, "")),
            reject(
                "a { margin: 0q; }",
                "a { margin: 0; }",
                REJECTED_MESSAGE,
                (1, 14, 1, 15),
            )
            .with_edit_info(0, (13, 14, "")),
            reject(
                "a { margin:0px; }",
                "a { margin:0; }",
                REJECTED_MESSAGE,
                (1, 13, 1, 15),
            )
            .with_edit_info(0, (12, 14, "")),
            reject(
                "a { margin:\n0px; }",
                "a { margin:\n0; }",
                REJECTED_MESSAGE,
                (2, 2, 2, 4),
            )
            .with_edit_info(0, (13, 15, "")),
            reject(
                "a { margin:\r\n0px; }",
                "a { margin:\r\n0; }",
                REJECTED_MESSAGE,
                (2, 2, 2, 4),
            )
            .with_edit_info(0, (14, 16, "")),
            reject(
                "a { margin:\t0px; }",
                "a { margin:\t0; }",
                REJECTED_MESSAGE,
                (1, 14, 1, 16),
            )
            .with_edit_info(0, (13, 15, "")),
            reject(
                "a { margin :0px; }",
                "a { margin :0; }",
                REJECTED_MESSAGE,
                (1, 14, 1, 16),
            )
            .with_edit_info(0, (13, 15, "")),
            reject(
                "a { margin : 0px; }",
                "a { margin : 0; }",
                REJECTED_MESSAGE,
                (1, 15, 1, 17),
            )
            .with_edit_info(0, (14, 16, "")),
            reject(
                "a { --x: 0px; }",
                "a { --x: 0; }",
                REJECTED_MESSAGE,
                (1, 11, 1, 13),
            )
            .with_edit_info(0, (10, 12, "")),
            reject(
                "a { grid-template-columns: 0px 0fr 1fr };",
                "a { grid-template-columns: 0 0fr 1fr };",
                REJECTED_MESSAGE,
                (1, 29, 1, 31),
            )
            .with_edit_info(0, (28, 30, "")),
            reject(
                "a { grid-template-colUMns: 0px  0fr 1fr };",
                "a { grid-template-colUMns: 0  0fr 1fr };",
                REJECTED_MESSAGE,
                (1, 29, 1, 31),
            )
            .with_edit_info(0, (28, 30, "")),
            reject(
                "a { grid-template-rows: 40px 4fr 0px; };",
                "a { grid-template-rows: 40px 4fr 0; };",
                REJECTED_MESSAGE,
                (1, 35, 1, 37),
            )
            .with_edit_info(0, (34, 36, "")),
            reject(
                "a { grid-auto-columns: 0px };",
                "a { grid-auto-columns: 0 };",
                REJECTED_MESSAGE,
                (1, 25, 1, 27),
            )
            .with_edit_info(0, (24, 26, "")),
            reject(
                "a { grid-template-columns: repeat(2, 50px 0px) 100px; };",
                "a { grid-template-columns: repeat(2, 50px 0) 100px; };",
                REJECTED_MESSAGE,
                (1, 44, 1, 46),
            )
            .with_edit_info(0, (43, 45, "")),
            reject(
                "a { font: normal normal 400 0px / 0px cursive; }",
                "a { font: normal normal 400 0 / 0px cursive; }",
                REJECTED_MESSAGE,
                (1, 30, 1, 32),
            )
            .with_edit_info(0, (29, 31, "")),
            reject(
                "a { font: normal normal 400 0px /0px cursive; }",
                "a { font: normal normal 400 0 /0px cursive; }",
                REJECTED_MESSAGE,
                (1, 30, 1, 32),
            )
            .with_edit_info(0, (29, 31, "")),
            reject(
                "a { font: normal normal 400 0px/0px cursive; }",
                "a { font: normal normal 400 0/0px cursive; }",
                REJECTED_MESSAGE,
                (1, 30, 1, 32),
            )
            .with_edit_info(0, (29, 31, "")),
            reject(
                "a { font: normal normal 400 0px/ 0px cursive; }",
                "a { font: normal normal 400 0/ 0px cursive; }",
                REJECTED_MESSAGE,
                (1, 30, 1, 32),
            )
            .with_edit_info(0, (29, 31, "")),
            reject(
                "a { margin: var(--foo, 0px); }",
                "a { margin: var(--foo, 0); }",
                REJECTED_MESSAGE,
                (1, 25, 1, 27),
            )
            .with_edit_info(0, (24, 26, "")),
            reject(
                "a { right: .0rem; }",
                "a { right: 0; }",
                REJECTED_MESSAGE,
                (1, 14, 1, 17),
            )
            .with_edit_info(0, (11, 16, "0")),
            reject_warnings(
                "a {\n\tbox-shadow: -0.25rem 0rem 0rem rgba(0, 0, 0, 0), /* comment */\n\t\tinset -0.25rem 0rem 0rem rgba(0, 0, 0, 0); /* comment */\n}",
                "a {\n\tbox-shadow: -0.25rem 0 0 rgba(0, 0, 0, 0), /* comment */\n\t\tinset -0.25rem 0 0 rgba(0, 0, 0, 0); /* comment */\n}",
                vec![
                    (REJECTED_MESSAGE.to_string(), (2, 24, 2, 27)),
                    (REJECTED_MESSAGE.to_string(), (2, 29, 2, 32)),
                    (REJECTED_MESSAGE.to_string(), (3, 19, 3, 22)),
                    (REJECTED_MESSAGE.to_string(), (3, 24, 3, 27)),
                ],
            )
            .with_edit_info(0, (27, 30, "")),
        ];

        Tester::new(RULE_NAME, json!(true), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_ignore_functions() {
        let pass = ["a { top: var(--foo, 0px); }", "a { top: --bar(0px); }"];
        let fail = [reject(
            "a { margin: var(--foo, 0px) 0px --bar(0px); }",
            "a { margin: var(--foo, 0px) 0 --bar(0px); }",
            REJECTED_MESSAGE,
            (1, 30, 1, 32),
        )
        .with_edit_info(0, (29, 31, ""))];

        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreFunctions": ["var", "/^--/"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_scss() {
        let pass = ["a { $padding-top-base-offset: 5px; $padding-top-extra-offset: 0px; }"];
        let fail = [reject(
            "@include border-left-radius($input-top-left-radius: 0px);",
            "@include border-left-radius($input-top-left-radius: 0);",
            REJECTED_MESSAGE,
            (1, 54, 1, 56),
        )
        .with_edit_info(0, (53, 55, ""))];

        Tester::new(RULE_NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_ignore_custom_properties() {
        let pass = ["a { --x: 0px; }"];

        Tester::new(
            RULE_NAME,
            json!([true, { "ignore": ["custom-properties"] }]),
            pass,
            [],
        )
        .test();
    }

    #[test]
    fn stylelint_less() {
        let pass = [
            "@variable: 0px;",
            "@detached-ruleset: { line-height: 0px; };",
            "@detached-ruleset: { font: normal normal 400 0/0px cursive; };",
            "@detached-ruleset: { font-size: 0px; };",
            "@detached-ruleset: { grid-template-columns: 0fr; font-size: 0px; line-height: 0px; };",
            "@detached-ruleset: { font: normal normal 400 0px/0px cursive; };",
        ];

        Tester::new(RULE_NAME, json!(true), pass, [])
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_ignore_prelude_of_at_rules() {
        let pass = ["@media (height > 0px) {}", "@media (min-width: 0px) {}"];

        Tester::new(
            RULE_NAME,
            json!([true, { "ignorePreludeOfAtRules": ["media"] }]),
            pass,
            [],
        )
        .test();

        let scss_pass = [
            "@mixin foo($x: 0px) { width: $x; }",
            "@mixing bar($x: 0px) { height: $x; }",
        ];
        let scss_fail = [reject(
            "@function foo($x: 0px) { @return $x; }",
            "@function foo($x: 0) { @return $x; }",
            REJECTED_MESSAGE,
            (1, 20, 1, 22),
        )];

        Tester::new(
            RULE_NAME,
            json!([true, { "ignorePreludeOfAtRules": ["/^mix/"] }]),
            scss_pass,
            scss_fail,
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn extra_edge_cases_and_regressions() {
        let pass = [
            // Nested non-function parentheses inside calc() must stay ignored
            "a { padding: calc((1in + 0in) + 0px); }",
            "a { padding: calc(((0px)) + 1rem); }",
        ];
        let fail = [
            // Newly supported font-relative and vendor length units (rcap, rex, mozmm)
            reject(
                "a { top: 0rcap; }",
                "a { top: 0; }",
                REJECTED_MESSAGE,
                (1, 11, 1, 15),
            )
            .with_edit_info(0, (10, 14, "")),
            reject(
                "a { top: 0mozmm; }",
                "a { top: 0; }",
                REJECTED_MESSAGE,
                (1, 11, 1, 16),
            )
            .with_edit_info(0, (10, 15, "")),
            reject(
                "a { top: /* кириллица 🚀 */ 0px; }",
                "a { top: /* кириллица 🚀 */ 0; }",
                REJECTED_MESSAGE,
                (1, 29, 1, 31),
            )
            .with_edit_info(0, (40, 42, "")),
        ];

        Tester::new(RULE_NAME, json!(true), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn a_value_with_more_zero_lengths_than_fix_passes_is_fully_fixed() {
        // Every warning carries its own fix, as in Stylelint, so the pass limit of the
        // fix loop must not leave any zero length behind.
        let fail = [reject_warnings(
            "a { padding: 0px 0px 0px 0px 0px 0px 0px 0px 0px 0px 0px; }",
            "a { padding: 0 0 0 0 0 0 0 0 0 0 0; }",
            vec![
                (REJECTED_MESSAGE.to_string(), (1, 15, 1, 17)),
                (REJECTED_MESSAGE.to_string(), (1, 19, 1, 21)),
                (REJECTED_MESSAGE.to_string(), (1, 23, 1, 25)),
                (REJECTED_MESSAGE.to_string(), (1, 27, 1, 29)),
                (REJECTED_MESSAGE.to_string(), (1, 31, 1, 33)),
                (REJECTED_MESSAGE.to_string(), (1, 35, 1, 37)),
                (REJECTED_MESSAGE.to_string(), (1, 39, 1, 41)),
                (REJECTED_MESSAGE.to_string(), (1, 43, 1, 45)),
                (REJECTED_MESSAGE.to_string(), (1, 47, 1, 49)),
                (REJECTED_MESSAGE.to_string(), (1, 51, 1, 53)),
                (REJECTED_MESSAGE.to_string(), (1, 55, 1, 57)),
            ],
        )
        .with_edit_info(0, (14, 16, ""))];

        Tester::new(RULE_NAME, json!(true), [], fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn a_stray_closing_paren_skips_the_autofix_differs_from_stylelint() {
        // Stylelint (postcss) accepts the stray `)` and fixes both zeros to
        // `a { padding: calc(1in + 0in * 2)) 0 calc(0px) 0; }`. The parser rejects the
        // input (`KNOWN_PARSE_FAILURES`), so the warnings come from the raw-text fallback
        // and the autofix is skipped (D10). Edit info follows Stylelint: only the first
        // warning keeps it, because both fixes name the same declaration as their node.
        let fail = [reject_warnings(
            "a { padding: calc(1in + 0in * 2)) 0in calc(0px) 0px; }",
            None,
            vec![
                (REJECTED_MESSAGE.to_string(), (1, 36, 1, 38)),
                (REJECTED_MESSAGE.to_string(), (1, 50, 1, 52)),
            ],
        )
        .with_edit_info(0, (35, 37, ""))];

        Tester::new(RULE_NAME, json!(true), [], fail)
            .with_fix(true)
            .test();
    }
}
