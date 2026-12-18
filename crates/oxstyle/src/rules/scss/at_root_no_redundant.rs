//! Disallows redundant `@at-root` rules (`scss/at-root-no-redundant`).

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::common::{Tree, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

static INTERPOLATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"#\{.*\}").expect("valid regex"));
static AT_ROOT_SPACE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"@at-root\s").expect("valid regex"));

crate::define_oxstyle_rule! {
    /// Disallow redundant `@at-root` rules.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-root-no-redundant/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow redundant `@at-root` rule.
    ///
    /// ### Why is this bad?
    ///
    /// `@at-root` is redundant when the selector already starts at the root; removing it keeps
    /// the nesting simpler.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @at-root .a { margin: 3px; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// .a { @at-root .b { margin: 3px; } }
    /// ```
    "scss/at-root-no-redundant", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssAtRootNoRedundant;
}

impl CssRule for ScssAtRootNoRedundant {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "at-root" {
                continue;
            }
            let parent_root = tree.nodes[id].parent == Some(0);
            let every_has_ampersand = rule
                .params
                .split(',')
                .all(|element| INTERPOLATION.replace_all(element, "").contains('&'));
            let in_keyframes = tree.is_inside_at_rule_named(id, "keyframes");
            if !(parent_root || every_has_ampersand || in_keyframes) {
                continue;
            }
            let fix = at_root_fix(ctx, &tree, id, rule.params.trim().is_empty());
            ctx.report_with_fix(
                Self::NAME,
                tree.word_span(id, "@at-root"),
                "Unexpected @at-root rule",
                fix,
            );
        }
    }
}

fn at_root_fix(ctx: &LintContext<'_>, tree: &Tree<'_>, id: usize, no_params: bool) -> Fix {
    let node = &tree.nodes[id];
    if no_params {
        if node.children.is_empty() {
            let span = oxc_css_parser::Span {
                start: node.before_start,
                end: node.range.end,
            };
            return Fix::delete(span);
        }
        let children: String = node
            .children
            .iter()
            .map(|&child| {
                let child = &tree.nodes[child];
                format!("{}{}", child.before, child.text)
            })
            .collect();
        let replacement = children;
        return Fix::single(
            oxc_css_parser::Span {
                start: node.before_start,
                end: node.range.end,
            },
            replacement,
        );
    }
    let _ = ctx;
    let replacement = AT_ROOT_SPACE.replace(node.text, "");
    Fix::single(
        oxc_css_parser::Span {
            start: node.start,
            end: node.end,
        },
        replacement,
    )
    .with_node(node.range)
}

crate::impl_rule_runner!(ScssAtRootNoRedundant, run_once);
