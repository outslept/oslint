//! Disallows `@import` in partials (`scss/partial-no-import`).

use regex::Regex;
use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow `@import` in partials.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/partial-no-import/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow non-CSS `@import`s in partial files. The rule skips CSS files (doesn't report
    /// any `@import`s in them).
    ///
    /// ### Why is this bad?
    ///
    /// A partial that contains a non-CSS `@import` leaks a runtime import into the compiled
    /// stylesheet instead of resolving it at build time.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// // path/to/_file.scss:
    ///
    /// @import "foo.scss";
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// // path/to/file.scss:
    /// @import "path/fff";
    ///
    /// /* @import in a file that is not a partial */
    /// ```
    "scss/partial-no-import", style;
    #[derive(Debug, Clone)]
    pub struct ScssPartialNoImport;
}

impl CssRule for ScssPartialNoImport {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let Some(path) = ctx.path() else {
            let end = ctx.source.len().min(2) as u32;
            ctx.report(
                Self::NAME,
                oxc_css_parser::Span { start: 1, end },
                "This rule won't work if linting in a code string without an actual file",
            );
            return;
        };
        let raw = path.to_string_lossy();
        let file_name = raw.rsplit(['/', '\\']).next().unwrap_or("");
        let extension = file_name.rsplit_once('.').map_or("", |(_, ext)| ext);
        if extension.eq_ignore_ascii_case("css") || !file_name.starts_with('_') {
            return;
        }
        let tree = tree(ctx);
        let media_re = Regex::new(r#"[\s,)"']\w+$"#).expect("valid regex");
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if !rule.name.eq_ignore_ascii_case("import") {
                continue;
            }
            let params = rule.params;
            let params_start = rule.params_span.start;
            let mut search_from = 0usize;
            for segment in split_import_params(params) {
                let Some(rel) = params[search_from..].find(segment) else {
                    continue;
                };
                let absolute_in_params = search_from + rel;
                search_from = absolute_in_params + segment.len();
                let stripped = segment
                    .trim()
                    .trim_start_matches(['"', '\''])
                    .trim_end_matches(['"', '\''])
                    .trim();
                if stripped.is_empty()
                    || stripped.starts_with("url(")
                    || stripped.ends_with(".css")
                    || stripped.contains("//")
                    || media_re.is_match(stripped)
                {
                    continue;
                }
                let leading = segment.find(stripped).unwrap_or(0);
                let start = params_start + (absolute_in_params + leading) as u32;
                ctx.report(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start,
                        end: start + stripped.len() as u32,
                    },
                    "Unexpected @import in a partial",
                );
            }
        }
    }
}

fn split_import_params(params: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut quote = None;
    for (index, ch) in params.char_indices() {
        if let Some(q) = quote {
            if ch == q && !params[..index].ends_with('\\') {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            ',' => {
                out.push(&params[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    out.push(&params[start..]);
    out
}

crate::impl_rule_runner!(ScssPartialNoImport, run_once);
