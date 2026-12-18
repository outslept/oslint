//! Controls nested properties (`scss/declaration-nested-properties`).

use regex::Regex;
use serde_json::Value;

use super::common::{NodeKind, parse_nested_prop_name, tree};
use crate::{context::LintContext, rules::CssRule, utils::secondary_has_flag};

crate::define_oxstyle_rule! {
    /// Require or disallow nested property syntax.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/declaration-nested-properties/README.md>
    ///
    /// ### What it does
    ///
    /// Require or disallow properties with `-` in their names to be in a form of a nested
    /// group.
    ///
    /// ### Why is this bad?
    ///
    /// Nested property groups make related longhand declarations easier to scan and avoid
    /// repeating the namespace prefix.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a {
    ///   margin-left: 10px;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a {
    ///   margin: {
    ///     left: 10px;
    ///   }
    /// }
    /// ```
    "scss/declaration-nested-properties", style;
    #[derive(Debug, Clone)]
    pub struct ScssDeclarationNestedProperties {
        always: bool,
        except_only_of_namespace: bool,
    }
}

impl CssRule for ScssDeclarationNestedProperties {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self {
            always,
            except_only_of_namespace: secondary_has_flag(
                secondary.and_then(Value::as_object),
                "except",
                "only-of-namespace",
            ),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        if !self.always {
            for (id, _) in tree.nodes.iter().enumerate().skip(1) {
                match tree.nodes[id].kind {
                    NodeKind::Rule { selector, .. } => {
                        if let Some(name) = parse_nested_prop_name(selector) {
                            ctx.report(
                                Self::NAME,
                                tree.word_span(id, &name),
                                format!("Unexpected nested property \"{name}\""),
                            );
                        }
                    }
                    NodeKind::Declaration { prop, .. } if tree.nodes[id].open_brace.is_some() => {
                        ctx.report(
                            Self::NAME,
                            tree.nodes[id]
                                .decl()
                                .map_or(tree.nodes[id].range, |decl| decl.prop_span),
                            format!("Unexpected nested property \"{prop}\""),
                        );
                    }
                    _ => {}
                }
            }
            return;
        }
        let namespace_re = Regex::new(r"(?i)^([a-z\d]+)-").expect("valid regex");
        for container in 1..tree.nodes.len() {
            if !tree.nodes[container].is_rule() && !tree.nodes[container].is_at_rule() {
                continue;
            }
            let mut candidates: Vec<(String, Vec<(usize, bool)>)> = Vec::new();
            for &child_id in &tree.nodes[container].children {
                match tree.nodes[child_id].kind {
                    NodeKind::Declaration { prop, .. } => {
                        if tree.nodes[child_id].open_brace.is_some() {
                            let namespace = prop.to_string();
                            push_candidate(&mut candidates, namespace.clone(), child_id, true);
                        } else if super::common::is_standard_syntax_property_scss(prop)
                            && let Some(caps) = namespace_re.captures(prop)
                            && let Some(namespace) = caps.get(1)
                        {
                            push_candidate(
                                &mut candidates,
                                namespace.as_str().to_string(),
                                child_id,
                                false,
                            );
                        }
                    }
                    NodeKind::Rule { selector, .. } => {
                        if let Some(name) = parse_nested_prop_name(selector) {
                            push_candidate(&mut candidates, name, child_id, true);
                        }
                    }
                    _ => {}
                }
            }
            for (namespace, list) in candidates {
                let has_multiple = list.len() > 1;
                for (child_id, nested) in list {
                    if nested {
                        if !self.except_only_of_namespace
                            || tree.nodes[child_id].children.len() != 1
                        {
                            continue;
                        }
                        ctx.report(
                            Self::NAME,
                            tree.word_span(child_id, &namespace),
                            format!("Unexpected nested property \"{namespace}\""),
                        );
                    } else {
                        if self.except_only_of_namespace && !has_multiple {
                            continue;
                        }
                        let Some(prop) = tree.nodes[child_id].decl().map(|decl| decl.prop) else {
                            continue;
                        };
                        ctx.report(
                            Self::NAME,
                            tree.nodes[child_id]
                                .decl()
                                .map_or(tree.nodes[child_id].range, |decl| decl.prop_span),
                            format!("Expected property \"{prop}\" to be in a nested form"),
                        );
                    }
                }
            }
        }
    }
}

fn push_candidate(
    candidates: &mut Vec<(String, Vec<(usize, bool)>)>,
    namespace: String,
    child_id: usize,
    nested: bool,
) {
    if let Some((_, list)) = candidates.iter_mut().find(|(name, _)| *name == namespace) {
        list.push((child_id, nested));
        return;
    }
    candidates.push((namespace, vec![(child_id, nested)]));
}

crate::impl_rule_runner!(ScssDeclarationNestedProperties, run_once);
