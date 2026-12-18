//! Requires or disallows nesting of combinators in selectors (`scss/selector-nest-combinators`).

use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require or disallow nesting of combinators in selectors.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/selector-nest-combinators/README.md>
    ///
    /// ### What it does
    ///
    /// Enforces whether combinators are nested with the parent selector or kept in the inner
    /// selector.
    ///
    /// ### Why is this bad?
    ///
    /// One convention for combinators inside nested selectors makes the generated selectors
    /// easier to predict.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// .foo .bar {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// .foo {
    ///   .bar {}
    /// }
    /// ```
    "scss/selector-nest-combinators", style;
    #[derive(Debug, Clone)]
    pub struct ScssSelectorNestCombinators {
        always: bool,
    }
}

impl CssRule for ScssSelectorNestCombinators {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some((selector, selector_span)) = tree.nodes[id].rule_selector() else {
                continue;
            };
            if selector.ends_with(':') || tree.is_inside_at_rule_named(id, "keyframes") {
                continue;
            }
            let parent = tree.nodes[id].parent.unwrap_or(0);
            if !self.always {
                if tree.nodes[parent].is_rule() {
                    ctx.report(
                        Self::NAME,
                        tree.word_span(id, selector),
                        "Unexpected nesting found in selector",
                    );
                }
                continue;
            }
            let base = selector_span.start;
            if !selector.contains('&')
                && !selector.contains("#{")
                && let Some((start, end, value, kind)) = find_chained(selector)
            {
                ctx.report(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start: base + start as u32,
                        end: base + end as u32,
                    },
                    format!(
                        "Expected combinator \"{value}\" of type \"{kind}\" to be in a nested form"
                    ),
                );
                continue;
            }
            let bytes = selector.as_bytes();
            let mut depth = 0usize;
            let mut i = 0;
            let mut reported = false;
            while i < bytes.len() {
                match bytes[i] {
                    b'(' | b'[' => depth += 1,
                    b')' | b']' => depth = depth.saturating_sub(1),
                    b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'+' | b'~' if depth == 0 => {
                        let start = i;
                        while i < bytes.len()
                            && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'+' | b'~')
                        {
                            i += 1;
                        }
                        let comb = selector[start..i].trim();
                        if comb.is_empty() {
                            let before = selector[..start].trim_end();
                            if start > 0
                                && i < bytes.len()
                                && !before.is_empty()
                                && !before.ends_with('&')
                                && !before.ends_with(',')
                                && !selector[i..].trim_start().starts_with('&')
                            {
                                let message = if selector.contains("#{") {
                                    "Expected interpolation to be in a nested form".to_string()
                                } else {
                                    "Expected combinator \" \" of type \"combinator\" to be in a nested form".to_string()
                                };
                                ctx.report(
                                    Self::NAME,
                                    oxc_css_parser::Span {
                                        start: base + start as u32,
                                        end: base + i as u32,
                                    },
                                    message,
                                );
                                reported = true;
                            }
                        } else if start > 0 && i < bytes.len() {
                            let before = selector[..start].trim_end();
                            if !before.ends_with('&') {
                                ctx.report(
                                    Self::NAME,
                                    oxc_css_parser::Span {
                                        start: base + start as u32,
                                        end: base + i as u32,
                                    },
                                    format!(
                                        "Expected combinator \"{comb}\" of type \"combinator\" to be in a nested form"
                                    ),
                                );
                                reported = true;
                            }
                        }
                        if reported {
                            break;
                        }
                        continue;
                    }
                    _ => {}
                }
                i += 1;
            }
        }
    }
}

/// Finds an adjacent chained class/pseudo selector at the top level: `.foo.bar`, `.foo:hover`,
/// `:nth-child(...):last-child`.
fn find_chained(selector: &str) -> Option<(usize, usize, String, &'static str)> {
    let bytes = selector.as_bytes();
    let mut i = 0usize;
    let mut first = true;
    let mut prev_end = 0usize;
    let mut quote = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'+' | b'~' | b',') {
            break;
        }
        let start = i;
        let (end, value, kind, reportable) = match b {
            b'"' | b'\'' => {
                quote = Some(b);
                i += 1;
                continue;
            }
            b'.' => {
                i += 1;
                while i < bytes.len() && is_ident_byte(bytes[i]) {
                    i += 1;
                }
                let token = &selector[start + 1..i];
                (i, token.to_string(), "class", true)
            }
            b':' => {
                i += 1;
                while i < bytes.len() && is_ident_byte(bytes[i]) {
                    i += 1;
                }
                if i < bytes.len() && bytes[i] == b'(' {
                    i = skip_balanced(bytes, i);
                }
                (i, selector[start..i].to_string(), "pseudo", true)
            }
            b'[' => {
                i = skip_balanced(bytes, i);
                (i, selector[start..i].to_string(), "attribute", false)
            }
            b'*' => {
                i += 1;
                (i, "*".to_string(), "universal", false)
            }
            _ => {
                while i < bytes.len() && is_ident_byte(bytes[i]) {
                    i += 1;
                }
                if i == start {
                    break;
                }
                (i, selector[start..i].to_string(), "tag", false)
            }
        };
        if !first && reportable && start == prev_end {
            return Some((start, end, value, kind));
        }
        prev_end = end;
        first = false;
    }
    None
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-') || byte >= 0x80
}

fn skip_balanced(bytes: &[u8], open: usize) -> usize {
    let mut depth = 0usize;
    let mut quote = None;
    let mut i = open;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'(' | b'[' => depth += 1,
            b')' | b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    i
}

crate::impl_rule_runner!(ScssSelectorNestCombinators, run_once);
