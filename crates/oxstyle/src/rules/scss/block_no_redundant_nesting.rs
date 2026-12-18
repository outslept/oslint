//! Disallows redundant nesting for single-child blocks (`scss/block-no-redundant-nesting`).

use serde_json::Value;

use super::common::{NodeKind, Tree, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow nesting a single rule inside a rule.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/block-no-redundant-nesting/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow nesting a single block if it could be merged with its parent block.
    ///
    /// ### Why is this bad?
    ///
    /// A child block whose only content is a single rule adds nesting without changing the
    /// compiled selector or declarations.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// .foo {
    ///   .bar {}
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// .foo .bar {}
    /// ```
    "scss/block-no-redundant-nesting", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssBlockNoRedundantNesting;
}

impl CssRule for ScssBlockNoRedundantNesting {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some((replace_span, selector)) = flattened_rule(&tree, id) else {
                continue;
            };
            let Some(nested_id) = tree.nodes[id].children.first().copied() else {
                continue;
            };
            let _ = selector;
            let _ = replace_span;
            let fix = flatten_fix(&tree, id);
            ctx.report_with_fix(
                Self::NAME,
                tree.nodes[nested_id].range,
                "Unexpected nesting for single child block",
                fix,
            );
        }
    }
}

fn single_selector(selector: &str) -> bool {
    !selector.contains(',') || {
        let mut depth = 0usize;
        let mut has_comma = false;
        for ch in selector.chars() {
            match ch {
                '(' | '[' => depth += 1,
                ')' | ']' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    has_comma = true;
                    break;
                }
                _ => {}
            }
        }
        !has_comma
    }
}

fn nested_target(tree: &Tree<'_>, id: usize) -> Option<usize> {
    let node = &tree.nodes[id];
    if node.children.len() != 1 {
        return None;
    }
    let nested_id = node.children[0];
    let NodeKind::Rule {
        selector: nested_selector,
        ..
    } = tree.nodes[nested_id].kind
    else {
        return None;
    };
    if nested_selector.ends_with(':') {
        return None;
    }
    let NodeKind::Rule {
        selector: parent_selector,
        ..
    } = node.kind
    else {
        return None;
    };
    if !single_selector(parent_selector) || !single_selector(nested_selector) {
        return None;
    }
    Some(nested_id)
}

fn flattened_rule(tree: &Tree<'_>, id: usize) -> Option<(oxc_css_parser::Span, String)> {
    let mut current = id;
    nested_target(tree, current)?;
    let mut selector = match tree.nodes[current].kind {
        NodeKind::Rule { selector, .. } => selector.to_string(),
        _ => return None,
    };
    while let Some(nested_id) = nested_target(tree, current) {
        let NodeKind::Rule {
            selector: nested_selector,
            ..
        } = tree.nodes[nested_id].kind
        else {
            return None;
        };
        selector = if nested_selector.contains('&') {
            nested_selector.replace('&', &selector)
        } else {
            format!("{selector} {nested_selector}")
        };
        current = nested_id;
    }
    let first_nested = tree.nodes[id].children.first().copied()?;
    let _ = first_nested;
    let span = tree.nodes[id].range;
    Some((span, selector))
}

fn flatten_fix(tree: &Tree<'_>, id: usize) -> Option<Fix> {
    let (_, selector) = flattened_rule(tree, id)?;
    let mut current = id;
    while let Some(nested_id) = nested_target(tree, current) {
        current = nested_id;
    }
    let parent = &tree.nodes[id];
    let NodeKind::Rule { selector_span, .. } = parent.kind else {
        return None;
    };
    let between_start = selector_span
        .end
        .min(parent.open_brace.unwrap_or(parent.start));
    let between = tree
        .source
        .get(between_start as usize..parent.open_brace? as usize)
        .unwrap_or("");
    let mut out = String::new();
    out.push_str(&selector);
    out.push_str(between);
    out.push('{');
    let child_count = tree.nodes[current].children.len();
    let trailing_semicolon = tree.nodes[current].original_semicolon;
    for (index, &child_id) in tree.nodes[current].children.iter().enumerate() {
        let child = &tree.nodes[child_id];
        out.push_str(child.before);
        out.push_str(child.text);
        if child.semicolon_node && (index + 1 != child_count || trailing_semicolon) {
            out.push(';');
        }
    }
    out.push_str(parent.after);
    out.push('}');
    let span = oxc_css_parser::Span {
        start: selector_span.start,
        end: parent.range.end,
    };
    Some(Fix::single(span, out).with_node(parent.range))
}

crate::impl_rule_runner!(ScssBlockNoRedundantNesting, run_once);
