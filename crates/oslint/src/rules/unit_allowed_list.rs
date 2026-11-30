use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, ValueTokenKind, at_rule_prelude_span, decl_value_span, ident_name,
        is_standard_syntax_value, options_matches, parse_option_matchers, tokenize_value,
    },
};
use oxc_css_parser::{
    Span,
    ast::{AtRule, Declaration},
};

fn strings_lower(v: &serde_json::Value) -> Vec<String> {
    match v {
        serde_json::Value::String(s) => vec![s.to_ascii_lowercase()],
        serde_json::Value::Array(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.to_ascii_lowercase()))
            .collect(),
        _ => vec![],
    }
}

fn parse_ignore_map(
    secondary: Option<&serde_json::Map<String, serde_json::Value>>,
    key: &str,
) -> Vec<(String, Vec<OptionMatcher>)> {
    let Some(obj) = secondary
        .and_then(|m| m.get(key))
        .and_then(|v| v.as_object())
    else {
        return vec![];
    };
    let mut out = Vec::new();
    for (unit, val) in obj {
        let mut ms = Vec::new();
        match val {
            serde_json::Value::String(s) => ms.push(OptionMatcher::parse(s)),
            serde_json::Value::Array(items) => {
                for it in items {
                    if let Some(s) = it.as_str() {
                        ms.push(OptionMatcher::parse(s));
                    }
                }
            }
            _ => {}
        }
        out.push((unit.to_ascii_lowercase(), ms));
    }
    out
}

crate::define_stx_lint! {
    /// Allows only listed units in declaration values and `@media` queries.
    ///
    /// Set to a unit or list of units, matched case-insensitively. Use `"%"` for
    /// percentages; unitless numbers are not checked. `ignoreFunctions` takes names
    /// or `/regex/` patterns; `url()` is always skipped. `ignoreProperties` maps units
    /// to property names or patterns and applies only to declarations. No auto-fix.
    ///
    /// Example: `a { margin: 10rem; }` is disallowed with `["px", "em"]`.
    "unit-allowed-list", restriction;
    pub struct UnitAllowedList {
        allowed: Vec<String>,
        ignore_functions: Vec<OptionMatcher>,
        ignore_properties: Vec<(String, Vec<OptionMatcher>)>,
    }
}

impl UnitAllowedList {
    pub fn from_config(
        primary: &serde_json::Value,
        secondary: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Self {
        Self {
            allowed: strings_lower(primary),
            ignore_functions: parse_option_matchers(secondary, "ignoreFunctions"),
            ignore_properties: parse_ignore_map(secondary, "ignoreProperties"),
        }
    }

    fn property_ignores(&self, unit: &str, prop: &str) -> bool {
        let lower = unit.to_ascii_lowercase();
        self.ignore_properties
            .iter()
            .filter(|(u, _)| *u == lower)
            .any(|(_, ms)| options_matches(ms, prop))
    }

    fn check_tokens<'a>(
        &self,
        tokens: &[crate::utils::ValueToken<'a>],
        prop: Option<&str>,
        ctx: &mut LintContext<'a>,
    ) {
        let mut depth = 0usize;
        let mut skip_from: Option<usize> = None;
        for (i, token) in tokens.iter().enumerate() {
            match token.kind {
                ValueTokenKind::Function => {
                    depth += 1;
                    if skip_from.is_none() {
                        let name = token
                            .raw
                            .strip_suffix('(')
                            .unwrap_or(token.raw)
                            .to_ascii_lowercase();
                        if name == "url" || options_matches(&self.ignore_functions, &name) {
                            skip_from = Some(depth);
                        }
                    }
                }
                ValueTokenKind::CloseParen => {
                    depth = depth.saturating_sub(1);
                    if skip_from.is_some_and(|f| depth < f) {
                        skip_from = None;
                    }
                }
                _ if token.raw == "(" => {
                    depth += 1;
                }
                _ if skip_from.is_some() => {}
                ValueTokenKind::Dimension { num_len } => {
                    if !is_standard_syntax_value(token.raw) {
                        continue;
                    }
                    // postcss-value-parser words run on into adjacent closing braces, e.g. `2rem}`.
                    let mut span = token.span;
                    for next in &tokens[i + 1..] {
                        if next.span.start != span.end || !matches!(next.raw, "}" | "]") {
                            break;
                        }
                        span.end = next.span.end;
                    }
                    self.check_unit(&token.raw[num_len..], span, num_len, prop, ctx);
                }
                ValueTokenKind::Percentage => {
                    if !is_standard_syntax_value(token.raw) {
                        continue;
                    }
                    self.check_percent(token.span, prop, ctx);
                }
                _ => {}
            }
        }
    }

    fn check_unit<'a>(
        &self,
        unit: &str,
        span: Span,
        num_len: usize,
        prop: Option<&str>,
        ctx: &mut LintContext<'a>,
    ) {
        if self.allowed.iter().any(|u| u.eq_ignore_ascii_case(unit)) {
            return;
        }
        if let Some(p) = prop
            && self.property_ignores(unit, p)
        {
            return;
        }
        ctx.report(
            self.name(),
            Span {
                start: span.start + num_len as u32,
                end: span.end,
            },
            format!("Disallowed unit \"{unit}\""),
        );
    }

