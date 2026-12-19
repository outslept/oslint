//! Disallows interpolation inside calculation functions (`scss/function-calculation-no-interpolation`).

use serde_json::Value;

use super::common::{function_calls, tree};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow interpolation in `calc()`, `clamp()`, `min()` and `max()`.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/function-calculation-no-interpolation/README.md>
    ///
    /// ### What it does
    ///
    /// Reports interpolation inside `calc()`, `clamp()`, `min()`, and `max()`. Since Sass added
    /// first-class [`calc()`](https://sass-lang.com/documentation/values/calculations/)
    /// support, these functions accept variables and function calls directly, without
    /// interpolation.
    ///
    /// ### Why is this bad?
    ///
    /// Modern Sass calculation functions accept variables directly, so interpolation is
    /// unnecessary and turns values into strings.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// $c: 1;
    /// .a { .b: calc(#{$c + 1}); }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// .a { .b: calc(1 + 1); }
    /// ```
    "scss/function-calculation-no-interpolation", correctness;
    #[derive(Debug, Clone)]
    pub struct ScssFunctionCalculationNoInterpolation;
}

impl CssRule for ScssFunctionCalculationNoInterpolation {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(decl) = tree.nodes[id].decl() else {
                continue;
            };
            if decl.prop.starts_with("--") {
                continue;
            }
            for call in function_calls(source, decl.value_span) {
                if !matches!(call.name, "calc" | "max" | "min" | "clamp") {
                    continue;
                }
                let Some(inner) =
                    source.get(call.open_paren as usize + 1..call.close_paren as usize)
                else {
                    continue;
                };
                if let Some((start, end)) = direct_interpolation_word(inner) {
                    let absolute = call.open_paren + 1;
                    ctx.report(
                        Self::NAME,
                        oxc_css_parser::Span {
                            start: absolute + start as u32,
                            end: absolute + end as u32,
                        },
                        format!("Unexpected interpolation in \"{}\"", call.name),
                    );
                }
            }
        }
    }
}

/// Finds the first direct ``postcss-value-parser`` word node inside a function's
/// arguments whose text matches Stylelint's interpolation prefilter (`#\{...` or
/// containing `}`). Nested functions are not descended into.
fn direct_interpolation_word(inner: &str) -> Option<(usize, usize)> {
    let bytes = inner.as_bytes();
    let mut i = 0usize;
    let mut quote: Option<u8> = None;
    let mut depth = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i = (i + 2).min(bytes.len());
            } else {
                if b == q {
                    quote = None;
                }
                i += 1;
            }
            continue;
        }
        match b {
            b'"' | b'\'' => {
                quote = Some(b);
                i += 1;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = inner[i + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |offset| i + 2 + offset + 2);
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b if b.is_ascii_whitespace() || matches!(b, b',' | b'/' | b':') => i += 1,
            _ => {
                let start = i;
                while i < bytes.len()
                    && !bytes[i].is_ascii_whitespace()
                    && !matches!(bytes[i], b',' | b'/' | b':' | b'(' | b')' | b'"' | b'\'')
                {
                    i += 1;
                }
                if i < bytes.len() && bytes[i] == b'(' {
                    // A function node: skip its whole argument list.
                    let mut nested = 1usize;
                    i += 1;
                    while i < bytes.len() && nested > 0 {
                        match bytes[i] {
                            b'"' | b'\'' => {
                                let q = bytes[i];
                                i += 1;
                                while i < bytes.len() {
                                    if bytes[i] == b'\\' {
                                        i = (i + 2).min(bytes.len());
                                    } else if bytes[i] == q {
                                        i += 1;
                                        break;
                                    } else {
                                        i += 1;
                                    }
                                }
                            }
                            b'(' => {
                                nested += 1;
                                i += 1;
                            }
                            b')' => {
                                nested -= 1;
                                i += 1;
                            }
                            _ => i += 1,
                        }
                    }
                    continue;
                }
                if depth == 0 {
                    let word = &inner[start..i];
                    if word.starts_with("#{") || word.contains('}') {
                        return Some((start, i));
                    }
                }
            }
        }
    }
    None
}

crate::impl_rule_runner!(ScssFunctionCalculationNoInterpolation, run_once);
