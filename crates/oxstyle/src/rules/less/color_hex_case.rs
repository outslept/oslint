//! Specifies lowercase or uppercase hexadecimal colors in Less variables
//! (`less/color-hex-case`).

use serde_json::Value;

use super::common::{hex_words_in_value, is_standard_syntax_at_rule, is_valid_variable, tree};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Specify lowercase or uppercase for hexadecimal colors in Less variables.
    ///
    /// Reference: <https://github.com/stylelint-less/stylelint-less/blob/main/packages/stylelint-less/src/rules/color-hex-case/README.md>
    ///
    /// ### What it does
    ///
    /// Specifies lowercase or uppercase for hex colors in Less variables. The primary option is
    /// `lower` or `upper`.
    ///
    /// ### Why is this bad?
    ///
    /// Mixed hex case in Less variables makes values inconsistent and harder to compare.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```less
    /// @color: #FFF;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```less
    /// @color: #fff;
    /// ```
    "less/color-hex-case", style;
    #[derive(Debug, Clone)]
    pub struct LessColorHexCase {
        upper: bool,
    }
}

impl CssRule for LessColorHexCase {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let upper = match primary?.as_str()? {
            "lower" => false,
            "upper" => true,
            _ => return None,
        };
        Some(Self { upper })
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
                let Some(hex) = hex_prefix(word) else {
                    continue;
                };
                let expected = if self.upper {
                    hex.to_ascii_uppercase()
                } else {
                    hex.to_ascii_lowercase()
                };
                if hex == expected {
                    continue;
                }
                ctx.report(
                    Self::NAME,
                    tree.word_span(id, hex),
                    format!("Expected \"{hex}\" to be \"{expected}\""),
                );
            }
        }
    }
}

crate::impl_rule_runner!(LessColorHexCase, run_once);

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
    fn lower_and_upper() {
        Tester::new(
            LessColorHexCase::NAME,
            json!(["lower"]),
            ["@a: #fff;", "@a: #ffffff;"],
            [reject_message(
                "@a: #FFF;",
                None,
                "Expected \"#FFF\" to be \"#fff\"",
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
        Tester::new(
            LessColorHexCase::NAME,
            json!(["upper"]),
            ["@a: #FFF;", "@a: #FFFFFF;"],
            [reject_message(
                "@a: #fff;",
                None,
                "Expected \"#fff\" to be \"#FFF\"",
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
