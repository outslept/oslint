//! Requires placeholder selectors in `@extend` (`scss/at-extend-no-missing-placeholder`).

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule};

static INTERPOLATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^#\{.+\}").expect("valid regex"));
const MESSAGE: &str = "Expected a placeholder selector (e.g. %placeholder) to be used in @extend";

crate::define_oxstyle_rule! {
    /// Require placeholder selectors in `@extend`.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-extend-no-missing-placeholder/README.md>
    ///
    /// ### What it does
    ///
    /// Reports `@extend` rules that extend a selector other than a `%placeholder`.
    ///
    /// ### Why is this bad?
    ///
    /// Extending a class selector copies its ruleset into the compiled CSS; extending a
    /// placeholder keeps shared styles out of the output.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// p {
    ///   @extend .some-class;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// p {
    ///   @extend %placeholder;
    /// }
    /// ```
    "scss/at-extend-no-missing-placeholder", style;
    #[derive(Debug, Clone)]
    pub struct ScssAtExtendNoMissingPlaceholder;
}

impl CssRule for ScssAtExtendNoMissingPlaceholder {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "extend" {
                continue;
            }
            let param = rule.params.trim();
            if param.starts_with('%') || INTERPOLATION.is_match(param) {
                continue;
            }
            ctx.report(Self::NAME, tree.word_span(id, param), MESSAGE);
        }
    }
}

crate::impl_rule_runner!(ScssAtExtendNoMissingPlaceholder, run_once);
