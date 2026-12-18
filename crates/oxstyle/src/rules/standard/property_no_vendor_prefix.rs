//! Disallows vendor prefixes for properties (`property-no-vendor-prefix`).
//!
//! # Checked Constructs
//!
//! 1. **Vendor-prefixed properties (`isAutoprefixable.property`)**: Checks
//!    standard CSS declarations whose property name starts with a vendor prefix
//!    (`-<vendor>-`) and whose unprefixed name is supported by Autoprefixer.
//!    Non-standard vendor-specific properties (such as `-webkit-font-smoothing`
//!    or `-webkit-touch-callout`) and custom properties (`--*`) are ignored.
//! 2. **`-webkit-background-size` compatibility exemption (`whatwg/compat#28`)**:
//!    In WebKit, a single length/percentage value in `-webkit-background-size`
//!    duplicates the first value for height instead of defaulting to `auto`.
//!    Therefore, `-webkit-background-size` is only reported when every
//!    comma-separated layer has either two values or a single `auto` / CSS-wide
//!    keyword (`inherit`, `initial`, `unset`, `revert`, `revert-layer`).
//! 3. **Case-preserving autofix**: Removes the leading `-\w+-` vendor prefix
//!    while preserving the casing of the remaining property name.

use crate::{
    context::LintContext,
    diagnostic::Fix,
    utils::{
        AUTOPREFIXABLE_PROPERTIES, BASIC_KEYWORDS, OptionMatcher, decl_value_raw,
        in_set_ignore_case, options_matches, parse_option_matchers,
    },
};
use oxc_css_parser::ast::{Declaration, InterpolableIdent};
use serde_json::{Map, Value};

/// Formats the diagnostic message for a disallowed vendor-prefixed property.
#[inline]
#[must_use]
pub fn rejected_message(property: &str) -> String {
    format!("Vendor-prefixed property \"{property}\"")
}

crate::define_oxstyle_rule! {
    /// Disallow vendor prefixes on properties known to Autoprefixer.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/property-no-vendor-prefix>
    ///
    /// ### What it does
    ///
    /// Enable with `true`. `ignoreProperties` matches the full prefixed name
    /// using exact strings or slash-delimited regexes. Custom properties are
    /// skipped. `-webkit-background-size` is reported only when each
    /// comma-separated part has two values or a single `auto` or CSS-wide keyword.
    /// Autofix removes the prefix from reported properties.
    ///
    /// ```css
    /// a { -o-columns: 2; } /* Fixes to columns */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, leave prefixing to a tool such as
    /// Autoprefixer, so that your styles only have the prefixes your browsers need.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { -webkit-transform: scale(1); }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { transform: scale(1); }
    /// ```
    "property-no-vendor-prefix", restriction, fix = fix;

    #[derive(Debug, Default, Clone)]
    pub struct PropertyNoVendorPrefix {
        /// Matcher patterns for `ignoreProperties`.
        ignore_properties: Vec<OptionMatcher>,
    }
}

impl PropertyNoVendorPrefix {
    /// Creates a new rule instance from the optional secondary configuration object.
    #[must_use]
    pub fn from_secondary(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore_properties: parse_option_matchers(secondary, "ignoreProperties"),
        }
    }
}

/// Upstream `vendor.unprefixed`: strips a leading `-\w+-` vendor prefix.
fn unprefixed(prop: &str) -> Option<&str> {
    let rest = prop.strip_prefix('-')?;
    let word = rest
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();
    (word > 0).then_some(())?;
    rest[word..].strip_prefix('-')
}

/// See `whatwg/compat#28`: only some `-webkit-background-size` values are safe to unprefix.
fn is_safe_webkit_background_size(value: &str) -> bool {
    value.split(',').all(|background| {
        let values: Vec<&str> = background.split_whitespace().collect();
        match values.as_slice() {
            [_, _] => true,
            [first] => *first == "auto" || BASIC_KEYWORDS.contains(first),
            _ => false,
        }
    })
}

impl crate::rules::CssRule for PropertyNoVendorPrefix {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(PropertyNoVendorPrefix::from_secondary(secondary_map))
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

crate::impl_rule_runner!(PropertyNoVendorPrefix, run = [Declaration]);

impl PropertyNoVendorPrefix {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let InterpolableIdent::Literal(ident) = &decl.name else {
            return;
        };

