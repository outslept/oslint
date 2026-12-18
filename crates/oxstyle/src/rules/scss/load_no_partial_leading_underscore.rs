//! Disallows leading underscores in imported partial names
//! (`scss/load-no-partial-leading-underscore`).

use serde_json::Value;

use super::at_import_partial_extension_allowed_list::strip_quotes;
use super::common::tree;
use crate::{context::LintContext, rules::CssRule};

const MESSAGE: &str = "Unexpected leading underscore in imported partial name";

crate::define_oxstyle_rule! {
    /// Disallow leading underscores in imported partial names.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/load-no-partial-leading-underscore/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow leading underscore in partial names in `@import`, `@use`, `@forward`, and
    /// [`meta.load-css`](https://sass-lang.com/documentation/modules/meta/#load-css) `$url`
    /// parameter.
    ///
    /// ### Why is this bad?
    ///
    /// Leading underscores in partial names add noise and make `@use` and `@import` paths
    /// harder to read.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @import "_foo";
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @use "_path/fff"; /* underscore in a directory name, not in a partial name */
    /// ```
    "scss/load-no-partial-leading-underscore", style;
    #[derive(Debug, Clone)]
    pub struct ScssLoadNoPartialLeadingUnderscore;
}

impl CssRule for ScssLoadNoPartialLeadingUnderscore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            match rule.name {
                "import" | "use" | "forward" => {
                    let params = if rule.name == "import" {
                        rule.params.to_string()
                    } else {
                        strip_use_clauses(rule.params).to_string()
                    };
                    for path in params.split(',') {
                        check_path(ctx, &tree, id, path);
                    }
                }
                "include" => {
                    if rule.params.contains("load-css")
                        && let Some(args) = first_parenthesized(rule.params)
                    {
                        let arg = args.split(',').next().unwrap_or("").replace(['(', ')'], "");
                        check_path(ctx, &tree, id, &arg);
                    }
                }
                _ => {}
            }
        }
    }
}

crate::impl_rule_runner!(ScssLoadNoPartialLeadingUnderscore, run_once);

pub(super) fn strip_use_clauses(params: &str) -> &str {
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
            let rest = &params[i..];
            let trimmed = rest.trim_start();
            if let Some(keyword) = ["as", "show", "hide", "with"].iter().find(|keyword| {
                trimmed.starts_with(**keyword)
                    && trimmed
                        .as_bytes()
                        .get(keyword.len())
                        .is_some_and(|b| b.is_ascii_whitespace())
            }) {
                let _ = keyword;
                return &params[..i];
            }
        }
        i += 1;
    }
    params
}

pub(super) fn first_parenthesized(params: &str) -> Option<&str> {
    let start = params.find('(')?;
    let end = params[start + 1..].find(')')?;
    Some(&params[start + 1..start + 1 + end])
}

fn check_path(ctx: &mut LintContext<'_>, tree: &super::common::Tree<'_>, id: usize, path: &str) {
    let stripped = strip_quotes(path);
    if stripped.starts_with("url(")
        || stripped.ends_with(".css")
        || stripped.contains("//")
        || super::at_import_partial_extension_allowed_list::ends_with_media(stripped)
    {
        return;
    }
    let last = stripped.rsplit(['/', '\\']).next().unwrap_or(stripped);
    if !last.starts_with('_') || last.len() < 2 || last.contains('/') {
        return;
    }
    ctx.report(
        "scss/load-no-partial-leading-underscore",
        tree.word_span(id, stripped),
        MESSAGE,
    );
}
