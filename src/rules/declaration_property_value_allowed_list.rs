//! Specifies a list of allowed property and value pairs within declarations
//! (`declaration-property-value-allowed-list`).
//!

//!
//! # Checked Constructs
//!
//! 1. **Declaration property and value pairs**: Finds all configured property
//!    keys (literal strings or `/regex/` patterns) that match a declaration's
//!    property name.
//! 2. **Union of matching property entries**: If at least one property key
//!    matches, the declaration value (excluding `!important`) must match at
//!    least one allowed value string or `/regex/` pattern across the matching
//!    property entries.

use oxc_css_parser::ast::Declaration;

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{OptionMatcher, decl_value_span, ident_name},
};

crate::define_stx_lint! {
    /// Restricts declaration values to an allow list for each configured property.
    ///
    /// The primary option maps property names or `/regex/` patterns to a
    /// value matcher or an array of matchers. Use literal strings or
    /// `/regex/` patterns. A literal matches the whole value, not individual
    /// tokens. A match under any applicable entry is enough; properties
    /// with no matching entry are unrestricted.
    ///
    /// With `{"color": "green"}`:
    ///
    /// ```css
    /// a { color: green; } /* passes */
    /// a { color: pink; } /* reported */
    /// ```
    "declaration-property-value-allowed-list", restriction,
    short_description = "Specify a list of allowed property and value pairs within declarations";
    #[derive(Debug, Default, Clone)]
    pub struct DeclarationPropertyValueAllowedList {
        /// Configured property matchers paired with their allowed value matchers.
        entries: Vec<(OptionMatcher, Vec<OptionMatcher>)>,
    }
}

impl DeclarationPropertyValueAllowedList {
    /// Creates a rule instance from the primary configuration option.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Option<Self> {
        let object = primary.as_object()?;
        let mut entries = Vec::with_capacity(object.len());
        for (key, value) in object {
            let mut allowed = Vec::new();
            match value {
                serde_json::Value::String(s) => allowed.push(OptionMatcher::parse(s)),
                serde_json::Value::Array(items) => {
                    for item in items {
                        let s = item.as_str()?;
                        allowed.push(OptionMatcher::parse(s));
                    }
                }
                _ => return None,
            }
            entries.push((OptionMatcher::parse(key), allowed));
        }
        Some(Self { entries })
    }
}

/// Formats the diagnostic message when a declaration value is not in the allow list.
#[must_use]
pub fn rejected_message(property: &str, value: &str) -> String {
    format!("Disallowed value \"{value}\" for property \"{property}\"")
}

impl Rule for DeclarationPropertyValueAllowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };

        let mut cached_value = None;
        let mut matched = false;

        for (key, values) in &self.entries {
            if !key.is_match(prop) {
                continue;
            }
            matched = true;
            let (value_span, value) = match cached_value {
                Some(v) => v,
                None => {
                    let Some(span) = decl_value_span(ctx.source, decl) else {
                        return;
                    };
                    let pair = (span, ctx.slice(span));
                    cached_value = Some(pair);
                    pair
                }
            };
            let _ = value_span;
            if values.iter().any(|matcher| matcher.is_match(value)) {
                return;
            }
        }

        if let (true, Some((value_span, value))) = (matched, cached_value) {
            ctx.report(self.name(), value_span, rejected_message(prop, value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::rejected_message;
    use crate::tester::{Tester, reject};
    use serde_json::json;

    const RULE_NAME: &str = "declaration-property-value-allowed-list";

    #[test]
    fn default_config() {
        let pass = [
            "div { whitespace: nowrap; }",
            "a { transform: scale(1, 1); }",
            "a { -webkit-transform: scale(1, 1); }",
            "a { color: green; }",
            "a { background-color: green; }",
        ];
        let fail = [
            reject(
                "div { whitespace: pre; }",
                None,
                rejected_message("whitespace", "pre"),
                (1, 19, 1, 22),
            ),
            reject(
                "a { transform: translate(1, 1); }",
                None,
                rejected_message("transform", "translate(1, 1)"),
                (1, 16, 1, 31),
            ),
            reject(
                "a { -webkit-transform: translate(1, 1); }",
                None,
                rejected_message("-webkit-transform", "translate(1, 1)"),
                (1, 24, 1, 39),
            ),
            reject(
                "a { color: pink; }",
                None,
                rejected_message("color", "pink"),
                (1, 12, 1, 16),
            ),
            reject(
                "a { background-color: pink; }",
                None,
                rejected_message("background-color", "pink"),
                (1, 23, 1, 27),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([{
                "/^(-webkit-)?transform$/": ["/scale/"],
                "whitespace": "nowrap",
                "/color/": ["/^green/"],
            }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn irrelevant_css() {
        Tester::new(
            RULE_NAME,
            json!({"position": ["static"]}),
            ["a { font-size: 1em; }"],
            [],
        )
        .test();
    }

    #[test]
    fn wildcard_property() {
        Tester::new(
            RULE_NAME,
            json!({"/.*/": ["rebeccapurple"], "background-color": ["none"]}),
            ["a { color: rebeccapurple; background-color: none; }"],
            [],
        )
        .test();
    }

    #[test]
    fn overlapping_patterns_important_and_regex_flags() {
        let pass = [
            "a { background-color: rebeccapurple; }",
            "a { background-color: none !important; }",
            "a { color: GREEN; }",
        ];
        let fail = [
            reject(
                "a { background-color: pink; }",
                None,
                rejected_message("background-color", "pink"),
                (1, 23, 1, 27),
            ),
            reject(
                "a { color: pink !important; }",
                None,
                rejected_message("color", "pink"),
                (1, 12, 1, 16),
            ),
            reject(
                "a { display: block; }",
                None,
                rejected_message("display", "block"),
                (1, 14, 1, 19),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([{
                "/.*/": ["rebeccapurple", "/^green$/i"],
                "background-color": ["none"],
                "display": [],
            }]),
            pass,
            fail,
        )
        .test();
    }
}
