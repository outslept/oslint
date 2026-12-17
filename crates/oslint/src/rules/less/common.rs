//! Shared helpers for the built-in `stylelint-less` rules.

pub use crate::rules::scss::common::{AtRuleView, NodeKind, Tree, build_tree};

pub fn is_standard_syntax_at_rule(rule: &AtRuleView<'_>) -> bool {
    if !rule.has_block && rule.params.is_empty() {
        return false;
    }
    if rule.is_mixin {
        return false;
    }
    if rule.is_variable
        || (!rule.has_block && rule.after_name.is_empty() && rule.params.starts_with('('))
    {
        return false;
    }
    true
}

pub fn is_valid_variable(rule: &AtRuleView<'_>) -> bool {
    if rule.name == "each" {
        return true;
    }
    (rule.is_variable && rule.after_name.contains(':')) || rule.is_mixin
}

pub fn is_each_function(rule: &AtRuleView<'_>) -> bool {
    rule.is_function && rule.name == "each"
}

/// Value words (including words inside functions except `url(...)`), in walk order.
pub fn words_in_value(source: &str, span: oxc_css_parser::Span) -> Vec<&str> {
    let value = source
        .get(span.start as usize..span.end as usize)
        .unwrap_or("");
    fn walk<'b>(nodes: Vec<crate::utils::scan::ValNode<'b>>, out: &mut Vec<&'b str>) {
        for node in nodes {
            match node {
                crate::utils::scan::ValNode::Word { value, .. } => out.push(value),
                crate::utils::scan::ValNode::Function { name, args } => {
                    if name.eq_ignore_ascii_case("url") {
                        continue;
                    }
                    walk(args, out);
                }
                crate::utils::scan::ValNode::Div { .. } => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(crate::utils::parse_value_nodes(value, 0), &mut out);
    out
}

pub fn hex_words_in_value(source: &str, span: oxc_css_parser::Span) -> Vec<(usize, &str)> {
    words_in_value(source, span)
        .into_iter()
        .filter(|word| word.starts_with('#'))
        .map(|word| (0, word))
        .collect()
}

pub fn tree<'a>(ctx: &crate::context::LintContext<'a>) -> Tree<'a> {
    build_tree(ctx)
}
