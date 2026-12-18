//! Controls `$variables` as media feature values (`scss/media-feature-value-dollar-variable`).

use regex::Regex;
use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule, utils::secondary_has_flag};

crate::define_oxstyle_rule! {
    /// Require or disallow dollar variables as media feature values.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/media-feature-value-dollar-variable/README.md>
    ///
    /// ### What it does
    ///
    /// Require a media feature value be a `$`-variable or disallow `$`-variables in media
    /// feature values.
    ///
    /// ### Why is this bad?
    ///
    /// Mixing `$variables` and literal values in media features makes breakpoint definitions
    /// inconsistent.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @media (max-width: 300px) { b { color: red; } }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @media ( max-width: $var ) {b { color: red; }}
    /// ```
    "scss/media-feature-value-dollar-variable", style;
    #[derive(Debug, Clone)]
    pub struct ScssMediaFeatureValueDollarVariable {
        always: bool,
        ignore_keywords: bool,
    }
}

impl CssRule for ScssMediaFeatureValueDollarVariable {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self {
            always,
            ignore_keywords: secondary_has_flag(
                secondary.and_then(Value::as_object),
                "ignore",
                "keywords",
            ),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let value_re = Regex::new(r":([^)]+)\)").expect("valid regex");
        let variable_re = Regex::new(r"^(?:\w+\.)?\$[\w-]+$").expect("valid regex");
        let interpolation_re = Regex::new(r"^#\{\s*(?:\w+\.)?\$\w+\s*\}$").expect("valid regex");
        let keyword_re = Regex::new(r"^[a-z][a-z\d-]*$").expect("valid regex");
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "media" {
                continue;
            }
            for caps in value_re.captures_iter(rule.params) {
                let Some(value) = caps.get(1).map(|m| m.as_str().trim()) else {
                    continue;
                };
                if self.ignore_keywords && keyword_re.is_match(value) {
                    continue;
                }
                if self.always && !(variable_re.is_match(value) || interpolation_re.is_match(value))
                {
                    ctx.report(
                        Self::NAME,
                        tree.word_span(id, value),
                        "Expected a dollar-variable (e.g. $var) to be used as a media feature value",
                    );
                } else if !self.always && value.contains('$') {
                    ctx.report(
                        Self::NAME,
                        tree.word_span(id, value),
                        "Unexpected dollar-variable as a media feature value",
                    );
                }
            }
        }
    }
}

crate::impl_rule_runner!(ScssMediaFeatureValueDollarVariable, run_once);
