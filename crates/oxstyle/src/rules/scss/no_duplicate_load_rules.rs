//! Disallows duplicate load rules (`scss/no-duplicate-load-rules`).

use std::collections::HashMap;

use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow duplicate `@import`, `@use` and `@forward` rules.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/no-duplicate-load-rules/README.md>
    ///
    /// ### What it does
    ///
    /// Reports repeated `@import`, `@use`, or `@forward` rules that load the same file.
    ///
    /// ### Why is this bad?
    ///
    /// Loading the same module or stylesheet more than once adds redundant work and can
    /// duplicate side effects.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @import 'a.css';
    /// @import 'a.css';
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @import "a.css";
    /// @import "b.css";
    /// ```
    "scss/no-duplicate-load-rules", suspicious;
    #[derive(Debug, Clone)]
    pub struct ScssNoDuplicateLoadRules;
}

impl CssRule for ScssNoDuplicateLoadRules {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let mut imports: HashMap<String, HashMap<String, Vec<String>>> = HashMap::new();
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            let lower = rule.name.to_ascii_lowercase();
            if !matches!(lower.as_str(), "forward" | "import" | "use") {
                continue;
            }
            let params = if rule.name != "forward" {
                strip_namespace_clauses(rule.params)
            } else {
                rule.params.to_string()
            };
            let Some((uri, rest)) = first_uri_and_conditions(&params) else {
                continue;
            };
            let media = media_conditions(rest);
            let imported_uris = imports.entry(lower.clone()).or_default();
            let duplicate = if media.is_empty() {
                imported_uris.contains_key(&uri)
            } else {
                imported_uris.get(&uri).is_some_and(|existing| {
                    media
                        .iter()
                        .any(|condition| existing.iter().any(|old| old == condition))
                })
            };
            if duplicate {
                ctx.report(
                    Self::NAME,
                    tree.word_span(id, node_full_text(&tree, id)),
                    format!("Unexpected duplicate load rule {uri}"),
                );
                continue;
            }
            imported_uris.entry(uri).or_default().extend(media);
        }
    }
}

crate::impl_rule_runner!(ScssNoDuplicateLoadRules, run_once);

fn node_full_text<'a>(tree: &'a super::common::Tree<'a>, id: usize) -> &'a str {
    tree.nodes[id].text
}

fn strip_namespace_clauses(params: &str) -> String {
    let bytes = params.as_bytes();
    let mut i = 0;
    let mut quote = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b.is_ascii_whitespace() {
            let rest = params[i..].trim_start();
            if ["as", "with", "show", "hide"].iter().any(|keyword| {
                rest.starts_with(*keyword)
                    && rest
                        .as_bytes()
                        .get(keyword.len())
                        .is_some_and(u8::is_ascii_whitespace)
            }) {
                return params[..i].to_string();
            }
        }
        i += 1;
    }
    params.to_string()
}

fn first_uri_and_conditions(params: &str) -> Option<(String, &str)> {
    let trimmed = params.trim_start();
    if trimmed.is_empty() {
        return None;
    }
    let trimmed_offset = params.len() - trimmed.len();
    if let Some(rest) = trimmed.strip_prefix("url(") {
        let close = rest.find(')')?;
        let inner = rest[..close].trim().trim_matches(['"', '\'']);
        return Some((inner.to_string(), &rest[close + 1..]));
    }
    let mut end = 0;
    let bytes = trimmed.as_bytes();
    if bytes[0] == b'"' || bytes[0] == b'\'' {
        let quote = bytes[0];
        end = 1;
        while end < bytes.len() && bytes[end] != quote {
            end += 1;
        }
        if end < bytes.len() {
            end += 1;
        }
        let uri = &trimmed[1..end.saturating_sub(1)];
        return Some((uri.to_string(), &params[trimmed_offset + end..]));
    }
    while end < bytes.len() && !bytes[end].is_ascii_whitespace() && bytes[end] != b',' {
        end += 1;
    }
    Some((trimmed[..end].to_string(), &params[trimmed_offset + end..]))
}

fn media_conditions(rest: &str) -> Vec<String> {
    let mut cleaned = String::with_capacity(rest.len());
    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            if let Some(end) = rest[i + 2..].find("*/") {
                i += 2 + end + 2;
                continue;
            }
            break;
        }
        if !bytes[i].is_ascii_whitespace() {
            cleaned.push(bytes[i] as char);
        }
        i += 1;
    }
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    for ch in cleaned.chars() {
        match ch {
            '(' => {
                depth += 1;
                current.push(ch);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                current.push(ch);
            }
            ',' if depth == 0 => {
                if !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(ch),
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    if parts.is_empty() {
        return Vec::new();
    }
    let first = parts.remove(0);
    let (shared, first_media) = split_shared_conditions(&first);
    let mut media = Vec::new();
    if !first_media.is_empty() {
        media.push(first_media);
    }
    media.extend(parts.into_iter().filter(|part| !part.is_empty()));
    if media.is_empty() {
        return if shared.is_empty() {
            Vec::new()
        } else {
            vec![shared]
        };
    }
    media
        .into_iter()
        .map(|query| format!("{shared}{query}"))
        .collect()
}

fn split_shared_conditions(part: &str) -> (String, String) {
    let mut shared = String::new();
    let mut rest = part;
    loop {
        let token = if rest.starts_with("supports(") {
            Some(("supports(", ')'))
        } else if rest.starts_with("layer(") {
            Some(("layer(", ')'))
        } else if rest.starts_with("layer") {
            Some(("layer", '\0'))
        } else {
            None
        };
        let Some((prefix, closer)) = token else {
            break;
        };
        if closer == '\0' {
            if rest.len() > prefix.len() && rest.as_bytes()[prefix.len()].is_ascii_alphanumeric() {
                break;
            }
            shared.push_str(prefix);
            rest = &rest[prefix.len()..];
        } else {
            let Some(end) = rest.find(')') else {
                break;
            };
            shared.push_str(&rest[..=end]);
            rest = &rest[end + 1..];
        }
    }
    (shared, rest.to_string())
}
