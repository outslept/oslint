use oxc_css_parser::ast::{AtRule, Declaration};

use crate::{
    context::LintContext,
    utils::{
        OptionMatcher, at_rule_prelude_span, decl_value_span, for_each_value_token_unit,
        ident_name, parse_option_matchers, parse_primary_strings_lower, parse_unit_ignore_map,
        unit_ignore_map_matches,
    },
};

crate::define_oxstyle_rule! {
    /// Allows only listed units in declaration values and `@media` queries.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/unit-allowed-list>
    ///
    /// ### What it does
    ///
    /// Set to a unit or list of units, matched case-insensitively. Use `"%"` for
    /// percentages; unitless numbers are not checked. `ignoreFunctions` takes names
    /// or `/regex/` patterns; `url()` is always skipped. `ignoreProperties` maps units
    /// to property names or patterns and applies only to declarations. No auto-fix.
    ///
    /// Example: `a { margin: 10rem; }` is disallowed with `["px", "em"]`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a subset of units as a convention. For example, allow only
    /// `rem`, `em`, `%`, `ms` and `deg`.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { width: 100%; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { font-size: 1.2em; }
    /// ```
    "unit-allowed-list", restriction;
        #[derive(Debug, Clone)]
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
            allowed: parse_primary_strings_lower(primary),
            ignore_functions: parse_option_matchers(secondary, "ignoreFunctions"),
            ignore_properties: parse_unit_ignore_map(secondary, "ignoreProperties"),
        }
    }

    fn check_tokens<'a>(
        &self,
        tokens: crate::utils::ValueTokens<'a>,
        prop: Option<&str>,
        ctx: &mut LintContext<'a>,
    ) {
        for_each_value_token_unit(
            tokens,
            &self.ignore_functions,
            /* extend_closing_delims */ true,
            |unit, span| {
                if self.allowed.iter().any(|u| u.eq_ignore_ascii_case(unit)) {
                    return;
                }
                if let Some(p) = prop
                    && unit_ignore_map_matches(&self.ignore_properties, unit, p)
                {
                    return;
                }
                ctx.report(Self::NAME, span, format!("Disallowed unit \"{unit}\""));
            },
        );
    }
}

impl crate::rules::CssRule for UnitAllowedList {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(UnitAllowedList::from_config(primary, secondary_map))
    }

    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        match node.kind() {
            crate::lint::semantic::AstKind::Declaration(decl) => self.check_declaration(decl, ctx),
            crate::lint::semantic::AstKind::AtRule(at_rule) => self.check_at_rule(at_rule, ctx),
            _ => {}
        }
    }
}

crate::impl_rule_runner!(UnitAllowedList, run = [Declaration, AtRule]);

impl UnitAllowedList {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let prop = ident_name(&decl.name);
        let Some(sp) = decl_value_span(ctx.source, decl) else {
            return;
        };
        self.check_tokens(crate::utils::value_tokens(ctx.source, sp), prop, ctx);
    }

    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if !at_rule
            .name
            .span
            .slice(ctx.source)
            .eq_ignore_ascii_case("media")
        {
            return;
        }
        let Some(sp) = at_rule_prelude_span(ctx.source, at_rule) else {
            return;
        };
        self.check_tokens(crate::utils::value_tokens(ctx.source, sp), None, ctx);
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
