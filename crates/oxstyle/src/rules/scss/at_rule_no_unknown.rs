//! Disallows unknown at-rules while allowing Sass at-rules (`scss/at-rule-no-unknown`).

use serde_json::Value;

use super::common::tree;
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{options_matches, parse_option_matchers, reference::AT_KEYWORDS},
};

const SASS_AT_RULES: &[&str] = &[
    "at-root", "content", "debug", "each", "else", "else if", "error", "extend", "for", "forward",
    "function", "if", "import", "include", "media", "mixin", "return", "use", "warn", "while",
];

crate::define_oxstyle_rule! {
    /// Disallow unknown at-rules, allowing Sass directives.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-rule-no-unknown/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow unknown at-rules. Should be used **instead of** Stylelint's
    /// [at-rule-no-unknown](https://stylelint.io/user-guide/rules/at-rule-no-unknown).
    ///
    /// ### Why is this bad?
    ///
    /// An unknown at-rule is usually a typo. Checking with Sass directives avoids false
    /// positives on `@if`, `@extend`, and similar syntax while still catching missing at-rules.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @unknown {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @function foo () {}
    /// ```
    "scss/at-rule-no-unknown", correctness;
    #[derive(Debug, Clone)]
    pub struct ScssAtRuleNoUnknown {
        ignore_at_rules: Vec<crate::utils::OptionMatcher>,
    }
}

impl CssRule for ScssAtRuleNoUnknown {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        Some(Self {
            ignore_at_rules: parse_option_matchers(
                secondary.and_then(Value::as_object),
                "ignoreAtRules",
            ),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            let name = rule.name;
            if SASS_AT_RULES.contains(&name)
                || name.eq_ignore_ascii_case("charset")
                || is_known_at_rule(name)
                || options_matches(&self.ignore_at_rules, name)
            {
                continue;
            }
            let at_span = tree.nodes[id]
                .at_rule()
                .map_or(tree.nodes[id].range, |rule| {
                    let end = rule.name_span.end;
                    oxc_css_parser::Span {
                        start: end.saturating_sub(name.len() as u32 + 1),
                        end,
                    }
                });
            ctx.report(
                Self::NAME,
                at_span,
                format!("Unexpected unknown at-rule \"@{name}\""),
            );
        }
    }
}

fn is_known_at_rule(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.first() == Some(&b'-') {
        let mut i = 1;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            i += 1;
        }
        if i > 1 && bytes.get(i) == Some(&b'-') {
            return true;
        }
    }
    AT_KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(name))
}

crate::impl_rule_runner!(ScssAtRuleNoUnknown, run_once);
