//! Requires single spaces around Sass operators (`scss/operator-no-unspaced`).

use serde_json::Value;

use super::common::{NodeKind, Tree, tree};
use super::operator_parser::find_operators;
use crate::{context::LintContext, rules::CssRule, utils::is_js_whitespace};

const IGNORED_AT_RULES: &[&str] = &[
    "forward",
    "use",
    "at-root",
    "scope",
    "apply",
    "custom-variant",
    "reference",
    "source",
    "theme",
    "utility",
    "variant",
];

crate::define_oxstyle_rule! {
    /// Require single spaces around operators.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/operator-no-unspaced/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow unspaced operators in Sass operations. This rule checks math operators (`+`,
    /// `-`, `/`, `*`, `%`) and comparison operators (`>`, `<`, `!=`, `==`, `>=`, `<=`).
    ///
    /// ### Why is this bad?
    ///
    /// Spacing around operators makes arithmetic expressions easier to read and keeps adjacent
    /// tokens from being misread.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a { width: 10+1; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a { width: 10 * 1; }
    /// ```
    "scss/operator-no-unspaced", style;
    #[derive(Debug, Clone)]
    pub struct ScssOperatorNoUnspaced;
}

impl CssRule for ScssOperatorNoUnspaced {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        for site in operator_sites(&tree) {
            if !site.before_ok {
                ctx.report(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start: site.start,
                        end: site.end,
                    },
                    format!("Expected single space before \"{}\"", site.symbol),
                );
            }
            if !site.after_ok {
                ctx.report(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start: site.start,
                        end: site.end,
                    },
                    format!("Expected single space after \"{}\"", site.symbol),
                );
            }
        }
        let _ = source;
    }
}

pub(super) struct OperatorSite {
    pub start: u32,
    pub end: u32,
    pub symbol: String,
    pub segment_start: u32,
    pub segment_end: u32,
    pub before_ok: bool,
    pub after_ok: bool,
}

fn is_ws(byte: u8) -> bool {
    is_js_whitespace(byte as char)
}

fn before_ok(source: &str, segment_start: u32, start: usize) -> bool {
    let bytes = source.as_bytes();
    if start > segment_start as usize
        && bytes[start - 1] == b' '
        && (start < segment_start as usize + 2 || !is_ws(bytes[start - 2]))
    {
        return true;
    }
    let mut index = start;
    while index > segment_start as usize && is_ws(bytes[index - 1]) {
        if bytes[index - 1] == b'\n' {
            return true;
        }
        index -= 1;
    }
    false
}

fn after_ok(source: &str, segment_end: u32, end: usize) -> bool {
    let bytes = source.as_bytes();
    let limit = segment_end as usize;
    if end >= limit || end >= bytes.len() {
        return false;
    }
    let byte = bytes[end];
    if byte == b' ' && (end + 1 >= limit || bytes.get(end + 1).is_none_or(|b| !is_ws(*b))) {
        return true;
    }
    byte == b'\n' || source[end..limit].starts_with("\r\n")
}

pub(super) fn operator_sites(tree: &Tree<'_>) -> Vec<OperatorSite> {
    let source = tree.source;
    let mut out = Vec::new();
    for (id, _) in tree.nodes.iter().enumerate().skip(1) {
        match tree.nodes[id].kind {
            NodeKind::Declaration {
                prop,
                prop_span,
                value,
                value_span,
                ..
            } => {
                if prop != "unicode-range" && !is_data_uri(value) {
                    add_span(
                        source,
                        value_span.start,
                        value_span.end,
                        prop.starts_with('$'),
                        &mut out,
                    );
                }
                add_interpolations(source, prop_span.start, prop_span.end, &mut out);
            }
            NodeKind::Rule { selector_span, .. } => {
                add_interpolations(source, selector_span.start, selector_span.end, &mut out);
            }
            NodeKind::AtRule {
                name,
                name_span,
                params_span,
                ..
            } => {
                if IGNORED_AT_RULES.contains(&name) {
                    continue;
                }
                if name == "import" || name == "media" {
                    add_span_masking_urls(
                        source,
                        params_span.start,
                        params_span.end,
                        true,
                        &mut out,
                    );
                } else {
                    add_span(source, params_span.start, params_span.end, true, &mut out);
                }
                add_interpolations(source, name_span.start, name_span.end, &mut out);
            }
            _ => {}
        }
    }
    // Interpolation inside CSS comments.
    let bytes = source.as_bytes();
    let mut pos = 0usize;
    while let Some(rel) = source[pos..].find("/*") {
        let start = pos + rel;
        let Some(end_rel) = source[start + 2..].find("*/") else {
            break;
        };
        let end = start + 2 + end_rel;
        add_interpolations(source, start as u32 + 2, end as u32, &mut out);
        pos = end + 2;
    }
    let _ = bytes;
    out.sort_by_key(|site| (site.start, site.end));
    out.dedup_by(|a, b| a.start == b.start && a.end == b.end);
    out
}

