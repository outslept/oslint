//! Disallows `unquote()` around unquoted strings (`scss/function-unquote-no-unquoted-strings-inside`).

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::common::{function_calls, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

static UNQUOTE_CALL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"unquote\((.*)\)").expect("valid regex"));

crate::define_oxstyle_rule! {
    /// Disallow `unquote()` around already-unquoted strings.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/function-unquote-no-unquoted-strings-inside/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow unquoted strings inside the
    /// [unquote function](https://sass-lang.com/documentation/modules/string#unquote).
    ///
    /// ### Why is this bad?
    ///
    /// `unquote()` removes quotes itself; passing an unquoted string does nothing.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a {
    ///   font-family: unquote(Helvetica);
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a {
    ///   color: unquote("blue");
    /// }
    /// ```
    "scss/function-unquote-no-unquoted-strings-inside", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssFunctionUnquoteNoUnquotedStringsInside;
}

impl CssRule for ScssFunctionUnquoteNoUnquotedStringsInside {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        let vars = variable_kinds(&tree);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(decl) = tree.nodes[id].decl() else {
                continue;
            };
            for call in function_calls(source, decl.value_span) {
                if call.name != "unquote" {
                    continue;
                }
                let Some(inner) = source
                    .get(call.open_paren as usize + 1..call.close_paren as usize)
                    .map(str::trim)
                else {
                    continue;
                };
                if inner.is_empty() {
                    continue;
                }
                let first_arg = inner.split(',').next().unwrap_or("").trim();
                let quoted = first_arg.starts_with('"') || first_arg.starts_with('\'');
                let is_var = first_arg.starts_with('$');
                let var_is_word = vars.get(first_arg).is_some_and(|kind| *kind == "word");
                if (quoted || (is_var && !var_is_word)) && !var_is_word {
                    continue;
                }
                let new_value = UNQUOTE_CALL.replacen(decl.value, 1, "$1");
                let fix = Fix::single(decl.value_span, new_value).with_node(tree.nodes[id].range);
                ctx.report_with_fix(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start: call.name_start,
                        end: call.name_start + call.name.len() as u32,
                    },
                    "Unquote function used with an already-unquoted string",
                    fix,
                );
            }
        }
    }
}

fn variable_kinds<'a>(tree: &super::common::Tree<'a>) -> HashMap<&'a str, &'static str> {
    let mut vars = HashMap::new();
    for (id, _) in tree.nodes.iter().enumerate().skip(1) {
        let Some(decl) = tree.nodes[id].decl() else {
            continue;
        };
        if !decl.prop.starts_with('$') {
            continue;
        }
        let value = decl.value.trim();
        let kind = if (value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\''))
        {
            "string"
        } else {
            "word"
        };
        vars.insert(decl.prop, kind);
    }
    vars
}

crate::impl_rule_runner!(ScssFunctionUnquoteNoUnquotedStringsInside, run_once);
