//! Disallows hexadecimal colors in Less variables (`less/color-no-hex`).

use serde_json::Value;

use super::common::{hex_words_in_value, is_standard_syntax_at_rule, is_valid_variable, tree};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow hexadecimal colors in Less variables.
    ///
    /// Reference: <https://github.com/stylelint-less/stylelint-less/blob/main/packages/stylelint-less/src/rules/color-no-hex/README.md>
    ///
    /// ### What it does
    ///
    /// Reports hexadecimal colors in Less variable values.
    ///
    /// ### Why is this bad?
    ///
    /// Hex literals bypass the project's color variables and make a palette harder to change.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```less
    /// @color: #fff;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```less
    /// @color: white;
    /// ```
    "less/color-no-hex", restriction;
    #[derive(Debug, Clone)]
    pub struct LessColorNoHex;
}

impl CssRule for LessColorNoHex {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if is_standard_syntax_at_rule(&rule) {
                continue;
            }
            if !is_valid_variable(&rule) {
                ctx.report(
                    Self::NAME,
                    tree.word_span(id, rule.name),
                    format!("invalid variable \"{}\"", rule.name),
                );
                continue;
            }
            for (_, word) in hex_words_in_value(source, rule.params_span) {
                if let Some(hex) = hex_prefix(word) {
                    ctx.report(
                        Self::NAME,
                        tree.word_span(id, hex),
                        format!("Unexpected hex color \"{hex}\""),
                    );
                }
            }
        }
    }
}

crate::impl_rule_runner!(LessColorNoHex, run_once);

fn hex_prefix(word: &str) -> Option<&str> {
    let rest = word.strip_prefix('#')?;
    let end = rest
        .bytes()
        .position(|b| !b.is_ascii_alphanumeric())
        .unwrap_or(rest.len());
    (end > 0).then(|| &word[..end + 1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject_message};
    use serde_json::json;

    #[test]
    fn rejects_hex() {
        Tester::new(
            LessColorNoHex::NAME,
            json!([true]),
            ["@a: red;"],
            [reject_message(
                "@a: #fff;",
                None,
                "Unexpected hex color \"#fff\"",
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
