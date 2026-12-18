//! Allowed extensions for imported partial names (`scss/at-import-partial-extension-allowed-list`).

use serde_json::Value;

use super::common::tree;
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{OptionMatcher, options_matches, parse_primary_option_matchers},
};

crate::define_oxstyle_rule! {
    /// Specify the allowed file extensions for imported partials.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-import-partial-extension-allowed-list/README.md>
    ///
    /// ### What it does
    ///
    /// Specify a list of allowed file extensions for partial names in `@import` commands.
    ///
    /// ### Why is this bad?
    ///
    /// Moving between partial imports with and without extensions makes paths inconsistent; an
    /// allowlist keeps the chosen style explicit.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @import "file.sass";
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @import "path/fff";
    /// ```
    "scss/at-import-partial-extension-allowed-list", style;
    #[derive(Debug, Clone)]
    pub struct ScssAtImportPartialExtensionAllowedList {
        allowed: Vec<OptionMatcher>,
    }
}

impl CssRule for ScssAtImportPartialExtensionAllowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        Some(Self {
            allowed: parse_primary_option_matchers(primary?),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "import" {
                continue;
            }
            for path in rule.params.split(',') {
                let Some((extension, _)) = partial_extension(path) else {
                    continue;
                };
                if options_matches(&self.allowed, &extension.to_ascii_lowercase()) {
                    continue;
                }
                ctx.report(
                    Self::NAME,
                    tree.word_span(id, extension),
                    format!("Unexpected extension \".{extension}\" in imported partial name"),
                );
            }
        }
    }
}

crate::impl_rule_runner!(ScssAtImportPartialExtensionAllowedList, run_once);

pub(super) fn strip_quotes(path: &str) -> &str {
    let trimmed = path.trim();
    let lead = trimmed
        .strip_prefix('"')
        .or_else(|| trimmed.strip_prefix('\''))
        .map_or(trimmed, str::trim_start);
    lead.strip_suffix('"')
        .or_else(|| lead.strip_suffix('\''))
        .map_or(lead, str::trim_end)
}

pub(super) fn extname(path: &str) -> &str {
    let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let Some(dot) = base.rfind('.') else {
        return "";
    };
    if dot == 0 || dot + 1 == base.len() {
        return "";
    }
    &base[dot + 1..]
}

pub(super) fn partial_extension(path: &str) -> Option<(&str, &str)> {
    let stripped = strip_quotes(path);
    let extension = extname(stripped);
    if extension.is_empty() {
        return None;
    }
    if stripped.starts_with("url(")
        || stripped.ends_with(".css")
        || stripped.contains("//")
        || ends_with_media(stripped)
    {
        return None;
    }
    let original_ext = stripped.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    Some((original_ext, stripped))
}

pub(super) fn ends_with_media(path: &str) -> bool {
    let bytes = path.as_bytes();
    let mut end = bytes.len();
    while end > 0 && (bytes[end - 1].is_ascii_alphanumeric() || bytes[end - 1] == b'_') {
        end -= 1;
    }
    if end == bytes.len() || end == 0 {
        return false;
    }
    matches!(
        bytes[end - 1],
        b' ' | b'\t' | b'\n' | b'\r' | b',' | b')' | b'"' | b'\''
    )
}
