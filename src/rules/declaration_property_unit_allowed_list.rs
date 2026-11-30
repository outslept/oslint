//! Specifies a list of allowed units for a declaration property
//! (`declaration-property-unit-allowed-list`).
//!

//!
//! # Checked Constructs
//!
//! 1. **Declaration values**: For each declaration whose property name matches a
//!    configured string or `/regex/` key (using first-match precedence), inspects
//!    all dimension and percentage tokens in the declaration value.
//! 2. **Ignored constructs**: Ignores unitless numbers, strings, comments,
//!    `url(...)` arguments, preprocessor variables/interpolations, and (when
//!    `ignore: ["inside-function"]` is configured) units inside any CSS function.

use oxc_css_parser::ast::Declaration;

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, ValueTokenKind, decl_value_span, ident_name, is_standard_syntax_value,
        secondary_has_flag, tokenize_value,
    },
};

crate::define_stx_lint! {
    /// Restricts which units can appear in declarations for configured properties.
    ///
    /// The primary option maps property names or `/regex/` patterns to a unit
    /// or an array of units. The first matching entry applies. Units are
    /// case-insensitive; use `"%"` for percentages. Unitless numbers and
    /// `url()` arguments are not checked. Set `ignore` to `"inside-function"`
    /// (or include it in an array) to skip units in other functions too.
    ///
    /// With `{"font-size": "px"}`:
    ///
    /// ```css
    /// a { font-size: 12px; } /* passes */
    /// a { font-size: 1.2rem; } /* reported */
    /// ```
    "declaration-property-unit-allowed-list", restriction,
    short_description = "Specify a list of allowed units for a declaration property";
    #[derive(Debug, Default, Clone)]
    pub struct DeclarationPropertyUnitAllowedList {
        /// Ordered list of property matchers and their lowercase allowed units.
        entries: Vec<(OptionMatcher, Vec<String>)>,
        /// Whether units inside function calls should be ignored.
        ignore_inside_function: bool,
    }
}

impl DeclarationPropertyUnitAllowedList {
    /// Creates a rule instance from the primary and optional secondary configuration options.
    #[must_use]
    pub fn from_config(
        primary: &serde_json::Value,
        secondary: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Option<Self> {
        let object = primary.as_object()?;
        let mut entries = Vec::with_capacity(object.len());
        for (key, value) in object {
            let mut units = Vec::new();
            match value {
                serde_json::Value::String(s) => units.push(s.to_ascii_lowercase()),
                serde_json::Value::Array(items) => {
                    for item in items {
                        let s = item.as_str()?;
                        units.push(s.to_ascii_lowercase());
                    }
                }
                _ => return None,
            }
            entries.push((OptionMatcher::parse(key), units));
        }
        Some(Self {
            entries,
            ignore_inside_function: secondary_has_flag(secondary, "ignore", "inside-function"),
        })
    }
}

/// Formats the diagnostic message when a disallowed unit is used for a property.
#[must_use]
pub fn rejected_message(property: &str, unit: &str) -> String {
    format!("Disallowed unit \"{unit}\" for property \"{property}\"")
}

/// Strips a trailing IE CSS hack suffix (`\0`, `\9`, etc.) from a unit slice,
/// matching Stylelint's `getDimension` helper.
#[inline]
#[must_use]
fn strip_hack_unit(unit: &str) -> &str {
    if let Some(backslash_pos) = unit.rfind('\\') {
        let suffix = &unit[backslash_pos + 1..];
        if !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) {
            return &unit[..backslash_pos];
        }
    }
    unit
}

/// Extends a dimension token span across a trailing IE CSS hack suffix (`\0`, `\9`, etc.).
#[inline]
#[must_use]
fn extend_hack_span(
    source: &str,
    max_end: u32,
    span: oxc_css_parser::Span,
) -> oxc_css_parser::Span {
    let bytes = source.as_bytes();
    let end = span.end as usize;
    let limit = max_end as usize;
    if end + 1 < limit && bytes[end] == b'\\' && bytes[end + 1].is_ascii_digit() {
        let mut new_end = end + 2;
        while new_end < limit && bytes[new_end].is_ascii_digit() {
            new_end += 1;
        }
        return oxc_css_parser::Span {
            start: span.start,
            end: new_end as u32,
        };
    }
    span
}

impl Rule for DeclarationPropertyUnitAllowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        let Some(allowed) = self
            .entries
            .iter()
            .find_map(|(matcher, units)| matcher.is_match(prop).then_some(units))
        else {
            return;
        };
        let Some(value_span) = decl_value_span(ctx.source, decl) else {
            return;
        };

        let tokens = tokenize_value(ctx.source, value_span);
        let mut depth = 0usize;
        let mut skip_from: Option<usize> = None;

        for token in &tokens {
            match token.kind {
                ValueTokenKind::Function => {
                    depth += 1;
                    if skip_from.is_none() {
                        let name = token.raw.strip_suffix('(').unwrap_or(token.raw);
                        if name.eq_ignore_ascii_case("url") || self.ignore_inside_function {
                            skip_from = Some(depth);
                        }
                    }
                }
                _ if token.raw == "(" => {
                    depth += 1;
                    if skip_from.is_none() && self.ignore_inside_function {
                        skip_from = Some(depth);
                    }
                }
                ValueTokenKind::CloseParen => {
                    depth = depth.saturating_sub(1);
                    if skip_from.is_some_and(|from| depth < from) {
                        skip_from = None;
                    }
                }
                _ if skip_from.is_some() => {}
                ValueTokenKind::Dimension { num_len } => {
                    let span = extend_hack_span(ctx.source, value_span.end, token.span);
                    let raw = ctx.slice(span);
                    if !is_standard_syntax_value(raw) {
                        continue;
                    }
                    let unit = strip_hack_unit(&raw[num_len..]);
                    if unit.is_empty() {
                        continue;
                    }
                    if !allowed.iter().any(|u| u.eq_ignore_ascii_case(unit)) {
                        ctx.report(self.name(), span, rejected_message(prop, unit));
                    }
                }
                ValueTokenKind::Percentage if !allowed.iter().any(|u| u == "%") => {
                    ctx.report(self.name(), token.span, rejected_message(prop, "%"));
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::rejected_message as rejected;
    use crate::tester::{Tester, reject, reject_message};
    use serde_json::json;

    const RULE_NAME: &str = "declaration-property-unit-allowed-list";

    #[test]
    fn default_config() {
        let pass = [
            "a { color: pink; }",
            "a { top: 0; }",
            "a { color: #000; }",
            "a { margin: 0 0 0 0; }",
            "a { margin: 0 10em; }",
            "a { margin: 0 10eM; }",
            "a { margin: 0 10EM; }",
            "a { background-position: top right, 0 50%; }",
            "a { margin: calc(30em - 10em); }",
            "a { animation: animation-name 1s ease; }",
            "a { -webkit-animation: animation-name 1s ease; }",
            "a { line-height: 1; }",
            "a { font-size: /* 1.2rem */ 12px; }",
            "a::before { font-size: \"1.2rem\"}",
            "a { font-size: $fs1rem; }",
            "a { font-size: --some-fs-1rem; }",
        ];
        let fail = [
            reject(
                "a { font-size: 1.2rem; }",
                None,
                rejected("font-size", "rem"),
                (1, 16, 1, 22),
            ),
            reject(
                "a { font-size: 1.2rEm; }",
                None,
                rejected("font-size", "rEm"),
                (1, 16, 1, 22),
            ),
            reject(
                "a { font-size: 1.2REM; }",
                None,
                rejected("font-size", "REM"),
                (1, 16, 1, 22),
            ),
            reject(
                "a { margin: 10em 0 1rem; }",
                None,
                rejected("margin", "rem"),
                (1, 20, 1, 24),
            ),
            reject(
                "a { background-position: 0 10px; }",
                None,
                rejected("background-position", "px"),
                (1, 28, 1, 32),
            ),
            reject(
                "a { background-position: top right, 0 10px; }",
                None,
                rejected("background-position", "px"),
                (1, 39, 1, 43),
            ),
            reject(
                "a { margin: calc(10em - 10px); }",
                None,
                rejected("margin", "px"),
                (1, 25, 1, 29),
            ),
            reject(
                "a { animation: animation-name 300ms ease; }",
                None,
                rejected("animation", "ms"),
                (1, 31, 1, 36),
            ),
            reject(
                "a { -webkit-animation: animation-name 300ms ease; }",
                None,
                rejected("-webkit-animation", "ms"),
                (1, 39, 1, 44),
            ),
            reject(
                "a { line-height: 1.2em; }",
                None,
                rejected("line-height", "em"),
                (1, 18, 1, 23),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([{
                "font-size": ["px", "em"],
                "margin": "em",
                "background-position": ["%"],
                "/^(-webkit-)?animation$/": ["s"],
                "line-height": [],
            }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn animation_units() {
        let pass = [
            "a { animation: animation-name 300ms ease; }",
            "a { -webkit-animation: animation-name 300ms ease; }",
            "a { animation-duration: 300ms; }",
            "a { -webkit-animation-duration: 300ms; }",
            "a { animation: 3ms cubic-bezier(.17,.67,.83,.67) 1ms infinite alternate none running slidein; }",
        ];
        let fail = [
            reject_message(
                "a { animation: animation-name 3s ease; }",
                None,
                rejected("animation", "s"),
            ),
            reject_message(
                "a { -webkit-animation: animation-name 3s ease; }",
                None,
                rejected("-webkit-animation", "s"),
            ),
            reject_message(
                "a { animation-duration: 3s; }",
                None,
                rejected("animation-duration", "s"),
            ),
            reject_message(
                "a { -webkit-animation-duration: 3s; }",
                None,
                rejected("-webkit-animation-duration", "s"),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([{
                "/^(-webkit-)?animation/": ["ms"],
            }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn ignore_inside_function() {
        let pass = [
            "a { border-color: hsla(162deg, 51%, 35%, 0.8); }",
            "a { border: 1px solid hsla(162deg, 51%, 35%, 0.8); }",
            "a { background-image: linear-gradient(hsla(162deg, 51%, 35%, 0.8), hsla(62deg, 51%, 35%, 0.8)); }",
            "a { background-image: url(\"https://example.com/img.png\"); }",
            "a { background: center center / 50% 50% linear-gradient(hsla(162deg, 51%, 35%, 0.8), hsla(62deg, 51%, 35%, 0.8)); }",
            "a { background-color: var(--bg-color); }",
        ];
        let fail = [
            reject_message(
                "a { border: 1rem solid hsla(162deg, 51%, 35%, 0.8); }",
                None,
                rejected("border", "rem"),
            ),
            reject_message(
                "a { background-position: 5rem 45%; }",
                None,
                rejected("background-position", "rem"),
            ),
            reject_message(
                "a { background: center center / 50px 10% linear-gradient(hsla(162deg, 51%, 35%, 0.8), hsla(62deg, 51%, 35%, 0.8)); }",
                None,
                rejected("background", "px"),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([
                {
                    "/^border/": ["px"],
                    "/^background/": ["%"],
                },
                {
                    "ignore": ["inside-function"],
                },
            ]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn nested_parens_urls_and_edge_cases() {
        let pass = [
            "a { width: calc((10rem + 20rem) * 2 + 5rem); }",
            "a { background: url(https://example.com/100px/20rem.png) 50% 50%; }",
            "a { border: 1e2px solid #000; }",
            "a { border: 10px\\9 solid #000; }",
        ];
        let fail = [
            reject(
                "a { width: calc((10rem + 20rem) * 2) 50px; }",
                None,
                rejected("width", "px"),
                (1, 38, 1, 42),
            ),
            reject(
                "a { border: 10rem\\9 solid #000; }",
                None,
                rejected("border", "rem"),
                (1, 13, 1, 20),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([
                {
                    "width": ["%"],
                    "border": ["px"],
                },
                {
                    "ignore": "inside-function",
                },
            ]),
            pass,
            fail,
        )
        .test();
    }
}
