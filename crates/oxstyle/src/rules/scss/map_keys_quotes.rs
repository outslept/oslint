//! Requires quoted map keys (`scss/map-keys-quotes`).

use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require map keys to be quoted.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/map-keys-quotes/README.md>
    ///
    /// ### What it does
    ///
    /// Require quoted keys in Sass maps.
    ///
    /// ### Why is this bad?
    ///
    /// Consistent quoting of map keys keeps maps readable and avoids surprises when keys mix
    /// strings and identifiers.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// $test: (Helvetica: 14px, Arial: 25px);
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// $test: ("foo": 14px, "bar": 25px);
    /// ```
    "scss/map-keys-quotes", style;
    #[derive(Debug, Clone)]
    pub struct ScssMapKeysQuotes;
}

impl CssRule for ScssMapKeysQuotes {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_str() == Some("always")).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(decl) = tree.nodes[id].decl() else {
                continue;
            };
            if !decl.prop.starts_with('$') {
                continue;
            }
            let value = decl.value;
            let bytes = value.as_bytes();
            let mut stack = Vec::new();
            for &byte in bytes.iter() {
                match byte {
                    b'\'' | b'"' => {
                        if stack.last() == Some(&b'q') {
                            stack.pop();
                        } else {
                            stack.push(b'q');
                        }
                    }
                    b'(' if stack.last() != Some(&b'q') => stack.push(b'p'),
                    b')' if stack.last() == Some(&b'p') => {
                        stack.pop();
                    }
                    _ => {}
                }
            }
            let mut index = 0;
            while let Some(rel) = value[index..].find('(') {
                let open = index + rel;
                let Some(close_rel) = find_close(&value[open + 1..]) else {
                    break;
                };
                let close = open + 1 + close_rel;
                let inside = &value[open + 1..close];
                check_map(ctx, &tree, id, inside);
                index = close + 1;
                if index >= value.len() {
                    break;
                }
            }
        }
    }
}

fn find_close(value: &str) -> Option<usize> {
    let bytes = value.as_bytes();
    let mut depth = 1usize;
    let mut quote = None;
    for (i, &b) in bytes.iter().enumerate() {
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn check_map(ctx: &mut LintContext<'_>, tree: &super::common::Tree<'_>, id: usize, inside: &str) {
    let entries = split_top_level_commas(inside);
    let mut keys = Vec::new();
    for entry in entries {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some(colon) = top_level_colon(trimmed) else {
            keys.push(None);
            continue;
        };
        let key = trimmed[..colon].trim();
        let quoted = key.starts_with('"') || key.starts_with('\'');
        let key_colon = &trimmed[colon..];
        let has_colon = key_colon.starts_with(':');
        if has_colon && !key.is_empty() {
            keys.push(Some((key.to_string(), quoted)));
        } else {
            keys.push(None);
        }
    }
    if keys.len() < 2 || keys.first().and_then(|k| k.as_ref()).is_none() {
        return;
    }
    for key in keys.into_iter().flatten() {
        let (value, quoted) = key;
        if quoted || value.parse::<f64>().is_ok() {
            continue;
        }
        let token = value.split_whitespace().next().unwrap_or(&value);
        ctx.report(
            "scss/map-keys-quotes",
            tree.word_span(id, token),
            "Expected keys in map to be quoted.",
        );
    }
}

fn split_top_level_commas(value: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut quote = None;
    let mut start = 0;
    for (i, ch) in value.char_indices() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(&value[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&value[start..]);
    out
}

fn top_level_colon(value: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut quote = None;
    for (i, ch) in value.char_indices() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ':' if depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

crate::impl_rule_runner!(ScssMapKeysQuotes, run_once);