fn add_span_masking_urls(
    source: &str,
    start: u32,
    end: u32,
    is_after_colon: bool,
    out: &mut Vec<OperatorSite>,
) {
    let start_usize = start as usize;
    let end_usize = (end as usize).min(source.len());
    let Some(segment) = source.get(start_usize..end_usize) else {
        return;
    };
    let bytes = segment.as_bytes();
    let mut masked = bytes.to_vec();
    let mut pos = 0usize;
    while pos + 4 <= bytes.len() {
        if bytes[pos..pos + 4].eq_ignore_ascii_case(b"url(") {
            let open = pos + 4;
            let Some(close_rel) = bytes[open..].iter().position(|&b| b == b')') else {
                break;
            };
            let close = open + close_rel;
            let content = &bytes[open..close];
            let quoted = content.first().is_some_and(|b| *b == b'"' || *b == b'\'');
            let has_ws = content.iter().any(|b| b.is_ascii_whitespace());
            if !quoted && !has_ws {
                for byte in &mut masked[open..close] {
                    *byte = b' ';
                }
            }
            pos = close + 1;
        } else {
            pos += 1;
        }
    }
    if masked == bytes {
        add_span(source, start, end, is_after_colon, out);
        return;
    }
    let masked_string = String::from_utf8(masked).unwrap_or_else(|_| segment.to_string());
    for op in find_operators(&masked_string, is_after_colon) {
        let abs_start = start_usize + op.start;
        let abs_end = start_usize + op.end;
        let symbol = source[abs_start..abs_end].to_string();
        out.push(OperatorSite {
            start: abs_start as u32,
            end: abs_end as u32,
            symbol,
            segment_start: start,
            segment_end: end,
            before_ok: before_ok(source, start, abs_start),
            after_ok: after_ok(source, end, abs_end),
        });
    }
}

fn is_data_uri(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if let Some(pos) = lower.find("url(") {
        let rest = value[pos + 4..].trim_start_matches([' ', '\t', '\n', '\r', '"', '\'']);
        if rest.to_ascii_lowercase().starts_with("data:") {
            return true;
        }
    }
    false
}

fn add_span(source: &str, start: u32, end: u32, is_after_colon: bool, out: &mut Vec<OperatorSite>) {
    let start_usize = start as usize;
    let end_usize = (end as usize).min(source.len());
    if start_usize > end_usize {
        return;
    }
    let Some(segment) = source.get(start_usize..end_usize) else {
        return;
    };
    for op in find_operators(segment, is_after_colon) {
        let abs_start = start_usize + op.start;
        let abs_end = start_usize + op.end;
        let symbol = source[abs_start..abs_end].to_string();
        out.push(OperatorSite {
            start: abs_start as u32,
            end: abs_end as u32,
            symbol,
            segment_start: start,
            segment_end: end,
            before_ok: before_ok(source, start, abs_start),
            after_ok: after_ok(source, end, abs_end),
        });
    }
}

fn add_interpolations(source: &str, start: u32, end: u32, out: &mut Vec<OperatorSite>) {
    let start_usize = start as usize;
    let end_usize = (end as usize).min(source.len());
    if start_usize >= end_usize {
        return;
    }
    let Some(segment) = source.get(start_usize..end_usize) else {
        return;
    };
    let mut pos = 0usize;
    while let Some(rel) = segment[pos..].find("#{") {
        let open = pos + rel;
        let Some(close_rel) = segment[open + 2..].find('}') else {
            break;
        };
        let close = open + 2 + close_rel;
        let match_start = start_usize + open;
        let match_end = start_usize + close + 1;
        add_span(source, match_start as u32, match_end as u32, false, out);
        pos = close + 1;
    }
}

crate::impl_rule_runner!(ScssOperatorNoUnspaced, run_once);
