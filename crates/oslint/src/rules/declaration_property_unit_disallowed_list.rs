//! Specifies a list of disallowed units for a declaration property
//! (`declaration-property-unit-disallowed-list`).
//!

//!
//! # Checked Constructs
//!
//! 1. **Declaration values**: For each declaration whose property name matches a
//!    configured string or `/regex/` key (using first-match precedence), inspects
//!    all dimension and percentage tokens in the declaration value.
//! 2. **Ignored constructs**: Ignores unitless numbers, strings, comments,
//!    `url(...)` arguments, and preprocessor variables/interpolations.

use oxc_css_parser::ast::Declaration;

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, ValueTokenKind, decl_value_span, ident_name, is_standard_syntax_value,
        tokenize_value,
    },
};

crate::define_stx_lint! {
    /// Disallows specified units in declarations for configured properties.
    ///
    /// The primary option maps property names or `/regex/` patterns to a unit
    /// or an array of units. The first matching entry applies. Units are
    /// case-insensitive; use `"%"` for percentages. Unitless numbers and
    /// `url()` arguments are not checked.
    ///
    /// With `{"font-size": "px"}`:
    ///
    /// ```css
    /// a { font-size: 1.2rem; } /* passes */
    /// a { font-size: 12px; } /* reported */
    /// ```
    "declaration-property-unit-disallowed-list", restriction,
    short_description = "Specify a list of disallowed units for a declaration property";
    #[derive(Debug, Default, Clone)]
    pub struct DeclarationPropertyUnitDisallowedList {
        /// Ordered list of property matchers and their lowercase disallowed units.
        entries: Vec<(OptionMatcher, Vec<String>)>,
    }
}

impl DeclarationPropertyUnitDisallowedList {
    /// Creates a rule instance from the primary configuration option.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Option<Self> {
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
        Some(Self { entries })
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

impl Rule for DeclarationPropertyUnitDisallowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        let Some(disallowed) = self
            .entries
            .iter()
            .find_map(|(matcher, units)| matcher.is_match(prop).then_some(units))
        else {
            return;
        };
        if disallowed.is_empty() {
            return;
        }
        let Some(value_span) = decl_value_span(ctx.source, decl) else {
            return;
        };
        if !ctx.slice(value_span).bytes().any(|b| b.is_ascii_digit()) {
            return;
        }

        let tokens = tokenize_value(ctx.source, value_span);
        let mut depth = 0usize;
        let mut skip_from: Option<usize> = None;

        for token in &tokens {
            match token.kind {
                ValueTokenKind::Function => {
                    depth += 1;
                    if skip_from.is_none() {
                        let name = token.raw.strip_suffix('(').unwrap_or(token.raw);
                        if name.eq_ignore_ascii_case("url") {
                            skip_from = Some(depth);
                        }
                    }
                }
                _ if token.raw == "(" => {
                    depth += 1;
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
                    if disallowed.iter().any(|u| u.eq_ignore_ascii_case(unit)) {
                        ctx.report(self.name(), span, rejected_message(prop, unit));
                    }
                }
                ValueTokenKind::Percentage if disallowed.iter().any(|u| u == "%") => {
                    ctx.report(self.name(), token.span, rejected_message(prop, "%"));
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::rejected_message;
    use crate::tester::{Tester, reject, reject_message};
    use serde_json::json;

    const RULE_NAME: &str = "declaration-property-unit-disallowed-list";

    #[test]
    fn default_config() {
        let pass = [
            "a { color: pink; }",
            "a { top: 0; }",
            "a { color: #000; }",
            "a { margin: 0 0 0 0 }",
            "a { margin: 0 10px 5rem 2in; }",
            "a { margin: 0 10pX 5rem 2in; }",
            "a { margin: 0 10PX 5rem 2in; }",
            "a { background-position: top right, 1em 5vh; }",
            "a { margin: calc(30vh - 10vh); }",
            "a { animation: animation-name 300ms ease; }",
            "a { -webkit-animation: animation-name 300ms ease; }",
            "a { animation-duration: 3s; }",
            "a { -webkit-animation-duration: 3s; }",
            "a { font-size: /* 100px */ 1.2rem; }",
            "a::before { font-size: \"10px\"}",
            "a { font-size: $fs10px; }",
            "a { font-size: --some-fs-10px; }",
        ];
        let fail = [
            reject(
                "a { font-size: 12px; }",
                None,
                rejected_message("font-size", "px"),
                (1, 16, 1, 20),
            ),
            reject(
                "a { font-size: 12pX; }",
                None,
                rejected_message("font-size", "pX"),
                (1, 16, 1, 20),
            ),
            reject(
                "a { font-size: 12PX; }",
                None,
                rejected_message("font-size", "PX"),
                (1, 16, 1, 20),
            ),
            reject(
                "a { margin: 10px 0 5em; }",
                None,
                rejected_message("margin", "em"),
                (1, 20, 1, 23),
            ),
            reject(
                "a { background-position: 0 10%; }",
                None,
                rejected_message("background-position", "%"),
                (1, 28, 1, 31),
            ),
            reject(
                "a { background-position: top right, 0 10%; }",
                None,
                rejected_message("background-position", "%"),
                (1, 39, 1, 42),
            ),
            reject(
                "a { margin: calc(10vh - 10em); }",
                None,
                rejected_message("margin", "em"),
                (1, 25, 1, 29),
            ),
            reject(
                "a { animation: foo 3s; }",
                None,
                rejected_message("animation", "s"),
                (1, 20, 1, 22),
            ),
            reject(
                "a { -webkit-animation: foo 3s; }",
                None,
                rejected_message("-webkit-animation", "s"),
                (1, 28, 1, 30),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([{
                "font-size": ["px", "em"],
                "margin": "em",
                "background-position": ["%"],
                "/^(-webkit-)?animation$/": ["s"],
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
        ];
        let fail = [
            reject_message(
                "a { animation: animation-name 3s ease; }",
                None,
                rejected_message("animation", "s"),
            ),
            reject_message(
                "a { -webkit-animation: animation-name 3s ease; }",
                None,
                rejected_message("-webkit-animation", "s"),
            ),
            reject_message(
                "a { animation-duration: 3s; }",
                None,
                rejected_message("animation-duration", "s"),
            ),
            reject_message(
                "a { -webkit-animation-duration: 3s; }",
                None,
                rejected_message("-webkit-animation-duration", "s"),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([{
                "/^(-webkit-)?animation/": ["s"],
            }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn urls_nested_parens_and_hack_units() {
        let pass = [
            "a { background: url(https://example.com/100px/20em.png) 1rem 2rem; }",
            "a { background: url(\"https://example.com/100px.png\") 1rem 2rem; }",
            "a { font-size: 1.2rem\\9; }",
            "a { line-height: 1.5; }",
        ];
        let fail = [
            reject(
                "a { font-size: 12px\\9; }",
                None,
                rejected_message("font-size", "px"),
                (1, 16, 1, 22),
            ),
            reject(
                "a { font-size: calc((1rem + 12px) * 2); }",
                None,
                rejected_message("font-size", "px"),
                (1, 29, 1, 33),
            ),
            reject(
                "a { background: url(https://example.com/100px.png) 10px 2rem; }",
                None,
                rejected_message("background", "px"),
                (1, 52, 1, 56),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([{
                "font-size": ["px"],
                "background": ["px"],
                "line-height": [],
            }]),
            pass,
            fail,
        )
        .test();
    }
}