    fn check_percent<'a>(&self, span: Span, prop: Option<&str>, ctx: &mut LintContext<'a>) {
        if self.allowed.iter().any(|u| u == "%") {
            return;
        }
        if let Some(p) = prop
            && self.property_ignores("%", p)
        {
            return;
        }
        ctx.report(
            self.name(),
            Span {
                start: span.end - 1,
                end: span.end,
            },
            "Disallowed unit \"%\"".to_string(),
        );
    }
}

impl Rule for UnitAllowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let prop = ident_name(&decl.name);
        let Some(sp) = decl_value_span(ctx.source, decl) else {
            return;
        };
        let tokens = tokenize_value(ctx.source, sp);
        self.check_tokens(&tokens, prop, ctx);
    }

    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if !at_rule.name.name.eq_ignore_ascii_case("media") {
            return;
        }
        let Some(sp) = at_rule_prelude_span(ctx.source, at_rule) else {
            return;
        };
        let tokens = tokenize_value(ctx.source, sp);
        self.check_tokens(&tokens, None, ctx);
    }
}

#[cfg(test)]
mod tests {
    use crate::tester::{Tester, reject};
    use serde_json::json;

    fn rejected(unit: &str) -> String {
        format!("Disallowed unit \"{unit}\"")
    }

    #[test]
    fn array_primary() {
        let pass = vec![
            "a { line-height: 1; }",
            "a { color: #000; }",
            "a { font-size: 14px; }",
            "a { font-size: 14pX; }",
            "a { font-size: 14PX; }",
            "a { font-size: 1.2em; }",
            "a { font-size: .5em; }",
            "a { font-size: 0.5em; }",
            "a { margin: 0 10em 5em 2px; }",
            "a { background-position: top right, 10px 20px; }",
            "a { top: calc(10em - 3em); }",
            "a { top: calc(10em*3); }",
            "a { background-image: linear-gradient(to right, white calc(100px - 50em), silver); }",
            "a { width: /* 100pc */ 1em; }",
            "a::before { content: \"10%\"}",
            "a { font-size: $fs10%; }",
            "a { font-size: --some-fs-10rem; }",
            "a { background-url: url(10vmin); }",
            "a { background-url: uRl(10vmin); }",
            "a { background-url: URL(10vmin); }",
            "a { margin10rem: 10em; }",
            "a10rem { margin: 10em; }",
            "#a10rem { margin: 10em; }",
            ".a10rem { margin: 10em; }",
            "input[type=10rem] { margin: 10em; }",
            "a:hover10rem { margin: 10em; }",
            "a::before10rem { margin: 10em; }",
            "a { margin: calc(100px - #{margin * 2}); }",
            "@media (min-width: 10em) {}",
            "@media (min-width: 10px)\n  and (max-width: 20em) {}",
        ];
        let fail = vec![
            reject("a { font-size: 80%; }", None, rejected("%"), (1, 18, 1, 19)),
            reject(
                "a { width: 100vmin; }",
                None,
                rejected("vmin"),
                (1, 15, 1, 19),
            ),
            reject(
                "a { width: 100vMiN; }",
                None,
                rejected("vMiN"),
                (1, 15, 1, 19),
            ),
            reject(
                "a { width: 100VMIN; }",
                None,
                rejected("VMIN"),
                (1, 15, 1, 19),
            ),
            reject(
                "a { line-height: .1rem; }",
                None,
                rejected("rem"),
                (1, 20, 1, 23),
            ),
            reject(
                "a { line-height: 0.1rem; }",
                None,
                rejected("rem"),
                (1, 21, 1, 24),
            ),
            reject(
                "a { border-left: 1rem solid #ccc; }",
                None,
                rejected("rem"),
                (1, 19, 1, 22),
            ),
            reject("a { margin: 0 20%; }", None, rejected("%"), (1, 17, 1, 18)),
            reject(
                "a { margin: 0 0 0 20rem; }",
                None,
                rejected("rem"),
                (1, 21, 1, 24),
            ),
            reject(
                "a { background-position: top right, 1em 5rem; }",
                None,
                rejected("rem"),
                (1, 42, 1, 45),
            ),
            reject(
                "a { top: calc(2vh*3); }",
                None,
                rejected("vh"),
                (1, 16, 1, 18),
            ),
            reject(
                "a { top: calc(100px - 30vh); }",
                None,
                rejected("vh"),
                (1, 25, 1, 27),
            ),
            reject(
                "a { background-image: linear-gradient(to right, white calc(100px - 5vmin), silver); }",
                None,
                rejected("vmin"),
                (1, 69, 1, 73),
            ),
            reject(
                "a { margin: calc(100px - #{$margin * 2rem}); }",
                None,
                rejected("rem"),
                (1, 39, 1, 43),
            ),
            reject(
                "@media (min-width: 13rem) {}",
                None,
                rejected("rem"),
                (1, 22, 1, 25),
            ),
            reject(
                "@media (min-width: 10em)\n  and (max-width: 20rem) {}",
                None,
                rejected("rem"),
                (2, 21, 2, 24),
            ),
            reject(
                "@media (width < 10.01REM) {}",
                None,
                rejected("REM"),
                (1, 22, 1, 25),
            ),
            reject(
                "a { width: calc(10px + 10%) }",
                None,
                rejected("%"),
                (1, 26, 1, 27),
            ),
        ];

        Tester::new("unit-allowed-list", json!(["px", "em"]), &pass, &fail).test();
    }

