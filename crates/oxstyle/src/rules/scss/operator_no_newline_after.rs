//! Disallows a newline after operators (`scss/operator-no-newline-after`).

use serde_json::Value;

use super::common::tree;
use super::operator_no_unspaced::operator_sites;
use crate::{context::LintContext, rules::CssRule, utils::is_js_whitespace};

crate::define_oxstyle_rule! {
    /// Disallow a newline after operators.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/operator-no-newline-after/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow linebreaks after Sass operators. This rule checks math operators (`+`, `-`,
    /// `/`, `*`, `%`) and comparison operators (`>`, `<`, `!=`, `==`, `>=`, `<=`).
    ///
    /// ### Why is this bad?
    ///
    /// A line break after an operator hides the continuation and can change how a Sass
    /// expression is grouped.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a { width: 10 +
    /// 1; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a {
    ///   width: str- // not a math operator, ignored
    ///     some;
    /// }
    /// ```
    "scss/operator-no-newline-after", style;
    #[derive(Debug, Clone)]
    pub struct ScssOperatorNoNewlineAfter;
}

impl CssRule for ScssOperatorNoNewlineAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        let bytes = source.as_bytes();
        for site in operator_sites(&tree) {
            let mut index = site.end as usize;
            let limit = site.segment_end as usize;
            let mut newline = false;
            while index < limit && is_js_whitespace(bytes[index] as char) {
                if bytes[index] == b'\n' {
                    newline = true;
                    break;
                }
                index += 1;
            }
            if newline {
                ctx.report(
                    Self::NAME,
                    oxc_css_parser::Span {
                        start: site.start,
                        end: site.end,
                    },
                    format!("Unexpected newline after \"{}\"", site.symbol),
                );
            }
        }
    }
}

crate::impl_rule_runner!(ScssOperatorNoNewlineAfter, run_once);
