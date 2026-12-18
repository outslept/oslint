//! Specifies a pattern for class selectors (`scss/selector-class-pattern`).

use serde_json::Value;

use super::common::{NodeKind, Tree, tree};
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{PatternMatcher, secondary_bool},
};

crate::define_oxstyle_rule! {
    /// Specify a pattern for class selectors, skipping non-standard selectors.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/selector-class-pattern/README.md>
    ///
    /// ### What it does
    ///
    /// Specify a pattern for class selectors. This rule ignores non-outputting Less mixin
    /// definitions and called Less mixins.
    ///
    /// ### Why is this bad?
    ///
    /// A consistent naming pattern keeps class selectors predictable across components.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// .foop {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// .foo-bar {}
    /// ```
    "scss/selector-class-pattern", style;
    #[derive(Debug, Clone)]
    pub struct ScssSelectorClassPattern {
        matcher: PatternMatcher,
        resolve_nested: bool,
    }
}

impl CssRule for ScssSelectorClassPattern {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let raw = primary?.as_str()?;
        Some(Self {
            matcher: PatternMatcher::new(Some(raw)),
            resolve_nested: secondary_bool(
                secondary.and_then(Value::as_object),
                "resolveNestedSelectors",
            )
            .unwrap_or(false),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some((selector, selector_span)) = tree.nodes[id].rule_selector() else {
                continue;
            };
            if tree.nodes[id].open_brace.is_none()
                || selector.ends_with(':')
                || (selector.starts_with('@') && selector.ends_with(':'))
                || (selector.ends_with(')') && !selector.contains(':'))
                || !crate::utils::is_standard_syntax_selector(selector)
                || tree.is_inside_at_rule_named(id, "keyframes")
            {
                continue;
            }
            if self.resolve_nested && has_interpolating_ampersand(selector) {
                for resolved in resolve_selectors(&tree, id, selector) {
                    self.check_selector(ctx, &resolved, selector_span.start);
                }
            } else {
                self.check_selector(ctx, selector, selector_span.start);
            }
        }
    }
}

impl ScssSelectorClassPattern {
    fn check_selector(&self, ctx: &mut LintContext<'_>, selector: &str, base: u32) {
        let bytes = selector.as_bytes();
        let mut i = 0;
        let mut quote = None;
        let mut bracket = 0usize;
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
                b'[' => bracket += 1,
                b']' => bracket = bracket.saturating_sub(1),
                b'\\' => {
                    i += 2;
                    continue;
                }
                b'.' if bracket == 0 => {
                    let prev_is_digit = i > 0 && bytes[i - 1].is_ascii_digit();
                    if prev_is_digit {
                        i += 1;
                        continue;
                    }
                    let start = i;
                    i += 1;
                    while i < bytes.len()
                        && (bytes[i].is_ascii_alphanumeric()
                            || matches!(bytes[i], b'-' | b'_' | b'\\')
                            || bytes[i] >= 0x80)
                    {
                        if bytes[i] == b'\\' {
                            i += 1;
                        }
                        i += 1;
                    }
                    if i == start + 1 {
                        continue;
                    }
                    let class = &selector[start..i];
                    let name = &class[1..];
                    if !self.matcher.is_match(name) {
                        ctx.report(
                            "scss/selector-class-pattern",
                            oxc_css_parser::Span {
                                start: base + start as u32,
                                end: base + i as u32,
                            },
                            format!(
                                "Expected \"{class}\" to match pattern \"{}\"",
                                self.matcher.raw_pattern
                            ),
                        );
                    }
                    continue;
                }
                _ => {}
            }
            i += 1;
        }
    }
}

fn has_interpolating_ampersand(selector: &str) -> bool {
    let chars: Vec<char> = selector.chars().collect();
    for (index, &ch) in chars.iter().enumerate() {
        if ch != '&' {
            continue;
        }
        let is_combinator = |c: char| c.is_whitespace() || matches!(c, '+' | '>' | '~');
        if index > 0 && !is_combinator(chars[index - 1]) {
            return true;
        }
        if index + 1 < chars.len() && !is_combinator(chars[index + 1]) {
            return true;
        }
    }
    false
}

fn strip_comments(selector: &str) -> String {
    let mut out = String::with_capacity(selector.len());
    let mut rest = selector;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

fn resolve_selectors(tree: &Tree<'_>, id: usize, selector: &str) -> Vec<String> {
    let mut current = vec![selector.to_string()];
    let mut parent = tree.nodes[id].parent;
    while let Some(parent_id) = parent {
        let NodeKind::Rule {
            selector: parent_selector,
            ..
        } = tree.nodes[parent_id].kind
        else {
            parent = tree.nodes[parent_id].parent;
            continue;
        };
        let parent_selector = strip_comments(parent_selector);
        let mut next = Vec::new();
        for part in &current {
            if part.contains('&') {
                for parent_part in parent_selector.split(',') {
                    let replacement = parent_part.trim();
                    next.push(part.replace('&', replacement));
                }
            } else {
                next.push(part.clone());
            }
        }
        current = next;
        if !current.iter().any(|part| part.contains('&')) {
            break;
        }
        parent = tree.nodes[parent_id].parent;
    }
    current
}

crate::impl_rule_runner!(ScssSelectorClassPattern, run_once);
