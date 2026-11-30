use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, ValueTokenKind, at_rule_prelude_span, decl_value_span, ident_name,
        is_unicode_range_descriptor, media_feature_groups, options_matches, parse_option_matchers,
        tokenize_value,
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
    /// Disallows listed units in declaration values and media feature values.
    ///
    /// Set to a unit or list of units, matched case-insensitively; use `"%"` for
    /// percentages. `ignoreFunctions` skips matching functions in declarations.
    /// `ignoreProperties` and `ignoreMediaFeatureNames` map units to the names or
    /// `/regex/` patterns to exempt in declarations and media queries, respectively.
    /// Skips `@font-face` `unicode-range` descriptors. Does not fix violations.
    ///
    /// Example: `@media (min-width: 10px) {}` is disallowed when `"px"` is listed.
    "unit-disallowed-list", restriction;
    pub struct UnitDisallowedList {
        disallowed: Vec<String>,
        ignore_functions: Vec<OptionMatcher>,
        ignore_properties: Vec<(String, Vec<OptionMatcher>)>,
        ignore_media: Vec<(String, Vec<OptionMatcher>)>,
    }
}

impl UnitDisallowedList {
    pub fn from_config(
        primary: &serde_json::Value,
        secondary: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Self {
        Self {
            disallowed: strings_lower(primary),
            ignore_functions: parse_option_matchers(secondary, "ignoreFunctions"),
            ignore_properties: parse_ignore_map(secondary, "ignoreProperties"),
            ignore_media: parse_ignore_map(secondary, "ignoreMediaFeatureNames"),
        }
    }

    fn is_disallowed(&self, unit: &str) -> bool {
        self.disallowed.iter().any(|u| u.eq_ignore_ascii_case(unit))
    }

    fn property_ignores(&self, unit: &str, prop: &str) -> bool {
        let lower = unit.to_ascii_lowercase();
        self.ignore_properties
            .iter()
            .filter(|(u, _)| *u == lower)
            .any(|(_, ms)| options_matches(ms, prop))
    }

    fn media_ignores(&self, unit: &str, name: &str) -> bool {
        let lower = unit.to_ascii_lowercase();
        self.ignore_media
            .iter()
            .filter(|(u, _)| *u == lower)
            .any(|(_, ms)| options_matches(ms, name))
    }

    fn check_tokens<'a>(
        &self,
        tokens: &[crate::utils::ValueToken<'a>],
        prop: &str,
        ctx: &mut LintContext<'a>,
    ) {
        let mut depth = 0usize;
        let mut skip_from: Option<usize> = None;
        for token in tokens {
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
                    let unit = &token.raw[num_len..];
                    if !self.is_disallowed(unit) || self.property_ignores(unit, prop) {
                        continue;
                    }
                    ctx.report(
                        self.name(),
                        Span {
                            start: token.span.start + num_len as u32,
                            end: token.span.end,
                        },
                        format!("Disallowed unit \"{unit}\""),
                    );
                }
                ValueTokenKind::Percentage
                    if self.is_disallowed("%") && !self.property_ignores("%", prop) =>
                {
                    ctx.report(
                        self.name(),
                        Span {
                            start: token.span.end - 1,
                            end: token.span.end,
                        },
                        "Disallowed unit \"%\"".to_string(),
                    );
                }
                _ => {}
            }
        }
    }

    fn check_media_prelude_span<'a>(&self, sp: Span, ctx: &mut LintContext<'a>) {
        let params = ctx.slice(sp);
        for group in media_feature_groups(params) {
            let name = params[group.name_start..group.name_end].to_ascii_lowercase();
            let mut dimensions = group.dimensions.into_iter().peekable();
            for (start, end) in group.values {
                while dimensions.peek().is_some_and(|d| d.0 < start) {
                    dimensions.next();
                }
                let unit_start = if dimensions.peek().is_some_and(|d| d.0 == start) {
                    dimensions.next().unwrap().2
                } else if params.as_bytes()[end - 1] == b'%' {
                    end - 1
                } else {
                    continue;
                };
                let unit = &params[unit_start..end];
                if !self.is_disallowed(unit) || self.media_ignores(unit, &name) {
                    continue;
                }
                ctx.report(
                    self.name(),
                    Span {
                        start: sp.start + unit_start as u32,
                        end: sp.start + end as u32,
                    },
                    format!("Disallowed unit \"{unit}\""),
                );
            }
        }
    }
}

