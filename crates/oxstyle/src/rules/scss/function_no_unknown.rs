//! Disallows unknown functions while allowing Sass functions (`scss/function-no-unknown`).

use regex::Regex;
use serde_json::Value;

use super::common::{function_calls, tree};
use super::functions_data::ALL_FUNCTIONS;
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{OptionMatcher, options_matches, parse_option_matchers},
};

crate::define_oxstyle_rule! {
    /// Disallow unknown functions, allowing Sass built-ins and namespaces.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/function-no-unknown/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow unknown functions. Should be used **instead of** Stylelint's
    /// [function-no-unknown](https://stylelint.io/user-guide/rules/function-no-unknown).
    ///
    /// ### Why is this bad?
    ///
    /// An unknown function is usually a typo; checking with Sass built-ins avoids false
    /// positives while still catching missing helpers.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: unknown(1); }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: hsl(240 100% 50%); }
    /// ```
    "scss/function-no-unknown", correctness;
    #[derive(Debug, Clone)]
    pub struct ScssFunctionNoUnknown {
        ignore_functions: Vec<OptionMatcher>,
    }
}

impl CssRule for ScssFunctionNoUnknown {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        Some(Self {
            ignore_functions: parse_option_matchers(
                secondary.and_then(Value::as_object),
                "ignoreFunctions",
            ),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        let local = local_functions(&tree);
        let namespaces = at_use_namespaces(&tree);
        let namespace_re = Regex::new(r"^(\w+)\.\w+$").expect("valid regex");
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(decl) = tree.nodes[id].decl() else {
                continue;
            };
            let calls = function_calls(source, decl.value_span);
            for call in &calls {
                let name = call.name.trim();
                if name.is_empty() {
                    continue;
                }
                let stripped = name.strip_prefix("#{").unwrap_or(name);
                if stripped.eq_ignore_ascii_case("sass")
                    && calls.iter().any(|outer| {
                        outer.name.eq_ignore_ascii_case("if")
                            && outer.open_paren < call.name_start
                            && call.close_paren <= outer.close_paren
                    })
                {
                    continue;
                }
                if let Some(caps) = namespace_re.captures(stripped) {
                    let namespace = caps.get(1).map_or("", |m| m.as_str());
                    if namespaces.iter().any(|ns| ns == namespace) {
                        continue;
                    }
                }
                if is_known(stripped)
                    || options_matches(&self.ignore_functions, stripped)
                    || local.iter().any(|re| re.is_match(stripped))
                {
                    continue;
                }
                ctx.report(
                    Self::NAME,
                    tree.word_span(id, stripped),
                    format!("Unexpected unknown function \"{stripped}\""),
                );
            }
        }
    }
}

fn is_known(name: &str) -> bool {
    if crate::rules::standard::function_no_unknown::is_known_function(name) {
        return true;
    }
    if ALL_FUNCTIONS.binary_search(&name).is_ok() {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    ALL_FUNCTIONS.binary_search(&lower.as_str()).is_ok()
}

fn local_functions(tree: &super::common::Tree<'_>) -> Vec<Regex> {
    let mut out = Vec::new();
    for (id, _) in tree.nodes.iter().enumerate().skip(1) {
        let Some(rule) = tree.nodes[id].at_rule() else {
            continue;
        };
        if !rule.name.eq_ignore_ascii_case("function") {
            continue;
        }
        let trimmed = rule.params.trim_start();
        let name_end = trimmed
            .find(|c: char| c.is_whitespace() || c == '(')
            .unwrap_or(trimmed.len());
        let name = &trimmed[..name_end];
        if name.is_empty() {
            continue;
        }
        let parts: Vec<String> = name.split(['-', '_']).map(regex::escape).collect();
        let pattern = format!("^{}$", parts.join("[-_]"));
        if let Ok(re) = Regex::new(&pattern) {
            out.push(re);
        }
    }
    out
}

fn at_use_namespaces(tree: &super::common::Tree<'_>) -> Vec<String> {
    let mut out = Vec::new();
    let as_re = Regex::new(r"\bas\s+([^\s]+)\s*$").expect("valid regex");
    for (id, _) in tree.nodes.iter().enumerate().skip(1) {
        let Some(rule) = tree.nodes[id].at_rule() else {
            continue;
        };
        if !rule.name.eq_ignore_ascii_case("use") {
            continue;
        }
        if let Some(caps) = as_re.captures(rule.params)
            && let Some(ns) = caps.get(1)
        {
            out.push(ns.as_str().trim_matches(['"', '\'']).to_string());
            continue;
        }
        let trimmed = rule.params.trim();
        let module = trimmed
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches(['"', '\'']);
        let last = module
            .rsplit(['/', ':'])
            .next()
            .unwrap_or(module)
            .trim_matches(['"', '\'']);
        if !last.is_empty() {
            out.push(last.to_string());
        }
    }
    out
}

crate::impl_rule_runner!(ScssFunctionNoUnknown, run_once);
