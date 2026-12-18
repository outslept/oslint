//! Disallows unused private Sass members (`scss/no-unused-private-members`).

use regex::Regex;
use serde_json::Value;

use super::common::{NodeKind, tree};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow unused private placeholder selectors, variables, functions, and mixins.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/no-unused-private-members/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow unused private members.
    /// [Private members](https://sass-lang.com/documentation/at-rules/use/#private-members),
    /// such as functions, mixins, variables, and selector placeholders are defined with names
    /// that start with either `-` or `_` (in the case of variables the name follows `$`, and
    /// the same applies to the `%` prefix for selector placeholders). These private members
    /// remain confined within the module, therefore, if they go unused within the module, they
    /// are considered unused.
    ///
    /// ### Why is this bad?
    ///
    /// Private members that nothing references are dead code and make a module harder to
    /// maintain.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @function _addNums($n1, $n2) {
    ///   @return calc($n1 + $n2);
    /// }
    ///
    /// @function _plusOne($n1) {
    ///   @return $n1 + 1;
    /// }
    ///
    /// .sidebar {
    ///   margin-left: _addNums(4, 6); // _plusOne() is not used.
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @function _addNums($n1, $n2) {
    ///   @return calc($n1 + $n2);
    /// }
    ///
    /// @function _plusOne($n1) {
    ///   @return $n1 + 1;
    /// }
    ///
    /// .sidebar {
    ///   margin-left: _addNums(4, 6) + _plusOne(1);
    /// }
    /// ```
    "scss/no-unused-private-members", suspicious;
    #[derive(Debug, Clone)]
    pub struct ScssNoUnusedPrivateMembers;
}

impl CssRule for ScssNoUnusedPrivateMembers {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        if (1..tree.nodes.len()).any(|id| {
            tree.nodes[id]
                .at_rule()
                .is_some_and(|rule| rule.name == "import")
        }) {
            return;
        }
        let member_re = Regex::new(r"[$%]*[-_][\w-]+").expect("valid regex");
        let mut selectors: Vec<(String, usize)> = Vec::new();
        let mut variables: Vec<(String, usize)> = Vec::new();
        let mut functions: Vec<(String, usize)> = Vec::new();
        let mut mixins: Vec<(String, usize)> = Vec::new();

        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            match tree.nodes[id].kind {
                NodeKind::Rule { selector, .. } => {
                    for mat in member_re.find_iter(selector) {
                        let value = normalize(mat.as_str());
                        if (value.starts_with("%-") || value.starts_with("%_"))
                            && !selectors.iter().any(|(key, _)| key == &value)
                        {
                            selectors.push((value, id));
                        }
                    }
                }
                NodeKind::Declaration { prop, .. } => {
                    if (prop.starts_with("$-") || prop.starts_with("$_"))
                        && !tree.is_inside_at_rule_named(id, "mixin")
                    {
                        variables.push((normalize(prop), id));
                    }
                }
                NodeKind::AtRule { name, params, .. } => {
                    if name == "function" && (params.starts_with('-') || params.starts_with('_')) {
                        let fn_name = params.split(['(', ' ']).next().unwrap_or(params).trim();
                        functions.retain(|(key, _)| key != &normalize(fn_name));
                        functions.push((normalize(fn_name), id));
                    } else if name == "mixin"
                        && (params.starts_with('-') || params.starts_with('_'))
                    {
                        let mixin_name = params.split(['(', ' ']).next().unwrap_or(params).trim();
                        mixins.push((normalize(mixin_name), id));
                    }
                }
                _ => {}
            }
        }

        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let value = if let NodeKind::Rule { selector, .. } = tree.nodes[id].kind {
                Some(selector)
            } else {
                tree.nodes[id].at_rule().map(|rule| rule.params)
            };
            if let Some(value) = value {
                for mat in member_re.find_iter(value) {
                    let member = normalize(mat.as_str());
                    mixins.retain(|(key, node)| key != &member || *node == id);
                    if tree.nodes[id].is_at_rule() {
                        selectors.retain(|(key, node)| key != &member || *node == id);
                    }
                    variables.retain(|(key, node)| key != &member || *node == id);
                    functions.retain(|(key, node)| key != &member || *node == id);
                }
            }
        }
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(decl) = tree.nodes[id].decl() else {
                continue;
            };
            for mat in member_re.find_iter(decl.value) {
                let member = normalize(mat.as_str());
                variables.retain(|(key, node)| key != &member || *node == id);
                functions.retain(|(key, node)| key != &member || *node == id);
            }
        }

        for (member, id) in selectors
            .into_iter()
            .chain(variables)
            .chain(functions)
            .chain(mixins)
        {
            let label = if tree.nodes[id].is_declaration() {
                tree.nodes[id]
                    .decl()
                    .map_or(member.clone(), |d| d.prop.to_string())
            } else {
                member
            };
            ctx.report(
                Self::NAME,
                tree.nodes[id].range,
                format!("Expected usage of private member \"{label}\" within the stylesheet"),
            );
        }
    }
}

fn normalize(value: &str) -> String {
    value.replace('_', "-")
}

crate::impl_rule_runner!(ScssNoUnusedPrivateMembers, run_once);