    #[test]
    fn string_primary() {
        let pass = vec!["a { line-height: 1px; }"];
        let fail = vec![reject(
            "a { line-height: 1em; }",
            None,
            rejected("em"),
            (1, 19, 1, 21),
        )];

        Tester::new("unit-allowed-list", json!("px"), &pass, &fail).test();
    }

    #[test]
    fn ignore_properties() {
        let pass = vec![
            "a { line-height: 0.1rem; }",
            "a { line-height: 0.1rEm; }",
            "a { margin: 0 20rem; }",
            "a { margin: 0 0 0 20reM; }",
            "a { width: 100%; }",
            "a { height: 50%; }",
            "a { border: 1rem solid purple; }",
            "a { border-bottom-width: 6rem; }",
        ];
        let fail = vec![
            reject("a { font-size: 80%; }", None, rejected("%"), (1, 18, 1, 19)),
            reject(
                "a { background-image: linear-gradient(to right, white calc(100px - 5rem), silver); }",
                None,
                rejected("rem"),
                (1, 69, 1, 72),
            ),
            reject(
                "a { -moz-border-radius-topright: 40rem; }",
                None,
                rejected("rem"),
                (1, 36, 1, 39),
            ),
        ];

        Tester::new(
            "unit-allowed-list",
            json!([
                ["px", "em"],
                {
                    "ignoreProperties": {
                        "rem": ["line-height", "margin", "/^border/"],
                        "%": ["width", "height"]
                    }
                }
            ]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_properties_regex_and_string() {
        let pass = vec![
            "a { border: 1rem solid purple; }",
            "a { border-bottom-width: 6rem; }",
        ];
        let fail = vec![reject(
            "a { font-size: 80%; }",
            None,
            rejected("%"),
            (1, 18, 1, 19),
        )];

        Tester::new(
            "unit-allowed-list",
            json!([
                ["px", "em"],
                {
                    "ignoreProperties": {
                        "rem": ["line-height", "margin", "/^border/"],
                        "%": "width"
                    }
                }
            ]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_functions_array() {
        let pass = vec![
            "a { border: 1em solid hsl(20deg 0% 20% / 80%); }",
            "a { color: rgba(50 50 50 / 30%) }",
            "a { background: linear-gradient(180deg, red, blue); }",
        ];
        let fail = vec![
            reject(
                "a { border: 1em solid hsla(162deg, 51, 35, 0.8); }",
                None,
                rejected("deg"),
                (1, 31, 1, 34),
            ),
            reject(
                "a { width: calc(10em + 10%); }",
                None,
                rejected("%"),
                (1, 26, 1, 27),
            ),
            reject(
                "a { border: 1rem solid rgb(0, 0, 0) }",
                None,
                rejected("rem"),
                (1, 14, 1, 17),
            ),
        ];

        Tester::new(
            "unit-allowed-list",
            json!(["em", { "ignoreFunctions": ["hsl", "/^rgb/", "/-gradient$/"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_functions_string() {
        let pass = vec!["a { border: 1em solid hsl(20deg 0% 20% / 80%); }"];
        let fail = vec![reject(
            "a { border: 1em solid hsla(162deg, 51, 35, 0.8); }",
            None,
            rejected("deg"),
            (1, 31, 1, 34),
        )];

        Tester::new(
            "unit-allowed-list",
            json!(["em", { "ignoreFunctions": "hsl" }]),
            &pass,
            &fail,
        )
        .test();
    }
}
