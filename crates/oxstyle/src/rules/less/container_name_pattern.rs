//! Specifies a pattern for container names in Less (`less/container-name-pattern`).

use serde_json::Value;

use super::common::{NodeKind, tree};
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{compile_pattern, parse_value_nodes, scan::ValNode},
};

const KEYWORDS: &[&str] = &["and", "or", "none", "not"];

crate::define_oxstyle_rule! {
    /// Require container names to match a pattern.
    ///
    /// Reference: <https://github.com/stylelint-less/stylelint-less/blob/main/packages/stylelint-less/src/rules/container-name-pattern/README.md>
    ///
    /// ### What it does
    ///
    /// Requires container names to match a pattern, skipping Less variables. It extends
    /// Stylelint's
    /// [`container-name-pattern`](https://stylelint.io/user-guide/rules/container-name-pattern/)
    /// rule to support Less variables in container names.
    ///
    /// ### Why is this bad?
    ///
    /// A consistent container naming pattern keeps container queries readable and predictable.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```less
    /// @container bar {
    /// }
    ///
    /// .foo {
    ///   container-name: bar;
    /// }
    ///
    /// .foo {
    ///   container: baz / inline-size;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```less
    /// @container foo-bar {
    /// }
    ///
    /// @container @container-name (width < 400px) {
    /// }
    ///
    /// .foo {
    ///   container-name: foo-bar;
    /// }
    ///
    /// .foo {
    ///   container-name: @container-name;
    /// }
    ///
    /// .foo {
    ///   container: foo-baz / inline-size;
    /// }
    ///
    /// .foo {
    ///   container: @container-var / inline-size;
    /// }
    /// ```
    "less/container-name-pattern", style;
    #[derive(Debug, Clone)]
    pub struct LessContainerNamePattern {
        regex: regex::Regex,
        raw: String,
    }
}

impl CssRule for LessContainerNamePattern {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let raw = primary?.as_str()?.to_string();
        let regex = compile_pattern(&raw)?;
        Some(Self { regex, raw })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            match tree.nodes[id].kind {
                NodeKind::Declaration {
                    prop,
                    value,
                    value_span,
                    ..
                } => {
                    if !prop.eq_ignore_ascii_case("container")
                        && !prop.eq_ignore_ascii_case("container-name")
                    {
                        continue;
                    }
                    let mut is_container_type = false;
                    for node in parse_value_nodes(value, 0) {
                        if is_container_type {
                            break;
                        }
                        match node {
                            ValNode::Div { value: "/" } => is_container_type = true,
                            ValNode::Word {
                                value: word,
                                offset,
                            } if !word.starts_with('@') && !self.regex.is_match(word) => {
                                let start = value_span.start + offset as u32;
                                self.report(ctx, word, start);
                            }
                            _ => {}
                        }
                    }
                }
                NodeKind::AtRule {
                    name,
                    params,
                    params_span,
                    ..
                } => {
                    if !name.eq_ignore_ascii_case("container") {
                        continue;
                    }
                    for node in parse_value_nodes(params, 0) {
                        let ValNode::Word {
                            value: word,
                            offset,
                        } = node
                        else {
                            continue;
                        };
                        if KEYWORDS
                            .iter()
                            .any(|keyword| keyword.eq_ignore_ascii_case(word))
                            || word.starts_with('@')
                            || self.regex.is_match(word)
                        {
                            continue;
                        }
                        self.report(ctx, word, params_span.start + offset as u32);
                    }
                }
                _ => {}
            }
        }
    }
}

impl LessContainerNamePattern {
    fn report(&self, ctx: &mut LintContext<'_>, word: &str, start: u32) {
        let span = oxc_css_parser::Span {
            start,
            end: start + word.len() as u32,
        };
        ctx.report(
            Self::NAME,
            span,
            format!("Expected \"{word}\" to match pattern \"{}\"", self.raw),
        );
    }
}

crate::impl_rule_runner!(LessContainerNamePattern, run_once);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject_message};
    use serde_json::json;

    #[test]
    fn basic() {
        Tester::new(
            LessContainerNamePattern::NAME,
            json!("^[a-z-]+$"),
            [
                ".a { container: card / inline-size; }",
                "@container card (min-width: 1px) {}",
            ],
            [reject_message(
                ".a { container-name: Card; }",
                None,
                "Expected \"Card\" to match pattern \"^[a-z-]+$\"",
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
