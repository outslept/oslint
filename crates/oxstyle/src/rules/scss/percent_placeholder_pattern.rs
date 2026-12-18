//! Specifies a pattern for placeholder selectors (`scss/percent-placeholder-pattern`).

use serde_json::Value;

use super::common::{NodeKind, Tree, tree};
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{PatternMatcher, has_interpolation, is_standard_syntax_selector},
};

crate::define_oxstyle_rule! {
    /// Specify a pattern for `%placeholder` selectors.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/percent-placeholder-pattern/README.md>
    ///
    /// ### What it does
    ///
    /// Specify a pattern for `%`-placeholders.
    ///
    /// ### Why is this bad?
    ///
    /// A consistent naming pattern makes `%placeholder` definitions easier to find and
    /// distinguishes them from class selectors.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// %myriad { display: flex; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// %foo-aimp { display: flex; }
    /// ```
    "scss/percent-placeholder-pattern", style;
    #[derive(Debug, Clone)]
    pub struct ScssPercentPlaceholderPattern {
        matcher: PatternMatcher,
    }
}

impl CssRule for ScssPercentPlaceholderPattern {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let raw = primary?.as_str()?;
        Some(Self {
            matcher: PatternMatcher::new(Some(raw)),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let NodeKind::Rule { selector, .. } = tree.nodes[id].kind else {
                continue;
            };
            let standard = is_standard_syntax_selector(selector)
                || (selector.starts_with('%') && !has_interpolation(selector));
            if !standard || selector.ends_with(':') {
                continue;
            }
            let selectors: Vec<String> = if has_interpolating_ampersand(selector) {
                resolve_nested_selectors(&tree, id, selector)
            } else {
                vec![selector.to_string()]
            };
            let mut seen = std::collections::HashSet::new();
            for resolved in selectors {
                for placeholder in placeholder_names(&resolved) {
                    if self.matcher.is_match(placeholder) || !seen.insert(placeholder.to_string()) {
                        continue;
                    }
                    let word = format!("%{placeholder}");
                    ctx.report(
                        Self::NAME,
                        tree.word_span(id, &word),
                        format!(
                            "Expected \"{placeholder}\" to match pattern \"{}\"",
                            self.matcher.raw_pattern
                        ),
                    );
                }
            }
        }
    }
}

crate::impl_rule_runner!(ScssPercentPlaceholderPattern, run_once);

fn has_interpolating_ampersand(selector: &str) -> bool {
    let bytes = selector.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b != b'&' {
            continue;
        }
        let prev = i.checked_sub(1).map(|p| bytes[p]);
        let next = bytes.get(i + 1).copied();
        let is_combinator = |c: u8| matches!(c, b' ' | b'\t' | b'\n' | b'\r' | b'+' | b'>' | b'~');
        if prev.is_some_and(|c| !is_combinator(c)) || next.is_some_and(|c| !is_combinator(c)) {
            return true;
        }
    }
    false
}

fn split_selector_list(selector: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (i, ch) in selector.char_indices() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(selector[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(selector[start..].trim());
    out
}

fn resolve_nested_selectors(tree: &Tree<'_>, id: usize, selector: &str) -> Vec<String> {
    let own_parts = split_selector_list(selector);
    let mut parent_selector =
        tree.nodes[id]
            .parent
            .and_then(|parent| match tree.nodes[parent].kind {
                NodeKind::Rule { selector, .. } => Some(selector),
                _ => None,
            });
    let mut resolved: Vec<String> = own_parts.iter().map(|part| (*part).to_string()).collect();
    while let Some(parent) = parent_selector {
        let parent_parts = split_selector_list(parent);
        let mut next = Vec::new();
        for part in &resolved {
            if part.contains('&') {
                for parent_part in &parent_parts {
                    next.push(part.replace('&', parent_part));
                }
            } else {
                next.push(part.clone());
            }
        }
        resolved = next;
        let parent_id = tree.nodes[id].parent;
        let grandparent_selector = parent_id
            .and_then(|parent| tree.nodes[parent].parent)
            .and_then(|grandparent| match tree.nodes[grandparent].kind {
                NodeKind::Rule { selector, .. } => Some(selector),
                _ => None,
            });
        if grandparent_selector.is_none() {
            break;
        }
        if resolved.iter().all(|part| !part.contains('&')) {
            break;
        }
        parent_selector = grandparent_selector;
    }
    resolved
}

fn placeholder_names(selector: &str) -> Vec<&str> {
    let bytes = selector.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            i += 1;
            continue;
        }
        i += 1;
        let name_start = i;
        while i < bytes.len()
            && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'-')
        {
            i += 1;
        }
        if i > name_start {
            out.push(&selector[name_start..i]);
        }
    }
    out
}
