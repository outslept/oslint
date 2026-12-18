//! Disallows redundant namespace aliases in `@use` (`scss/at-use-no-redundant-alias`).

use regex::Regex;
use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow `@use` aliases that match the module's default namespace.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-use-no-redundant-alias/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow redundant namespace aliases. By default, the
    /// [module's namespace](https://sass-lang.com/documentation/at-rules/use/#loading-members)
    /// is the last component of the module’s URL.
    ///
    /// ### Why is this bad?
    ///
    /// An alias that matches the module namespace adds noise without changing how the module is
    /// referenced.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @use "foo" as foo;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @use "foo" as bar;
    /// ```
    "scss/at-use-no-redundant-alias", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssAtUseNoRedundantAlias;
}

impl CssRule for ScssAtUseNoRedundantAlias {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let split_re = Regex::new(r"\s+as\s+|\s+with\s+").expect("valid regex");
        let alias_re = Regex::new(r"as\s+\S+").expect("valid regex");
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "use" {
                continue;
            }
            let no_quotes: String = rule
                .params
                .chars()
                .filter(|&c| c != '"' && c != '\'')
                .collect();
            let parts: Vec<&str> = split_re.split(&no_quotes).collect();
            if parts.len() < 2 || default_namespace(parts[0]) != parts[1] {
                continue;
            }
            let Some(alias) = alias_re.find(rule.params) else {
                continue;
            };
            let start = rule.params_span.start + alias.start() as u32;
            let span = oxc_css_parser::Span {
                start,
                end: start + alias.as_str().len() as u32,
            };
            let new_params = regex_remove_alias(rule.params);
            let fix = Fix::single(rule.params_span, new_params).with_node(tree.nodes[id].range);
            ctx.report_with_fix(Self::NAME, span, "Unexpected redundant namespace.", fix);
        }
    }
}

fn default_namespace(module: &str) -> String {
    let last = module.rsplit(['/', ':']).next().unwrap_or(module);
    let mut out = last.to_string();
    if let Some(dot) = out.find('.')
        && out.len() > dot + 1
    {
        let mut removed = String::with_capacity(out.len() - 2);
        removed.push_str(&out[..dot]);
        removed.push_str(&out[dot + 2..]);
        out = removed;
    }
    while out.ends_with('"') {
        out.pop();
    }
    out
}

fn regex_remove_alias(params: &str) -> String {
    let re = Regex::new(r"\s*as\s* [^\s*]+\s*").expect("valid regex");
    re.replace(params, " ").trim_end().to_string()
}

crate::impl_rule_runner!(ScssAtUseNoRedundantAlias, run_once);
