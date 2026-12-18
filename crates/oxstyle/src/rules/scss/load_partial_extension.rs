//! Controls the extension of loaded partials (`scss/load-partial-extension`).

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::at_import_partial_extension_allowed_list::{extname, strip_quotes};
use super::common::tree;
use super::load_no_partial_leading_underscore::first_parenthesized;
use crate::{context::LintContext, rules::CssRule};

static SPLIT_PATHS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"["']\s*,"#).expect("valid regex"));
const MEDIA_TYPES: &[&str] = &[
    "all",
    "print",
    "screen",
    "speech",
    "tv",
    "tty",
    "projection",
    "handheld",
    "braille",
    "embossed",
    "aural",
];

crate::define_oxstyle_rule! {
    /// Specify whether `@import`, `@use`, `@forward` and `meta.load-css` need an extension.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/load-partial-extension/README.md>
    ///
    /// ### What it does
    ///
    /// Require or disallow extension in `@import`, `@use`, `@forward`, and
    /// [`meta.load-css`](https://sass-lang.com/documentation/modules/meta/#load-css) commands.
    ///
    /// ### Why is this bad?
    ///
    /// Partial imports should either always include or always omit the extension so paths stay
    /// consistent.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @import "foo";
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @use "fff.scss";
    /// ```
    "scss/load-partial-extension", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssLoadPartialExtension {
        always: bool,
    }
}

impl CssRule for ScssLoadPartialExtension {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if !matches!(rule.name, "import" | "use" | "forward" | "include") {
                continue;
            }
            let is_load_css = rule.params.contains("load-css");
            let (name, paths): (String, Vec<String>) = if is_load_css {
                let Some(first) = first_parenthesized(rule.params) else {
                    continue;
                };
                (
                    "meta.load-css".to_string(),
                    vec![
                        first
                            .split(',')
                            .next()
                            .unwrap_or("")
                            .replace(['(', ')'], ""),
                    ],
                )
            } else if rule.name == "include" {
                continue;
            } else {
                let paths = SPLIT_PATHS
                    .split(rule.params)
                    .filter(|path| !ends_with_media_type(path.trim()))
                    .map(str::to_string)
                    .collect();
                (rule.name.to_string(), paths)
            };

            for path_item in paths {
                let stripped = strip_quotes(&path_item);
                if stripped.starts_with("url(")
                    || stripped.ends_with(".css")
                    || stripped.contains("//")
                    || stripped.contains(':')
                {
                    continue;
                }
                let extension = extname(stripped);
                if extension.is_empty() && self.always {
                    ctx.report(
                        Self::NAME,
                        tree.word_span(id, stripped),
                        format!("Expected @{name} to have an extension"),
                    );
                    continue;
                }
                if extension == "scss" && !self.always {
                    let dot_ext = ".scss";
                    let params_pos = rule.params.rfind(dot_ext).unwrap_or(0);
                    let start = rule.params_span.start + params_pos as u32;
                    let span = oxc_css_parser::Span {
                        start,
                        end: start + dot_ext.len() as u32,
                    };
                    let fix = build_remove_extension_fix(
                        &rule,
                        &path_item,
                        params_pos,
                        dot_ext,
                        is_load_css,
                    );
                    ctx.report_with_fix(
                        Self::NAME,
                        span,
                        format!("Unexpected extension \".{extension}\" in @{name}"),
                        fix,
                    );
                }
            }
        }
    }
}

crate::impl_rule_runner!(ScssLoadPartialExtension, run_once);

fn build_remove_extension_fix(
    rule: &super::common::AtRuleView<'_>,
    path_item: &str,
    params_pos: usize,
    dot_ext: &str,
    is_load_css: bool,
) -> Option<crate::diagnostic::Fix> {
    let _ = (params_pos, is_load_css);
    let fixed_item = remove_trailing_scss(path_item, dot_ext)?;
    let new_params = rule.params.replacen(path_item, &fixed_item, 1);
    if new_params == rule.params {
        return None;
    }
    let full = oxc_css_parser::Span {
        start: rule.params_span.start,
        end: rule.params_span.end,
    };
    Some(crate::diagnostic::Fix::single(full, new_params))
}

fn remove_trailing_scss(item: &str, dot_ext: &str) -> Option<String> {
    let idx = item.rfind(dot_ext)?;
    let after = &item[idx + dot_ext.len()..];
    if !after.bytes().all(|b| matches!(b, b' ' | b'"' | b'\'')) {
        return None;
    }
    let mut out = String::with_capacity(item.len() - dot_ext.len());
    out.push_str(&item[..idx]);
    out.push_str(after);
    Some(out)
}

fn ends_with_media_type(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    MEDIA_TYPES.iter().any(|kind| lower.ends_with(kind))
}
