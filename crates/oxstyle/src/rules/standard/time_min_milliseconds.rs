use oxc_css_parser::ast::Declaration;

use crate::{
    context::LintContext,
    utils::{
        LONGHAND_TIME_PROPERTIES, SHORTHAND_TIME_PROPERTIES, ValueToken, ValueTokenKind,
        decl_value_span, ident_name, is_standard_syntax_value, secondary_has_flag, tokenize_value,
        unprefixed,
    },
};

const DELAY_PROPERTIES: &[&str] = &["animation-delay", "transition-delay"];

crate::define_oxstyle_rule! {
    /// Reports positive animation and transition times below a minimum.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/time-min-milliseconds>
    ///
    /// ### What it does
    ///
    /// Set to a number of milliseconds. Checks `ms` and `s` dimensions and exempts
    /// zero and negative values. Use `ignore: ["delay"]` to skip delay longhands and
    /// check only the first dimension of each comma-separated shorthand item.
    /// Does not fix violations.
    ///
    /// Example: `a { animation-duration: 80ms; }` is reported with a minimum of `100`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, require at least `100` milliseconds,
    /// as shorter transitions and animations cost work for no visible effect.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { animation: 80ms; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { animation: 8s; }
    /// ```
    "time-min-milliseconds", restriction;
        #[derive(Debug, Clone)]
    pub struct TimeMinMilliseconds {
        minimum: f64,
        ignore_delay: bool,
    }
}

impl TimeMinMilliseconds {
    pub fn from_config(
        primary: &serde_json::Value,
        secondary: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Option<Self> {
        Some(Self {
            minimum: primary.as_f64()?,
            ignore_delay: secondary_has_flag(secondary, "ignore", "delay"),
        })
    }
}

fn expected_message(minimum: f64) -> String {
    format!("Too short duration, minimum {minimum} milliseconds")
}

fn get_dimension<'a>(token: &ValueToken<'a>) -> Option<(f64, &'a str)> {
    if !is_standard_syntax_value(token.raw) {
        return None;
    }
    match token.kind {
        ValueTokenKind::Dimension { num_len } => {
            let number = token.raw[..num_len].parse::<f64>().ok()?;
            let unit = &token.raw[num_len..];
            Some((number, unit))
        }
        ValueTokenKind::Number => {
            let number = token.raw.parse::<f64>().ok()?;
            Some((number, ""))
        }
        _ => None,
    }
}

fn is_acceptable(dimension: Option<(f64, &str)>, minimum: f64) -> bool {
    let Some((num_time, unit)) = dimension else {
        return true;
    };
    if num_time <= 0.0 {
        return true;
    }
    if unit.eq_ignore_ascii_case("ms") && num_time < minimum {
        return false;
    }
    if unit.eq_ignore_ascii_case("s") && num_time * 1000.0 < minimum {
        return false;
    }
    true
}

impl crate::rules::CssRule for TimeMinMilliseconds {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        TimeMinMilliseconds::from_config(primary, secondary_map)
    }

    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        self.check_declaration(decl, ctx);
    }
}

crate::impl_rule_runner!(TimeMinMilliseconds, run = [Declaration]);

