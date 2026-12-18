//! Disallows union class names with the parent selector (`scss/selector-no-union-class-name`).

use serde_json::Value;

use super::common::{NodeKind, Tree, tree};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow `&-union` class names when the parent selector ends in a class.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/selector-no-union-class-name/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow union class names with the parent selector (`&`).
    ///
    /// ### Why is this bad?
    ///
    /// Selectors built by joining `&` with a suffix are hard to find in the source and break
    /// when the parent class is renamed.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// .class {
    ///   &-union {}
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// .class {
    ///   &.foo {}
    /// }
    /// ```
    "scss/selector-no-union-class-name", style;
    #[derive(Debug, Clone)]
    pub struct ScssSelectorNoUnionClassName;
}

impl CssRule for ScssSelectorNoUnionClassName {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some((selector, _)) = tree.nodes[id].rule_selector() else {
                continue;
            };
            if !selector.contains('&') {
                continue;
            }
            let Some(parent_selector) = parent_selector(&tree, id) else {
                continue;
            };
            let trimmed = parent_selector.trim_end();
            let last = trimmed
                .rsplit(|c: char| c.is_whitespace() || c == ',')
                .next()
                .unwrap_or("");
            if !last.starts_with('.') || last.len() < 2 {
                continue;
            }
            let bytes = selector.as_bytes();
            for (index, &byte) in bytes.iter().enumerate() {
                if byte != b'&' {
                    continue;
                }
                let Some(next) = bytes.get(index + 1) else {
                    continue;
                };
                let valid = matches!(
                    *next,
                    b'.' | b':'
                        | b'['
                        | b' '
                        | b'\t'
                        | b'\n'
                        | b'\r'
                        | b'}'
                        | b'<'
                        | b'>'
                        | b'+'
                        | b'~'
                        | b'#'
                        | b'*'
                        | b'%'
                );
                if valid {
                    continue;
                }
                ctx.report(
                    Self::NAME,
                    tree.index_span(id, index, Some(selector.len())),
                    "Unexpected union class name with the parent selector (&)",
                );
            }
        }
    }
}

fn parent_selector<'a>(tree: &Tree<'a>, id: usize) -> Option<&'a str> {
    let mut current = tree.nodes[id].parent;
    while let Some(parent) = current {
        if let NodeKind::Rule { selector, .. } = tree.nodes[parent].kind {
            return Some(selector);
        }
        current = tree.nodes[parent].parent;
    }
    None
}

crate::impl_rule_runner!(ScssSelectorNoUnionClassName, run_once);
