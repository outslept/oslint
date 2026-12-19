use crate::lint::standard::is_unicode_range_descriptor_node;
use crate::{
    context::LintContext,
    utils::{
        OptionMatcher, at_rule_prelude_span, decl_value_span, ident_name,
        is_standard_syntax_at_rule, is_standard_syntax_value, media_feature_groups,
        options_matches, parse_option_matchers, unprefixed,
    },
};
use oxc_css_parser::{
    Span,
    ast::{AtRule, Declaration},
};
use serde_json::{Map, Value};

crate::define_oxstyle_rule! {
    /// Reports unknown units in declaration values and media features.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/unit-no-unknown>
    ///
    /// ### What it does
    ///
    /// Set to `true`. `ignoreUnits` and `ignoreFunctions` accept names or `/regex/`
    /// patterns; function exceptions apply to declarations. `x` is accepted in
    /// resolution contexts such as `image-set()` and `@media (resolution: 2x)`.
    /// Units listed in `languageOptions.syntax.units` are known as well (except `x`).
    /// Does not fix violations.
    ///
    /// Example: `@media (min-width: 13pix) {}` is reported for `pix`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid mistyped units, e.g. `pxx`. Browsers
    /// [ignore the whole declaration](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Syntax/Error_handling#errors_within_css_declaration_blocks),
    /// as an unknown unit invalidates the value.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    ///   width: 10pixels;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    ///   width: 10px;
    /// }
    /// ```
    "unit-no-unknown", correctness, recommended = true;
        #[derive(Debug, Clone)]
    pub struct UnitNoUnknown {
        ignore_units: Vec<OptionMatcher>,
        ignore_functions: Vec<OptionMatcher>,
    }
}

impl UnitNoUnknown {
    pub fn from_config(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore_units: parse_option_matchers(secondary, "ignoreUnits"),
            ignore_functions: parse_option_matchers(secondary, "ignoreFunctions"),
        }
    }
}

const KNOWN_UNITS: &[&str] = &[
    "%", "cap", "ch", "cm", "cqb", "cqh", "cqi", "cqmax", "cqmin", "cqw", "deg", "dpcm", "dpi",
    "dppx", "dvb", "dvh", "dvi", "dvmax", "dvmin", "dvw", "em", "ex", "fr", "grad", "hz", "ic",
    "in", "khz", "lh", "lvb", "lvh", "lvi", "lvmax", "lvmin", "lvw", "mm", "ms", "pc", "pt", "px",
    "q", "rad", "rcap", "rch", "rem", "rex", "ric", "rlh", "s", "svb", "svh", "svi", "svmax",
    "svmin", "svw", "turn", "vb", "vh", "vi", "vmax", "vmin", "vw",
];

#[derive(Clone, Copy)]
struct ParenFrame {
    ignored: bool,
    allow_x: bool,
}

fn is_ident_start_char(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b >= 0x80
}

fn starts_ident(bytes: &[u8], i: usize, end: usize) -> bool {
    if i >= end {
        return false;
    }
    if is_ident_start_char(bytes[i]) {
        return true;
    }
    if bytes[i] == b'-' && i + 1 < end {
        let next = bytes[i + 1];
        return is_ident_start_char(next) || next == b'-';
    }
    false
}

fn starts_number(bytes: &[u8], i: usize, end: usize) -> bool {
    if i >= end {
        return false;
    }
    if bytes[i].is_ascii_digit() {
        return true;
    }
    if bytes[i] == b'.' && i + 1 < end && bytes[i + 1].is_ascii_digit() {
        return true;
    }
    if (bytes[i] == b'+' || bytes[i] == b'-') && i + 1 < end {
        if bytes[i + 1].is_ascii_digit() {
            return true;
        }
        if bytes[i + 1] == b'.' && i + 2 < end && bytes[i + 2].is_ascii_digit() {
            return true;
        }
    }
    false
}

fn is_resolution_media_feature(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "resolution" | "min-resolution" | "max-resolution"
    )
}

impl crate::rules::CssRule for UnitNoUnknown {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(UnitNoUnknown::from_config(secondary_map))
    }
    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        match node.kind() {
            crate::lint::semantic::AstKind::Declaration(decl) => {
                self.check_declaration(decl, node, ctx)
            }
            crate::lint::semantic::AstKind::AtRule(at_rule) => self.check_at_rule(at_rule, ctx),
            _ => {}
        }
    }
}

crate::impl_rule_runner!(UnitNoUnknown, run = [Declaration, AtRule]);