impl TimeMinMilliseconds {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        let property = unprefixed(&prop.to_ascii_lowercase()).to_ascii_lowercase();
        let is_longhand = LONGHAND_TIME_PROPERTIES.contains(&property.as_str());
        let is_shorthand = SHORTHAND_TIME_PROPERTIES.contains(&property.as_str());
        if !is_longhand && !is_shorthand {
            return;
        }
        let Some(value_span) = decl_value_span(ctx.source, decl) else {
            return;
        };
        let delay_ignored = self.ignore_delay && DELAY_PROPERTIES.contains(&property.as_str());
        let mut time_value_count = 0usize;
        for token in tokenize_value(ctx.source, value_span) {
            let dimension = get_dimension(&token);
            let acceptable = is_acceptable(dimension, self.minimum);
            if is_longhand && !delay_ignored && !acceptable {
                ctx.report(Self::NAME, value_span, expected_message(self.minimum));
            }
            if !is_shorthand {
                continue;
            }
            if dimension.is_some() {
                time_value_count += 1;
            }
            if token.kind == ValueTokenKind::Comma {
                time_value_count = 0;
            }
            if acceptable || (self.ignore_delay && time_value_count != 1) {
                continue;
            }
            ctx.report(Self::NAME, token.span, expected_message(self.minimum));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const MIN_VALUE: u64 = 100;

    #[test]
    fn default_config() {
        let msg = expected_message(MIN_VALUE as f64);
        let pass = vec![
            "a { animation: none; }",
            "a { animation: none, my-animation; }",
            "a { transition: opacity var(--x) var(--y) ease-out }",
            "a { transition-delay: 0.1s; }",
            "a { transition-delay: 0.2s; }",
            "a { -webkit-transition-delay: 0.2s; }",
            "a { tRaNsItIoN-dElAy: 0.2s; }",
            "a { TRANSITION-DELAY: 0.2s; }",
            "a { transition-delay: 3s; }",
            "a { transition-delay: 100ms; }",
            "a { transition-delay: 200ms; }",
            "a { transition-delay: 5000ms; }",
            "a { transition-duration: 0.15s; }",
            "a { -webkit-transition-duration: 0.15s; }",
            "a { transition-duration: 2.8s; }",
            "a { transition-duration: 330ms; }",
            "a { transition-duration: 4700ms; }",
            "a { transition: foo 0.8s linear; }",
            "a { -webkit-transition: foo 0.8s linear; }",
            "a { tRaNsItIoN: foo 0.8s linear; }",
            "a { TRANSITION: foo 0.8s linear; }",
            "a { transition: foo 0.8s ease-in-out 200ms; }",
            "a { transition: foo 0.8s, bar 0.8s; }",
            "a { animation-delay: 0.2s; }",
            "a { -webkit-animation-delay: 0.2s; }",
            "a { animation-delay: 3s; }",
            "a { animation-delay: 200ms; }",
            "a { animation-delay: 5000ms; }",
            "a { animation-duration: 0.15s; }",
            "a { -webkit-animation-duration: 0.15s; }",
            "a { animation-duration: 2.8s; }",
            "a { animation-duration: 330ms; }",
            "a { animation-duration: 4700ms; }",
            "a { animation: foo 0.8s linear; }",
            "a { -webkit-animation: foo 0.8s linear; }",
            "a { animation: foo 0.8s ease-in-out 200ms; }",
            "a { animation: foo 0.8s, bar 0.8s; }",
            "a { animation-delay: -2.5s; }",
            "a { animation-delay: -150ms; }",
            "a { animation-delay: -20ms; }",
            "a { animation: foo 0.8s ease-in-out -20ms; }",
            "a { animation-delay: 0ms; }",
            "a { animation-delay: 0; }",
        ];
        let fail = vec![
            reject(
                "a { transition-delay: 0.006s; }",
                None,
                &msg,
                (1, 23, 1, 29),
            ),
            reject(
                "a { -webkit-transition-delay: 0.006s; }",
                None,
                &msg,
                (1, 31, 1, 37),
            ),
            reject(
                "a { tRaNsItIoN-dElAy: 0.006s; }",
                None,
                &msg,
                (1, 23, 1, 29),
            ),
            reject(
                "a { TRANSITION-DELAY: 0.006s; }",
                None,
                &msg,
                (1, 23, 1, 29),
            ),
            reject(
                "a { transition-delay: 0.006S; }",
                None,
                &msg,
                (1, 23, 1, 29),
            ),
            reject("a { transition-delay: 3ms; }", None, &msg, (1, 23, 1, 26)),
            reject("a { transition-delay: 3MS; }", None, &msg, (1, 23, 1, 26)),
            reject(
                "a { transition-duration: 0.009s; }",
                None,
                &msg,
                (1, 26, 1, 32),
            ),
            reject(
                "a { -webkit-transition-duration: 0.009s; }",
                None,
                &msg,
                (1, 34, 1, 40),
            ),
            reject(
                "a { transition-duration: 80ms; }",
                None,
                &msg,
                (1, 26, 1, 30),
            ),
            reject(
                "a { transition: foo 0.008s linear; }",
                None,
                &msg,
                (1, 21, 1, 27),
            ),
            reject(
                "a { -webkit-transition: foo 0.008s linear; }",
                None,
                &msg,
                (1, 29, 1, 35),
            ),
            reject(
                "a { tRaNsItIoN: foo 0.008s linear; }",
                None,
                &msg,
                (1, 21, 1, 27),
            ),
            reject(
                "a { TRANSITION: foo 0.008s linear; }",
                None,
                &msg,
                (1, 21, 1, 27),
            ),
            reject(
                "a { transition: foo 0.8s ease-in-out 20ms; }",
                None,
                &msg,
                (1, 38, 1, 42),
            ),
            reject(
                "a { transition: foo 0.8s ease 200ms, bar 0.8s ease 20ms; }",
                None,
                &msg,
                (1, 52, 1, 56),
            ),
            reject(
                "a { transition: foo 0.8s ease, bar 30ms ease; }",
                None,
                &msg,
                (1, 36, 1, 40),
            ),
            reject("a { animation-delay: 0.006s; }", None, &msg, (1, 22, 1, 28)),
            reject(
                "a { -webkit-animation-delay: 0.006s; }",
                None,
                &msg,
                (1, 30, 1, 36),
            ),
            reject("a { animation-delay: 3ms; }", None, &msg, (1, 22, 1, 25)),
            reject(
                "a { animation-duration: 0.009s; }",
                None,
                &msg,
                (1, 25, 1, 31),
            ),
            reject(
                "a { -webkit-animation-duration: 0.009s; }",
                None,
                &msg,
                (1, 33, 1, 39),
            ),
            reject(
                "a { animation-duration: 80ms; }",
                None,
                &msg,
                (1, 25, 1, 29),
            ),
            reject(
                "a { animation: foo 0.008s linear; }",
                None,
                &msg,
                (1, 20, 1, 26),
            ),
            reject(
                "a { -webkit-animation: foo 0.008s linear; }",
                None,
                &msg,
                (1, 28, 1, 34),
            ),
            reject(
                "a { animation: foo 0.8s ease-in-out 20ms; }",
                None,
                &msg,
                (1, 37, 1, 41),
            ),
            reject(
                "a { animation: foo 0.8s ease, bar 20ms ease; }",
                None,
                &msg,
                (1, 35, 1, 39),
            ),
            reject(
                "a { animation: foo 0.8s ease 0.1s, bar 0.8s ease 0.01s; }",
                None,
                &msg,
                (1, 50, 1, 55),
            ),
            reject_warnings(
                "a { animation: foo 0.01s ease 0.8s, bar 0.8s ease 0.01s; }",
                None,
                vec![(msg.clone(), (1, 20, 1, 25)), (msg.clone(), (1, 51, 1, 56))],
            ),
        ];
        Tester::new("time-min-milliseconds", json!([MIN_VALUE]), &pass, &fail).test();
    }

    #[test]
    fn ignore_delay() {
        let msg = expected_message(MIN_VALUE as f64);
        let pass = vec![
            "a { animation: none; }",
            "a { animation: none, my-animation; }",
            "a { transition: opacity var(--x) var(--y) ease-out }",
            "a { transition-duration: 0.15s; }",
            "a { -webkit-transition-duration: 0.15s; }",
            "a { transition-delay: 0.006s; }",
            "a { -webkit-transition-delay: 0.006s; }",
            "a { transition-delay: 0.1s; }",
            "a { -webkit-transition-delay: 0.2s; }",
            "a { TRANSITION-DELAY: 0.2s; }",
            "a { TRANSITION-DELAY: 0.006s; }",
            "a { transition: foo 0.8s linear; }",
            "a { -webkit-transition: foo 0.8s linear; }",
            "a { animation-duration: 0.15s; }",
            "a { -webkit-animation-duration: 0.15s; }",
            "a { animation-delay: 0.2s; }",
            "a { -webkit-animation-delay: 0.2s; }",
            "a { animation-delay: 200ms; }",
            "a { animation-delay: 0.006s; }",
            "a { -webkit-animation-delay: 0.006s; }",
            "a { animation: foo 0.8s ease 0.2s, bar 0.7s ease 0.2s; }",
            "a { animation: foo 0.8s ease 0.2s, bar 0.7s ease 20ms; }",
        ];
        let fail = vec![
            reject(
                "a { transition-duration: 0.009s; }",
                None,
                &msg,
                (1, 26, 1, 32),
            ),
            reject(
                "a { -webkit-transition-duration: 0.009s; }",
                None,
                &msg,
                (1, 34, 1, 40),
            ),
            reject(
                "a { transition-duration: 80ms; }",
                None,
                &msg,
                (1, 26, 1, 30),
            ),
            reject(
                "a { transition: foo 0.008s linear; }",
                None,
                &msg,
                (1, 21, 1, 27),
            ),
            reject(
                "a { -webkit-transition: foo 0.008s linear; }",
                None,
                &msg,
                (1, 29, 1, 35),
            ),
            reject(
                "a { animation-duration: 0.009s; }",
                None,
                &msg,
                (1, 25, 1, 31),
            ),
            reject(
                "a { -webkit-animation-duration: 0.009s; }",
                None,
                &msg,
                (1, 33, 1, 39),
            ),
            reject(
                "a { animation-duration: 80ms; }",
                None,
                &msg,
                (1, 25, 1, 29),
            ),
            reject(
                "a { animation: foo 0.8s ease 0.2s, bar 20ms ease 0.2s; }",
                None,
                &msg,
                (1, 40, 1, 44),
            ),
            reject_warnings(
                "a { animation: foo 0.01s ease 0.8s, bar 20ms ease 0.01s; }",
                None,
                vec![(msg.clone(), (1, 20, 1, 25)), (msg.clone(), (1, 41, 1, 45))],
            ),
        ];
        Tester::new(
            "time-min-milliseconds",
            json!([MIN_VALUE, {"ignore": ["delay"]}]),
            &pass,
            &fail,
        )
        .test();
    }
}