        let prop: &str = ident.span.slice(ctx.source);
        if options_matches(&self.ignore_properties, prop) || prop.starts_with("--") {
            return;
        }

        let Some(base) = unprefixed(prop) else {
            return;
        };

        if !in_set_ignore_case(AUTOPREFIXABLE_PROPERTIES, base) {
            return;
        }

        if prop == "-webkit-background-size"
            && !decl_value_raw(ctx.source, decl)
                .is_some_and(|(value, _)| is_safe_webkit_background_size(value))
        {
            return;
        }

        ctx.report_with_fix(
            Self::NAME,
            ident.span,
            rejected_message(prop),
            Fix::single(ident.span, base.to_string()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::rejected_message;
    use crate::tester::{Tester, reject};
    use serde_json::json;

    #[test]
    fn stylelint_default_config() {
        let pass = [
            ":root { --foo-bar: 1px; }",
            "a { color: pink; --webkit-transform: 1px; }",
            "a { transform: scale(1); }",
            "a { box-sizing: border-box; }",
            "a { -webkit-font-smoothing: antialiased; }",
            "a { -webkit-touch-callout: none; }",
            "a { -wEbKiT-tOuCh-CaLlOuT: none; }",
            "a { -WEBKIT-TOUCH-CALLOUT: none; }",
            "a { -webkit-background-size: 1px; }",
            "a { -webkit-background-size: 1px   2px ,   1px; }",
        ];

        let fail = [
            reject(
                "a { -webkit-background-size: 1px 2px; }",
                Some("a { background-size: 1px 2px; }"),
                rejected_message("-webkit-background-size"),
                (1, 5, 1, 28),
            )
            .with_edit_info(0, (4, 12, "")),
            reject(
                "a { -webkit-background-size: 1px 2px, 2px 1px; }",
                Some("a { background-size: 1px 2px, 2px 1px; }"),
                rejected_message("-webkit-background-size"),
                (1, 5, 1, 28),
            )
            .with_edit_info(0, (4, 12, "")),
            reject(
                "a { -webkit-background-size: inherit; }",
                Some("a { background-size: inherit; }"),
                rejected_message("-webkit-background-size"),
                (1, 5, 1, 28),
            )
            .with_edit_info(0, (4, 12, "")),
            reject(
                "a { -webkit-background-size: initial; }",
                Some("a { background-size: initial; }"),
                rejected_message("-webkit-background-size"),
                (1, 5, 1, 28),
            )
            .with_edit_info(0, (4, 12, "")),
            reject(
                "a { -webkit-background-size: auto; }",
                Some("a { background-size: auto; }"),
                rejected_message("-webkit-background-size"),
                (1, 5, 1, 28),
            )
            .with_edit_info(0, (4, 12, "")),
            reject(
                "a { -moz-background-size: contain; }",
                Some("a { background-size: contain; }"),
                rejected_message("-moz-background-size"),
                (1, 5, 1, 25),
            )
            .with_edit_info(0, (4, 9, "")),
            reject(
                "a { -o-background-size: cover; }",
                Some("a { background-size: cover; }"),
                rejected_message("-o-background-size"),
                (1, 5, 1, 23),
            )
            .with_edit_info(0, (4, 7, "")),
            reject(
                "a { -webkit-transform: scale(1); }",
                Some("a { transform: scale(1); }"),
                rejected_message("-webkit-transform"),
                (1, 5, 1, 22),
            )
            .with_edit_info(0, (4, 12, "")),
            reject(
                "a { -wEbKiT-tRaNsFoRm: scale(1); }",
                Some("a { tRaNsFoRm: scale(1); }"),
                rejected_message("-wEbKiT-tRaNsFoRm"),
                (1, 5, 1, 22),
            )
            .with_edit_info(0, (4, 12, "")),
            reject(
                "a { -WEBKIT-TRANSFORM: scale(1); }",
                Some("a { TRANSFORM: scale(1); }"),
                rejected_message("-WEBKIT-TRANSFORM"),
                (1, 5, 1, 22),
            )
            .with_edit_info(0, (4, 12, "")),
            reject(
                "a { -webkit-transform: scale(1); transform: scale(1); }",
                Some("a { transform: scale(1); transform: scale(1); }"),
                rejected_message("-webkit-transform"),
                (1, 5, 1, 22),
            )
            .with_edit_info(0, (4, 12, "")),
            reject(
                "a { transform: scale(1); -webkit-transform: scale(1); }",
                Some("a { transform: scale(1); transform: scale(1); }"),
                rejected_message("-webkit-transform"),
                (1, 26, 1, 43),
            )
            .with_edit_info(0, (25, 33, "")),
            reject(
                "a { -moz-transition: all 3s; }",
                Some("a { transition: all 3s; }"),
                rejected_message("-moz-transition"),
                (1, 5, 1, 20),
            )
            .with_edit_info(0, (4, 9, "")),
            reject(
                "a { -moz-columns: 2; }",
                Some("a { columns: 2; }"),
                rejected_message("-moz-columns"),
                (1, 5, 1, 17),
            )
            .with_edit_info(0, (4, 9, "")),
            reject(
                "a { -o-columns: 2; }",
                Some("a { columns: 2; }"),
                rejected_message("-o-columns"),
                (1, 5, 1, 15),
            )
            .with_edit_info(0, (4, 7, "")),
        ];

        Tester::new("property-no-vendor-prefix", json!([true]), pass, fail).test();
    }

    #[test]
    fn stylelint_ignore_properties_list() {
        let pass = [
            "a { -webkit-transform: scale(1); }",
            "a { -moz-columns: 2; }",
            "a { -webkit-animation-delay: 0.5s; }",
            "a { -webkit-ANIMATION-DeLaY: 0.5s; }",
            "a { width: 320px; }",
        ];

        let fail = [
            reject(
                "a { -webkit-border-radius: 10px; }",
                Some("a { border-radius: 10px; }"),
                rejected_message("-webkit-border-radius"),
                (1, 5, 1, 26),
            )
            .with_edit_info(0, (4, 12, "")),
            reject(
                "a { -moz-background-size: cover; }",
                Some("a { background-size: cover; }"),
                rejected_message("-moz-background-size"),
                (1, 5, 1, 25),
            )
            .with_edit_info(0, (4, 9, "")),
            reject(
                "a { -WEBKIT-tranSFoRM: translateY(-50%); }",
                Some("a { tranSFoRM: translateY(-50%); }"),
                rejected_message("-WEBKIT-tranSFoRM"),
                (1, 5, 1, 22),
            )
            .with_edit_info(0, (4, 12, "")),
        ];

        Tester::new(
            "property-no-vendor-prefix",
            json!([
                true,
                {
                    "ignoreProperties": [
                        "-webkit-transform",
                        "-moz-columns",
                        "/^-webkit-animation-/i"
                    ]
                }
            ]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_ignore_properties_regex() {
        Tester::new(
            "property-no-vendor-prefix",
            json!([true, { "ignoreProperties": ["/^-webkit-animation-/i"] }]),
            ["a { -webkit-animation-delay: 0.5s; }"],
            [reject(
                "a { -webkit-border-radius: 10px; }",
                Some("a { border-radius: 10px; }"),
                rejected_message("-webkit-border-radius"),
                (1, 5, 1, 26),
            )
            .with_edit_info(0, (4, 12, ""))],
        )
        .test();
    }

    #[test]
    fn webkit_background_size_edge_cases() {
        let pass = [
            "a { -webkit-background-size: cover; }",
            "a { -webkit-background-size: contain; }",
            "a { -webkit-background-size: 1px 2px 3px; }",
        ];

        let fail = [
            reject(
                "a { -webkit-background-size: unset; }",
                Some("a { background-size: unset; }"),
                rejected_message("-webkit-background-size"),
                (1, 5, 1, 28),
            )
            .with_edit_info(0, (4, 12, "")),
            reject(
                "a { -webkit-background-size: revert; }",
                Some("a { background-size: revert; }"),
                rejected_message("-webkit-background-size"),
                (1, 5, 1, 28),
            )
            .with_edit_info(0, (4, 12, "")),
        ];

        Tester::new("property-no-vendor-prefix", json!(true), pass, fail).test();
    }
}
