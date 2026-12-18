//! Disallows `@each $key in map-keys($map)` when a key/value loop is possible
//! (`scss/at-each-key-value-single-line`).

use regex::Regex;
use serde_json::Value;

use super::common::{NodeKind, Tree, tree};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Prefer `@each $key, $value in $map` over `map-get` lookups in key-only loops.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-each-key-value-single-line/README.md>
    ///
    /// ### What it does
    ///
    /// Iterate over a map with `@each $key, $value in $map` instead of looping over
    /// `map-keys()` and calling `map-get()` for every key.
    ///
    /// ### Why is this bad?
    ///
    /// A key-only `@each` loop with a `map-get` lookup is longer and easier to get wrong than
    /// iterating over keys and values together.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// $font-weights: (
    ///   "regular": 400,
    ///   "medium": 500,
    ///   "bold": 700
    /// );
    /// @each $key in map-keys($font-weights) {
    ///   $value: map-get($font-weights, $key);
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// $font-weights: ("regular": 400, "medium": 500, "bold": 700);
    /// @each $key, $value in $font-weights {...}
    /// ```
    "scss/at-each-key-value-single-line", style;
    #[derive(Debug, Clone)]
    pub struct ScssAtEachKeyValueSingleLine;
}

impl CssRule for ScssAtEachKeyValueSingleLine {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let namespace = map_namespace(&tree);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "each" {
                continue;
            }
            let parts: Vec<&str> = rule.params.split("in").collect();
            if parts.len() < 2 {
                continue;
            }
            let keys: Vec<&str> = parts[0].split(',').map(str::trim).collect();
            if keys.len() == 2 {
                continue;
            }
            let map_decl = parts[1].trim();
            if !did_call_map_keys(map_decl, namespace.as_deref()) {
                continue;
            }
            let keys_param = keys.first().copied().unwrap_or("");
            let mut matched = false;
            walk_descendants(&tree, id, &mut |decl_id| {
                let NodeKind::Declaration { prop, value, .. } = tree.nodes[decl_id].kind else {
                    return;
                };
                if !prop.starts_with('$') || !did_call_map_get(value, namespace.as_deref()) {
                    return;
                }
                let Some((get_map, get_key)) = map_get_parts(value, namespace.as_deref()) else {
                    return;
                };
                let expected_map = map_name(map_decl, namespace.as_deref());
                if get_map.trim() == expected_map.trim() && get_key.trim() == keys_param.trim() {
                    matched = true;
                }
            });
            if matched {
                ctx.report(
                    Self::NAME,
                    tree.word_span(id, rule.params),
                    "Use @each $key, $value in $map syntax instead of $value: map-get($map, $key)",
                );
            }
        }
    }
}

fn walk_descendants(tree: &Tree<'_>, id: usize, f: &mut impl FnMut(usize)) {
    for &child in &tree.nodes[id].children {
        f(child);
        walk_descendants(tree, child, f);
    }
}

fn map_namespace(tree: &Tree<'_>) -> Option<String> {
    let mut namespace = Some("map".to_string());
    let re = Regex::new(r#"["']sass:map["'][ \n]*as"#).expect("valid regex");
    for (id, _) in tree.nodes.iter().enumerate().skip(1) {
        let Some(rule) = tree.nodes[id].at_rule() else {
            continue;
        };
        if rule.name != "use" {
            continue;
        }
        let parts = re.split(rule.params).collect::<Vec<_>>();
        if parts.len() < 2 {
            continue;
        }
        let second = parts[1].trim();
        if second.starts_with('*') {
            namespace = None;
        } else {
            namespace = second.split(' ').next().map(str::to_string);
        }
    }
    namespace
}

fn namespaced_pattern(pattern: &str, namespace: Option<&str>) -> String {
    match namespace {
        Some(ns) => format!("(?:{ns}\\.|map-){pattern}"),
        None => pattern.to_string(),
    }
}

fn did_call_map_keys(map_decl: &str, namespace: Option<&str>) -> bool {
    let pattern = namespaced_pattern(r"keys\(.*\)", namespace);
    Regex::new(&pattern).is_ok_and(|re| re.is_match(map_decl))
}

fn did_call_map_get(map_decl: &str, namespace: Option<&str>) -> bool {
    let pattern = namespaced_pattern(r"get\((.*),(.*)\)", namespace);
    Regex::new(&pattern).is_ok_and(|re| re.is_match(map_decl))
}

fn map_name(map_decl: &str, namespace: Option<&str>) -> String {
    if did_call_map_keys(map_decl, namespace) {
        let pattern = namespaced_pattern(r"keys\((.*)\)", namespace);
        if let Ok(re) = Regex::new(&pattern)
            && let Some(caps) = re.captures(map_decl)
        {
            return caps.get(1).map_or("", |m| m.as_str()).to_string();
        }
    }
    map_decl.to_string()
}

fn map_get_parts(map_get_decl: &str, namespace: Option<&str>) -> Option<(String, String)> {
    let pattern = namespaced_pattern(r"get\((.*), ?(.*)\)", namespace);
    let re = Regex::new(&pattern).ok()?;
    let caps = re.captures(map_get_decl)?;
    Some((
        caps.get(1).map_or("", |m| m.as_str()).to_string(),
        caps.get(2).map_or("", |m| m.as_str()).to_string(),
    ))
}

crate::impl_rule_runner!(ScssAtEachKeyValueSingleLine, run_once);