impl UnitNoUnknown {
    fn check_declaration<'a>(
        &self,
        decl: &'a Declaration<'a>,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if !ctx.is_standard_declaration(decl) {
            return;
        }
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        if is_unicode_range_descriptor_node(ctx, node, prop) {
            return;
        }
        let Some(value_span) = decl_value_span(ctx.source, decl) else {
            return;
        };
        let value_str = ctx.slice(value_span);
        if !is_standard_syntax_value(value_str) {
            return;
        }

        let src = ctx.source;
        let bytes = src.as_bytes();
        let mut i = value_span.start as usize;
        let end = value_span.end as usize;
        let base_allow_x = prop.eq_ignore_ascii_case("image-resolution");
        let mut stack: Vec<ParenFrame> = Vec::new();

        while i < end {
            // Comment /* ... */
            if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                i += 2;
                while i + 1 < end && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(end);
                continue;
            }

            // String "..." or '...'
            if bytes[i] == b'"' || bytes[i] == b'\'' {
                let quote = bytes[i];
                i += 1;
                while i < end {
                    if bytes[i] == b'\\' {
                        i = (i + 2).min(end);
                        continue;
                    }
                    if bytes[i] == quote {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                continue;
            }

            // Parentheses
            if bytes[i] == b'(' {
                stack.push(ParenFrame {
                    ignored: false,
                    allow_x: false,
                });
                i += 1;
                continue;
            }
            if bytes[i] == b')' {
                stack.pop();
                i += 1;
                continue;
            }

            // Hash token #...
            if bytes[i] == b'#' {
                i += 1;
                while i < end && is_ident_char(bytes[i]) {
                    i += 1;
                }
                continue;
            }

            // Number or Dimension token
            if starts_number(bytes, i, end) {
                if bytes[i] == b'+' || bytes[i] == b'-' {
                    i += 1;
                }
                while i < end && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i < end && bytes[i] == b'.' && i + 1 < end && bytes[i + 1].is_ascii_digit() {
                    i += 1;
                    while i < end && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                if i < end
                    && (bytes[i] == b'e' || bytes[i] == b'E')
                    && i + 1 < end
                    && (bytes[i + 1].is_ascii_digit()
                        || ((bytes[i + 1] == b'+' || bytes[i + 1] == b'-')
                            && i + 2 < end
                            && bytes[i + 2].is_ascii_digit()))
                {
                    i += 1;
                    if bytes[i] == b'+' || bytes[i] == b'-' {
                        i += 1;
                    }
                    while i < end && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }

                if i < end && bytes[i] == b'%' {
                    i += 1;
                    continue;
                }

                if starts_ident(bytes, i, end) {
                    let unit_start = i;
                    while i < end && is_ident_char(bytes[i]) {
                        i += 1;
                    }
                    let is_ignored = stack.iter().any(|f| f.ignored);
                    if is_ignored {
                        continue;
                    }
                    let unit_raw = &src[unit_start..i];
                    if options_matches(&self.ignore_units, unit_raw) {
                        continue;
                    }
                    let unit_lower = unit_raw.to_ascii_lowercase();
                    let allow_x = base_allow_x || stack.iter().any(|f| f.allow_x);
                    if unit_lower == "x" && allow_x {
                        continue;
                    }
                    if KNOWN_UNITS.contains(&unit_lower.as_str())
                        || (unit_lower != "x" && ctx.language().is_custom_unit(&unit_lower))
                    {
                        continue;
                    }
                    ctx.report(
                        Self::NAME,
                        Span {
                            start: unit_start as u32,
                            end: i as u32,
                        },
                        format!("Unknown unit \"{unit_raw}\""),
                    );
                }
                continue;
            }

            // Identifier or Function token
            if starts_ident(bytes, i, end) {
                let start = i;
                while i < end && is_ident_char(bytes[i]) {
                    i += 1;
                }
                if i < end && bytes[i] == b'(' {
                    let name = &src[start..i];
                    let name_lower = name.to_ascii_lowercase();
                    i += 1;
                    let ignored =
                        name_lower == "url" || options_matches(&self.ignore_functions, name);
                    let allow_x = unprefixed(&name_lower) == "image-set";
                    stack.push(ParenFrame { ignored, allow_x });
                }
                continue;
            }

            i += 1;
        }
    }

    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if !is_standard_syntax_at_rule(ctx.source, at_rule) {
            return;
        }
        if !at_rule
            .name
            .span
            .slice(ctx.source)
            .eq_ignore_ascii_case("media")
        {
            return;
        }
        let Some(span) = at_rule_prelude_span(ctx.source, at_rule) else {
            return;
        };
        let params = ctx.slice(span);
        for group in media_feature_groups(params) {
            let name = &params[group.name_start..group.name_end];
            let allow_x = is_resolution_media_feature(name);
            for (_, end, unit_start) in group.dimensions {
                let unit = &params[unit_start..end];
                let lower = unit.to_ascii_lowercase();
                if options_matches(&self.ignore_units, unit)
                    || KNOWN_UNITS.contains(&lower.as_str())
                    || (lower != "x" && ctx.language().is_custom_unit(&lower))
                    || (lower == "x" && allow_x)
                {
                    continue;
                }
                ctx.report(
                    Self::NAME,
                    Span {
                        start: span.start + unit_start as u32,
                        end: span.start + end as u32,
                    },
                    format!("Unknown unit \"{unit}\""),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::tester::{Tester, reject, reject_message, reject_start, reject_warnings};
    use serde_json::json;

    fn rejected(unit: &str) -> String {
        format!("Unknown unit \"{unit}\"")
    }

    #[test]
    fn default_config() {
        let pass = vec![
            "a { line-height: 1; }",
            "a { color: #000; }",
            "a { font-size: 100%; }",
            "a { margin: 1em; }",
            "a { margin: 1Em; }",
            "a { margin: 1EM; }",
            "a { margin: 1ex; }",
            "a { margin: 1%; }",
            "a { margin: 1px; }",
            "a { margin: 1cm; }",
            "a { margin: 1mm; }",
            "a { margin: 1in; }",
            "a { margin: 1pt; }",
            "a { margin: 1pc; }",
            "a { margin: 1ch; }",
            "a { margin: 1rem; }",
            "a { margin: 1vh; }",
            "a { margin: 1vw; }",
            "a { margin: 1vmin; }",
            "a { margin: 1vmax; }",
            "a { font-size: .5rem; }",
            "a { font-size: 0.5rem; }",
            "a { margin: 1vmin 1vmax; }",
            "a { margin: 0 10em 5rem 2in; }",
            "a { background-position: top right, 1em 5vh; }",
            "a { top: calc(10em - 3em); }",
            "a { top: calc(10px*2); }",
            "a { top: calc(10px*2%*2); }",
            "a { top: calc(2*10px); }",
            "a { background-image: linear-gradient(to right, white calc(100% - 50em), silver); }",
            "a { transition-delay: 3s; }",
            "a { transition-delay: 300ms; }",
            "a { transform: rotate(90deg); }",
            "a { transform: rotate(100grad); }",
            "a { transform: rotate(0.25turn); }",
            "a { transform: rotate(1.5708rad); }",
            "a { grid-template-columns: repeat(12, 1fr); }",
            "a { width: 1e4px }",
            "a { width: 1E4px }",
            "a { width: 1e10; }",
            "a { flex: 0 9e9 auto; }",
            "a { color: green; }",
            "a { color: green10pix; }",
            "a { width: /* 100pix */ 1em; }",
            "a::before { content: \"10pix\"}",
            "a { font-size: $fs10pix; }",
            "a { font-size: @fs10pix; }",
            "a { font-size: var(--some-fs-10pix); }",
            "a { margin: url(13pix); }",
            "a { margin: uRl(13pix); }",
            "a { margin: URL(13pix); }",
            "a { margin10px: 10px; }",
            "a10pix { margin: 10px; }",
            "#a10pix { margin: 10px; }",
            ".a10pix { margin: 10px; }",
            "input[type=10pix] { margin: 10px; }",
            "a:hover10pix { margin: 10px; }",
            "a::before10pix { margin: 10px; }",
            "a { color: #1f1f1f; }",
            "@media (min-width: 10px) {}",
            "@media (min-width: 10px)\n  and (max-width: 20px) {}",
            "@media screen and (min-width:0\\0) {}",
            "@import 'foo.css'",
            "a { background-image: image-set('img-1x.jpg' 1x, 'img-2x.jpg' 2x, 'img-3x.jpg' 3x) }",
            "a { background-image: -webkit-image-set('img-1x.jpg' 1x, 'img-2x.jpg' 2x) }",
            "a { background-image: url('first.png'), image-set(url('second.png') 1x), image-set(url('third.png') 1x) }",
            "a { background-image: url('first.png'), -webkit-image-set(url('second.png') 1x), -webkit-image-set(url('third.png') 1x) }",
            "a { background-image: image-set(url('first.png') calc(1x * 1), url('second.png') calc(1x + 0.5x)); }",
            "@media (resolution: 2x) {}",
            "@media ( resOLution:  2x) {}",
            "a { image-resolution: 1x; }",
            "a { width: 8ic; }",
            "@font-face { unicode-range: U+0100-024F; }",
        ];
        let fail = vec![
            reject(
                "a { font-size: 13pp; }",
                None,
                rejected("pp"),
                (1, 18, 1, 20),
            ),
            reject(
                "a { margin: 13xpx; }",
                None,
                rejected("xpx"),
                (1, 15, 1, 18),
            ),
            reject(
                "a { font-size: .5remm; }",
                None,
                rejected("remm"),
                (1, 18, 1, 22),
            ),
            reject(
                "a { font-size: 0.5remm; }",
                None,
                rejected("remm"),
                (1, 19, 1, 23),
            ),
            reject(
                "a { color: rgb(255pix, 0, 51); }",
                None,
                rejected("pix"),
                (1, 19, 1, 22),
            ),
            reject(
                "a { color: hsl(255pix, 0, 51); }",
                None,
                rejected("pix"),
                (1, 19, 1, 22),
            ),
            reject(
                "a { color: rgba(255pix, 0, 51, 1); }",
                None,
                rejected("pix"),
                (1, 20, 1, 23),
            ),
            reject(
                "a { color: hsla(255pix, 0, 51, 1); }",
                None,
                rejected("pix"),
                (1, 20, 1, 23),
            ),
            reject(
                "a { margin: calc(13pix + 10px); }",
                None,
                rejected("pix"),
                (1, 20, 1, 23),
            ),
            reject(
                "a { margin: calc(10pix*2); }",
                None,
                rejected("pix"),
                (1, 20, 1, 23),
            ),
            reject(
                "a { margin: calc(2*10pix); }",
                None,
                rejected("pix"),
                (1, 22, 1, 25),
            ),
            reject(
                "a { -webkit-transition-delay: 10pix; }",
                None,
                rejected("pix"),
                (1, 33, 1, 36),
            ),
            reject(
                "a { margin: -webkit-calc(13pix + 10px); }",
                None,
                rejected("pix"),
                (1, 28, 1, 31),
            ),
            reject(
                "a { margin: some-function(13pix + 10px); }",
                None,
                rejected("pix"),
                (1, 29, 1, 32),
            ),
            reject(
                "root { --margin: 10pix; }",
                None,
                rejected("pix"),
                (1, 20, 1, 23),
            ),
            reject(
                "root { --margin: 10px + 10pix; }",
                None,
                rejected("pix"),
                (1, 27, 1, 30),
            ),
            reject(
                "@media (min-width: 13pix) {}",
                None,
                rejected("pix"),
                (1, 22, 1, 25),
            ),
            reject(
                "@media (min-width: 10px)\n  and (max-width: 20PIX) {}",
                None,
                rejected("PIX"),
                (2, 21, 2, 24),
            ),
            reject(
                "@media (width < 10.01REMS) {}",
                None,
                rejected("REMS"),
                (1, 22, 1, 26),
            ),
            reject("a { width: 1e4pz; }", None, rejected("pz"), (1, 15, 1, 17)),
            reject(
                "a { flex: 0 9r9 auto; }",
                None,
                rejected("r9"),
                (1, 14, 1, 16),
            ),
            reject("a { width: 400x; }", None, rejected("x"), (1, 15, 1, 16)),
            reject(
                "@media (resolution: 2x) and (min-width: 200x) {}",
                None,
                rejected("x"),
                (1, 44, 1, 45),
            ),
            reject(
                "@media ( resolution: /* comment */ 2x ) and (min-width: 200x) {}",
                None,
                rejected("x"),
                (1, 60, 1, 61),
            ),
            reject(
                "a { background: image-set('img1x.png' 1x, 'img2x.png' 2x) left 20x / 15% 60% repeat-x; }",
                None,
                rejected("x"),
                (1, 66, 1, 67),
            ),
            reject(
                "a { background: /* comment */ image-set('img1x.png' 1x, 'img2x.png' 2x) left 20x / 15% 60% repeat-x; }",
                None,
                rejected("x"),
                (1, 80, 1, 81),
            ),
            reject_start(
                "a { background-image: image-set('img1x.png' 1pix, 'img2x.png' 2x); }",
                None,
                rejected("pix"),
                (1, 46),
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
            reject(
                "a { top: 10--bar; }",
                None,
                rejected("--bar"),
                (1, 12, 1, 17),
            ),
        ];

        Tester::new("unit-no-unknown", json!(true), &pass, &fail).test();
    }

    #[test]
    fn scss() {
        let pass = vec![
            "a { width: 1em; \n// width: 10pix\n }",
            "a { margin: #{$thumbnail-caption-padding}; }",
            "a { margin: calc(100% - #{$margin * 2pix}); }",
            "a { margin: $margin + 10pix; }",
        ];
        let fail = vec![reject(
            "a { margin: 10pix + 10px; }",
            None,
            rejected("pix"),
            (1, 15, 1, 18),
        )];

        Tester::new("unit-no-unknown", json!(true), &pass, &fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less() {
        let pass = vec![
            "a { width: 1em; \n// width: 10pix\n }",
            "@56789a: #56789a;\na { color: @56789a; }",
        ];

        Tester::new("unit-no-unknown", json!(true), &pass, &[])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn ignore_units() {
        let pass = vec![
            "a { margin: 10px; }",
            "a { margin: 10pix; }",
            "a { margin: 10--my-unit; }",
            "a { margin: 10--my-other-unit; }",
            "a { margin: 10--YOUR-unit; }",
            "a { margin: 10--your-unit; }",
        ];
        let fail = vec![
            reject_message("a { margin: 10pixels; }", None, rejected("pixels")),
            reject_message("a { margin: 10pIx; }", None, rejected("pIx")),
            reject_message("a { margin: 10PIX; }", None, rejected("PIX")),
            reject_message(
                "a { margin: 10not-my-unit; }",
                None,
                rejected("not-my-unit"),
            ),
        ];

        Tester::new(
            "unit-no-unknown",
            json!([true, { "ignoreUnits": ["pix", "/^--my-/", "/^--YOUR-/i"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_units_regex() {
        let pass = vec!["a { margin: 10--my-unit; }"];
        let fail = vec![reject(
            "a { margin: 10pixels; }",
            None,
            rejected("pixels"),
            (1, 15, 1, 21),
        )];

        Tester::new(
            "unit-no-unknown",
            json!([true, { "ignoreUnits": ["/^--my-/"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn stylelint_language_options_units() {
        let pass = vec!["a { top: 10--foo; }"];
        let fail = vec![reject(
            "a { top: 10--bar; }",
            None,
            rejected("--bar"),
            (1, 12, 1, 17),
        )];
        Tester::new("unit-no-unknown", json!(true), &pass, &fail)
            .with_language_options(json!({ "syntax": { "units": { "length": ["--foo"] } } }))
            .test();
    }

    #[test]
    fn custom_units_apply_in_any_letter_case_and_in_media_queries() {
        // Not a port: Stylelint lower-cases the configured units and the unit under test.
        let pass = vec![
            "a { top: 10FOO; }",
            "a { top: 10foo; }",
            "@media (min-width: 10foo) {}",
        ];
        let fail = vec![reject(
            "@media (min-width: 10bar) {}",
            None,
            rejected("bar"),
            (1, 22, 1, 25),
        )];
        Tester::new("unit-no-unknown", json!(true), &pass, &fail)
            .with_language_options(json!({ "syntax": { "units": { "length": ["FOO"] } } }))
            .test();
    }

    #[test]
    fn a_configured_x_unit_stays_unknown_outside_resolution_contexts() {
        // Not a port: Stylelint checks `knownUnits.has(unit) && unit !== 'x'`.
        let pass = vec!["@media (resolution: 2x) {}", "a { image-resolution: 1x; }"];
        let fail = vec![reject(
            "a { width: 400x; }",
            None,
            rejected("x"),
            (1, 15, 1, 16),
        )];
        Tester::new("unit-no-unknown", json!(true), &pass, &fail)
            .with_language_options(json!({ "syntax": { "units": { "resolution": ["x"] } } }))
            .test();
    }

    #[test]
    fn ignore_functions() {
        let pass = vec![
            "a { width: foo(1x); }",
            "a { width: my-func(1x); }",
            "a { width: YoUr-func(1x); }",
        ];
        let fail = vec![reject_warnings(
            "a { margin: calc(10pixels + 1pixels); }",
            None,
            vec![
                (rejected("pixels"), (1, 20, 1, 26)),
                (rejected("pixels"), (1, 30, 1, 36)),
            ],
        )];

        Tester::new(
            "unit-no-unknown",
            json!([true, { "ignoreFunctions": ["foo", "/^my-/", "/^YOUR-/i"] }]),
            &pass,
            &fail,
        )
        .test();
    }
}