impl Rule for UnitDisallowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(
        &self,
        ast: &'a oxc_css_parser::ast::Stylesheet<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if !ast.statements.is_empty() {
            return;
        }
        let s = ctx.source.trim_start();
        if s.len() >= 6 && s[..6].eq_ignore_ascii_case("@media") {
            let leading = ctx.source.len() - s.len();
            let prelude_start = leading + 6;
            let prelude_end = ctx.source[prelude_start..]
                .find(['{', ';'])
                .map_or(ctx.source.len(), |i| prelude_start + i);
            if prelude_start < prelude_end {
                self.check_media_prelude_span(
                    Span {
                        start: prelude_start as u32,
                        end: prelude_end as u32,
                    },
                    ctx,
                );
            }
        }
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        if is_unicode_range_descriptor(prop, &ctx.ancestors) {
            return;
        }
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
        self.check_media_prelude_span(sp, ctx);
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
            "a { top: 0; left: 0; }",
            "a { font-size: 100%; }",
            "a { line-height: 1.2rem; }",
            "a { line-height: 1.2rEm; }",
            "a { line-height: 1.2REM; }",
            "a { font-size: .5rem; }",
            "a { font-size: 0.5rem; }",
            "a { margin: 0 10em 5rem 2in; }",
            "a { background-position: top right, 1em 5vh; }",
            "a { top: calc(10em - 3em); }",
            "a { top: calc(10em*2rem); }",
            "a { background-image: linear-gradient(to right, white calc(100% - 50em), silver); }",
            "a { width: /* 100px */ 1em; }",
            "a::before { content: \"10px\"}",
            "a { font-size: $fs10px; }",
            "a { font-size: --some-fs-10px; }",
            "a { background-url: url(10vmin); }",
            "a { background-url: uRl(10vmin); }",
            "a { background-url: URL(10vmin); }",
            "a { margin10px: 10em; }",
            "a10px { margin: 10em; }",
            "#a10px { margin: 10em; }",
            ".a10px { margin: 10em; }",
            "input[type=10px] { margin: 10em; }",
            "a:hover10px { margin: 10em; }",
            "a::before10px { margin: 10em; }",
            "a { margin: calc(100% - #{margin * 2}); }",
            "@media (min-width: 10em) {}",
            "@media (min-width: 10em)\n  and (max-width: 20em) {}",
            "@font-face { unicode-range: U+0100-024F; }",
        ];
        let fail = vec![
            reject(
                "a { font-size: 13px; }",
                None,
                rejected("px"),
                (1, 18, 1, 20),
            ),
            reject(
                "a { font-size: 13pX; }",
                None,
                rejected("pX"),
                (1, 18, 1, 20),
            ),
            reject(
                "a { font-size: 13PX; }",
                None,
                rejected("PX"),
                (1, 18, 1, 20),
            ),
            reject(
                "a { width: 100vmin; }",
                None,
                rejected("vmin"),
                (1, 15, 1, 19),
            ),
            reject(
                "a { line-height: .1px; }",
                None,
                rejected("px"),
                (1, 20, 1, 22),
            ),
            reject(
                "a { line-height: 0.1px; }",
                None,
                rejected("px"),
                (1, 21, 1, 23),
            ),
            reject(
                "a { border-left: 1px solid #ccc; }",
                None,
                rejected("px"),
                (1, 19, 1, 21),
            ),
            reject(
                "a { margin: 0 20px; }",
                None,
                rejected("px"),
                (1, 17, 1, 19),
            ),
            reject(
                "a { margin: 0 0 0 20px; }",
                None,
                rejected("px"),
                (1, 21, 1, 23),
            ),
            reject(
                "a { background-position: top right, 1em 5px; }",
                None,
                rejected("px"),
                (1, 42, 1, 44),
            ),
            reject(
                "a { top: calc(100px - 30vh); }",
                None,
                rejected("px"),
                (1, 18, 1, 20),
            ),
            reject(
                "a { top: calc(100px*2); }",
                None,
                rejected("px"),
                (1, 18, 1, 20),
            ),
            reject(
                "a { background-image: linear-gradient(to right, white calc(100vh - 5vmin), silver); }",
                None,
                rejected("vmin"),
                (1, 69, 1, 73),
            ),
            reject(
                "a { margin: calc(100% - #{$margin * 2px}); }",
                None,
                rejected("px"),
                (1, 38, 1, 40),
            ),
            reject(
                "@media (min-width: 13px) {}",
                None,
                rejected("px"),
                (1, 22, 1, 24),
            ),
            reject(
                "@media (min-width: 10em)\n  and (max-width: 20px) {}",
                None,
                rejected("px"),
                (2, 21, 2, 23),
            ),
            reject(
                "@media (width < 10.01px) {}",
                None,
                rejected("px"),
                (1, 22, 1, 24),
            ),
            reject(
                "@font-face { color: U+0100-024F; }",
                None,
                rejected("F"),
                (1, 31, 1, 32),
            ),
            reject(
                "a { unicode-range: U+0100-024F; }",
                None,
                rejected("F"),
                (1, 30, 1, 31),
            ),
        ];

        Tester::new(
            "unit-disallowed-list",
            json!(["px", "vmin", "f"]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn string_primary() {
        let pass = vec!["a { line-height: 1em; }"];
        let fail = vec![reject(
            "a { line-height: 1px; }",
            None,
            rejected("px"),
            (1, 19, 1, 21),
        )];

        Tester::new("unit-disallowed-list", json!("px"), &pass, &fail).test();
    }

    #[test]
    fn ignore_properties() {
        let pass = vec![
            "a { font-size: 13px; }",
            "a { font-size: 13pX; }",
            "a { margin: 0 20px; }",
            "a { margin: 0 0 0 20Px; }",
            "a { width: 100vmin; }",
            "a { height: 99vmIn; }",
            "a { border: 1px solid purple; }",
            "a { border-bottom-width: 6px; }",
        ];
        let fail = vec![
            reject(
                "a { line-height: .1px; }",
                None,
                rejected("px"),
                (1, 20, 1, 22),
            ),
            reject(
                "a { background-image: linear-gradient(to right, white calc(100vh - 5vmin), silver); }",
                None,
                rejected("vmin"),
                (1, 69, 1, 73),
            ),
            reject(
                "a { -moz-border-radius-topright: 40px; }",
                None,
                rejected("px"),
                (1, 36, 1, 38),
            ),
        ];

        Tester::new(
            "unit-disallowed-list",
            json!([
                ["px", "vmin"],
                {
                    "ignoreProperties": {
                        "px": ["font-size", "margin", "/^border/"],
                        "vmin": ["width", "height"]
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
            "a { border: 1px solid purple; }",
            "a { border-bottom-width: 6px; }",
        ];
        let fail = vec![reject(
            "a { line-height: .1px; }",
            None,
            rejected("px"),
            (1, 20, 1, 22),
        )];

        Tester::new(
            "unit-disallowed-list",
            json!([
                ["px", "vmin"],
                {
                    "ignoreProperties": {
                        "px": ["font-size", "margin", "/^border/"],
                        "vmin": "width"
                    }
                }
            ]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_functions() {
        let pass = vec![
            "a { margin: calc(50% - 100px) }",
            "a { margin: min(calc(50px * 2)) }",
            "a { margin: calc(max(50px)) }",
            "a { transform: translate(100px, 100px) }",
            "a { transform: translateX(100px) }",
        ];
        let fail = vec![
            reject("a { margin: 100px }", None, rejected("px"), (1, 16, 1, 18)),
            reject(
                "a { translate: 100px }",
                None,
                rejected("px"),
                (1, 19, 1, 21),
            ),
        ];

        Tester::new(
            "unit-disallowed-list",
            json!([
                ["px"],
                {
                    "ignoreFunctions": ["calc", "/^translate/"]
                }
            ]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_media_feature_names() {
        let pass = vec![
            "@media (min-width: 960px) { body { font-size: 13em } }",
            "@media (width: 960%) { /* body { font-size: 13em } */ }",
            "@media (min-width: 960%) { /* body { font-size: 13em } */ }",
            "a { @media (min-width: 960px) { body { font-size: 13em } } }",
            "@media print and (min-resolution: 300dpi) {\u{00a0}body { font-size: 13em } }",
            "@media print { body { font-size: 40pt } }",
            "@media screen, print { body { line-height: 1.2 } }",
            "@MEDIA (min-width: 960px) { body { font-size: 13em } }",
            "@media (MIN-WIDTH: 960px) { body { font-size: 13em } }",
            "@media (height > -100px) { body { background: green; } }",
            "@media not (resolution: -300dpi) { body { background: green; } }",
            "@media only screen and (min-width: 500px) { }",
            "@media only speech and (width > 20%) { }",
            "@media speech and (device-aspect-ratio: 16/9) { }",
            "@media only screen and (min-width: 320px) and (height: 480px) and (-webkit-min-device-pixel-ratio: 2) { body { line-height: 1.4 } }",
            "@media screen, print { }",
            "@media speech and (aspect-ratio: 11/5) { }",
            "@media (min-width: 700px), handheld and (orientation: landscape) { }",
        ];
        let fail = vec![
            reject(
                "@media screen and (max-width: 500px) { }",
                None,
                rejected("px"),
                (1, 34, 1, 36),
            ),
            reject(
                "@media (width: 960px) { /* body { font-size: 13em } */ }",
                None,
                rejected("px"),
                (1, 19, 1, 21),
            ),
            reject(
                "@media (min-height: 960px) { /* body { font-size: 13em } */ }",
                None,
                rejected("px"),
                (1, 24, 1, 26),
            ),
            reject(
                "a { @media screen and (max-width: 500px) { } }",
                None,
                rejected("px"),
                (1, 38, 1, 40),
            ),
            reject(
                "@media all and (min-width: 500px) and (max-width: 200px) { }",
                None,
                rejected("px"),
                (1, 54, 1, 56),
            ),
            reject(
                "@MEDIA print { body { font-size: 60dpi } }",
                None,
                rejected("dpi"),
                (1, 36, 1, 39),
            ),
            reject(
                "@media (MAX-WIDTH: 10px) { }",
                None,
                rejected("px"),
                (1, 22, 1, 24),
            ),
            reject(
                "@media (min-width: 10em)\n  and (max-width: 20px) { }",
                None,
                rejected("px"),
                (2, 21, 2, 23),
            ),
            reject(
                "@media (width < 10.01px) {}",
                None,
                rejected("px"),
                (1, 22, 1, 24),
            ),
            reject(
                "@media only speech and (max-device-width > 20%) { }",
                None,
                rejected("%"),
                (1, 46, 1, 47),
            ),
            reject(
                "@media not (max-resolution: -300dpi) { body { background: green; } }",
                None,
                rejected("dpi"),
                (1, 33, 1, 36),
            ),
            reject(
                "@media only screen and (min-width: 320px) and (height: 480px) and (-webkit-min-device-pixel-ratio: 2) { body { line-height: 1.4px } }",
                None,
                rejected("px"),
                (1, 128, 1, 130),
            ),
            reject(
                "@media only screen and (min-width: 320px) and (height: 480px) and (-webkit-min-device-pixel-ratio: 2px) { body { line-height: 1.4 } }",
                None,
                rejected("px"),
                (1, 101, 1, 103),
            ),
            reject(
                "@media screen and (min-width: 699px) and (min-width: 520px), (max-width: 1151px)",
                None,
                rejected("px"),
                (1, 78, 1, 80),
            ),
            reject(
                "a { color: rgb(10% 127 127) }",
                None,
                rejected("%"),
                (1, 18, 1, 19),
            ),
        ];

        Tester::new(
            "unit-disallowed-list",
            json!([
                ["px", "dpi", "%"],
                {
                    "ignoreMediaFeatureNames": {
                        "px": ["min-width", "height"],
                        "dpi": ["min-resolution", "resolution"],
                        "%": ["width", "/^min/"]
                    }
                }
            ]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_media_feature_names_regex_and_string() {
        let pass = vec![
            "@media (width: 960%) { /* body { font-size: 13em } */ }",
            "@media (min-width: 960%) { /* body { font-size: 13em } */ }",
        ];
        let fail = vec![reject(
            "@media screen and (max-width: 500px) { }",
            None,
            rejected("px"),
            (1, 34, 1, 36),
        )];

        Tester::new(
            "unit-disallowed-list",
            json!([
                ["px", "dpi", "%"],
                {
                    "ignoreMediaFeatureNames": {
                        "px": ["min-width", "height"],
                        "dpi": "min-resolution",
                        "%": ["width", "/^min/"]
                    }
                }
            ]),
            &pass,
            &fail,
        )
        .test();
    }
}
