//! Disallowed extensions for imported partial names (`scss/at-import-partial-extension-disallowed-list`).

use serde_json::Value;

use super::at_import_partial_extension_allowed_list::partial_extension;
use super::common::tree;
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{OptionMatcher, parse_primary_option_matchers},
};

crate::define_oxstyle_rule! {
    /// Specify the disallowed file extensions for imported partials.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-import-partial-extension-disallowed-list/README.md>
    ///
    /// ### What it does
    ///
    /// Specify a list of disallowed file extensions for partial names in `@import` commands.
    ///
    /// ### Why is this bad?
    ///
    /// Partial imports usually omit the extension; enforcing that omission keeps imports stable
    /// when files change.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @import "foo.scss";
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @import "path/fff";
    /// ```
    "scss/at-import-partial-extension-disallowed-list", style;
    #[derive(Debug, Clone)]
    pub struct ScssAtImportPartialExtensionDisallowedList {
        disallowed: Vec<OptionMatcher>,
    }
}

impl CssRule for ScssAtImportPartialExtensionDisallowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        Some(Self {
            disallowed: parse_primary_option_matchers(primary?),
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
                let normalized = extension.to_ascii_lowercase();
                let matches = self
                    .disallowed
                    .iter()
                    .filter(|matcher| matcher.is_match(&normalized))
                    .count();
                for _ in 0..matches {
                    ctx.report(
                        Self::NAME,
                        tree.word_span(id, extension),
                        format!("Unexpected extension \".{extension}\" in imported partial name"),
                    );
                }
            }
        }
    }
}

crate::impl_rule_runner!(ScssAtImportPartialExtensionDisallowedList, run_once);
