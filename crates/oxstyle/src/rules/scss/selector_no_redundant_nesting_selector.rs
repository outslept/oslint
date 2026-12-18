//! Disallows redundant nesting selectors (`scss/selector-no-redundant-nesting-selector`).

use serde_json::Value;

use super::common::tree;
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{options_matches, parse_option_matchers},
};

crate::define_oxstyle_rule! {
    /// Disallow unnecessary nesting selectors (`&`).
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/selector-no-redundant-nesting-selector/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow redundant nesting selectors (`&`).
    ///
    /// ### Why is this bad?
    ///
    /// The parent selector `&` is unnecessary when it only repeats the parent; removing it
    /// makes the nested selector shorter.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// p {
    ///   & a {}
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// p {
    ///   &.foo {}
    /// }
    /// ```
    "scss/selector-no-redundant-nesting-selector", style;
    #[derive(Debug, Clone)]
    pub struct ScssSelectorNoRedundantNestingSelector {
        ignore_keywords: Vec<crate::utils::OptionMatcher>,
    }
}

impl CssRule for ScssSelectorNoRedundantNestingSelector {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        Some(Self {
            ignore_keywords: parse_option_matchers(
                secondary.and_then(Value::as_object),
                "ignoreKeywords",
            ),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some((selector, selector_span)) = tree.nodes[id].rule_selector() else {
                continue;
            };
            if !selector.contains('&') || selector.trim() == "&" {
                continue;
            }
            for (segment_start, segment) in split_selector_segments(selector) {
                let trimmed = segment.trim();
                if trimmed.is_empty() || trimmed == "&" || !trimmed.contains('&') {
                    continue;
                }
                if trimmed.matches('&').count() != 1 {
                    continue;
                }
                let Some(amp_index) = trimmed.find('&') else {
                    continue;
                };
                if !trimmed[..amp_index].trim().is_empty() {
                    continue;
                }
                let after = &trimmed[amp_index + 1..];
                let mut rest = after;
                if rest.is_empty() {
                    continue;
                }
                let starts_with_combinator = rest
                    .chars()
                    .next()
                    .is_some_and(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '>' | '+' | '~'));
                if !starts_with_combinator {
                    continue;
                }
                while rest
                    .chars()
                    .next()
                    .is_some_and(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '>' | '+' | '~'))
                {
                    rest = &rest[1..];
                }
                if rest.is_empty() || rest.starts_with(['>', '+', '~']) {
                    continue;
                }
                let keyword: String = rest
                    .chars()
                    .take_while(|c| !c.is_whitespace() && !matches!(c, '.' | '#' | '[' | ':' | '%'))
                    .collect();
                if !keyword.is_empty() && options_matches(&self.ignore_keywords, &keyword) {
                    continue;
                }
                let local_start = segment.find(trimmed).unwrap_or(0) + amp_index;
                let start = selector_span.start + (segment_start + local_start) as u32;
                ctx.report(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start,
                        end: start + 1,
                    },
                    "Unnecessary nesting selector (&)",
                );
            }
        }
    }
}

fn split_selector_segments(selector: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut quote = None;
    let mut start = 0usize;
    for (i, ch) in selector.char_indices() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push((start, &selector[start..i]));
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push((start, &selector[start..]));
    out
}

crate::impl_rule_runner!(ScssSelectorNoRedundantNestingSelector, run_once);
