//! Disallows shorthand properties that override related longhand properties
//! (`declaration-block-no-shorthand-property-overrides`).
//!

//!
//! # Checked Constructs
//!
//! 1. **Longhand sub-properties**: reports when a shorthand declaration appears
//!    after any of its constituent longhand properties in the same declaration
//!    block (from `longhandSubPropertiesOfShorthandProperties`).
//! 2. **Reset-to-initial properties**: reports when a shorthand declaration
//!    appears after a property that it implicitly resets to its initial value
//!    (from `shorthandToResetToInitialProperty`, e.g. `font-size-adjust` before
//!    `font`, or `border-image` before `border`).
//! 3. **Flow-relative properties overridden by physical shorthands**: reports
//!    when a physical shorthand declaration appears after a corresponding
//!    flow-relative property (from `physicalShorthandToFlowRelativeProperties`,
//!    e.g. `padding-inline` before `padding`).
//! 4. **Vendor prefixes**: properties are matched within the same lowercase
//!    vendor prefix group (e.g. `-webkit-transition` overrides
//!    `-webkit-transition-property`, but `transition` does not).

use std::collections::HashMap;

use oxc_css_parser::ast::{InterpolableIdent, Statement};

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        longhand_sub_properties_of_shorthand, physical_shorthand_to_flow_relative_properties,
        shorthand_to_reset_to_initial_property, vendor_prefix,
    },
};

crate::define_oxstyle_rule! {
    /// Reports shorthand declarations that override an earlier property in the same block.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/declaration-block-no-shorthand-property-overrides>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `true`. This includes properties reset by the
    /// shorthand, such as `font-size-adjust` before `font`. Properties with
    /// different vendor prefixes are checked separately.
    ///
    /// ```css
    /// a { padding-inline: 5px; padding: 10px; } /* reports padding */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid longhands that a later shorthand silently undoes. Browsers
    /// [reset every longhand a shorthand covers](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Cascade/Shorthand_properties#omitting_properties).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    ///   padding-left: 10px;
    ///   padding: 20px;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { padding: 10px; padding-left: 20px; }
    /// ```
    "declaration-block-no-shorthand-property-overrides", suspicious, recommended = true, short_description = "Disallow shorthand properties that override related longhand properties";
    #[derive(Debug, Default, Clone)]
    pub struct DeclarationBlockNoShorthandPropertyOverrides;
}

impl CssRule for DeclarationBlockNoShorthandPropertyOverrides {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::SimpleBlock(block) = node.kind() else {
            return;
        };
        if block.statements.len() < 2 {
            return;
        }

        // Maps lowercase full property name (e.g. `-webkit-transition-property`)
        // to the most recently seen raw property name in the current block.
        let mut declarations = HashMap::<String, &'a str>::with_capacity(block.statements.len());
        let mut lookup_buf = String::new();

        for statement in block.statements {
            let Statement::Declaration(decl) = statement else {
                continue;
            };
            let InterpolableIdent::Literal(ident) = &decl.name else {
                continue;
            };
            if decl.name_prefix || decl.name_suffix || decl.less_property_merge.is_some() {
                continue;
            }
            let raw = ident.span.slice(ctx.source);
            if raw.starts_with("--") {
                continue;
            }

            let lower = raw.to_ascii_lowercase();
            let prefix = vendor_prefix(&lower).unwrap_or_default();
            let property = &lower[prefix.len()..];

            let sub_props = longhand_sub_properties_of_shorthand(property).unwrap_or_default();
            let resettables = shorthand_to_reset_to_initial_property(property).unwrap_or_default();
            let flow_relatives =
                physical_shorthand_to_flow_relative_properties(property).unwrap_or_default();

            if !sub_props.is_empty() || !resettables.is_empty() || !flow_relatives.is_empty() {
                let iter = sub_props
                    .iter()
                    .chain(resettables.iter().filter(|p| !sub_props.contains(p)))
                    .chain(
                        flow_relatives
                            .iter()
                            .filter(|p| !sub_props.contains(p) && !resettables.contains(p)),
                    );

                for &overridden in iter {
                    let existing = if prefix.is_empty() {
                        declarations.get(overridden)
                    } else {
                        lookup_buf.clear();
                        lookup_buf.push_str(prefix);
                        lookup_buf.push_str(overridden);
                        declarations.get(lookup_buf.as_str())
                    };

                    if let Some(&original) = existing {
                        ctx.report(
                            Self::NAME,
                            ident.span,
                            format!("Overridden property \"{original}\" by shorthand \"{raw}\""),
                        );
                    }
                }
            }

            declarations.insert(lower, raw);
        }
    }
}

crate::impl_rule_runner!(
    DeclarationBlockNoShorthandPropertyOverrides,
    run = [SimpleBlock]
);

#[cfg(test)]
mod tests {
    use super::DeclarationBlockNoShorthandPropertyOverrides;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = DeclarationBlockNoShorthandPropertyOverrides::NAME;

    fn rejected(shorthand: &str, original: &str) -> String {
        format!("Overridden property \"{original}\" by shorthand \"{shorthand}\"")
    }

    #[test]
    fn stylelint_default_options() {
        let pass = vec![
            "a { padding: 10px; }",
            "a { padding: 10px; padding-left: 20px; }",
            "@media (color) { padding: 10px; padding-left: 20px; }",
            "a { @media (color) { padding: 10px; padding-left: 20px; }}",
            "a { padding-left: 10px; { b { padding: 20px; }}}",
            "a { border-top-width: 1px; top: 0; bottom: 3px; border-bottom: 2px solid blue; }",
            "a { transition-property: opacity; } a { transition: opacity 1s linear; }",
            "a { -webkit-transition-property: opacity; transition: opacity 1s linear; }",
            "a { transition-property: opacity; -webkit-transition: opacity 1s linear; }",
            "a { padding-left: 10px; padding-inline: 5px; }",
            "a { padding: 10px; padding-inline: 5px; }",
            "a { padding-inline-start: 5px; padding-block: 10px; }",
            "a { padding-inline: 5px; padding-block: 10px; }",
            "a { padding-inline: 5px; padding-left: 10px; }",
            "a { padding-inline: 5px; margin: 10px; }",
            "a { border-block: 1px solid; border-width: 2px; }",
            "a { border-inline-start-color: red; border-style: solid; }",
            "a { border-start-start-radius: 2px; border: 1px solid; }",
            "a { overflow: auto; overflow-inline: hidden; }",
        ];

        let fail = vec![
            reject(
                "a { padding-left: 10px; padding: 20px; }",
                None,
                rejected("padding", "padding-left"),
                (1, 25, 1, 32),
            ),
            reject(
                "a { padding-inline: 5px; padding: 10px; }",
                None,
                rejected("padding", "padding-inline"),
                (1, 26, 1, 33),
            ),
            reject(
                "a { contain-intrinsic-width: 100px; contain-intrinsic-size: auto 200px; }",
                None,
                rejected("contain-intrinsic-size", "contain-intrinsic-width"),
                (1, 37, 1, 59),
            ),
            reject(
                "a { contain-intrinsic-inline-size: 100px; contain-intrinsic-size: auto 200px; }",
                None,
                rejected("contain-intrinsic-size", "contain-intrinsic-inline-size"),
                (1, 43, 1, 65),
            ),
            reject(
                "a { border-inline-start-width: 1px; border: 20px dashed black; }",
                None,
                rejected("border", "border-inline-start-width"),
                (1, 37, 1, 43),
            ),
            reject(
                "a { PADDING-INLINE: 5PX; PADDING: 10PX; }",
                None,
                rejected("PADDING", "PADDING-INLINE"),
                (1, 26, 1, 33),
            ),
            reject_warnings(
                "a { border-block: 1px solid; border-inline-width: 2px; border: 1px solid; }",
                None,
                vec![
                    (rejected("border", "border-block"), (1, 56, 1, 62)),
                    (rejected("border", "border-inline-width"), (1, 56, 1, 62)),
                ],
            ),
            reject(
                "a { border-width: 20px; border: 1px solid black; }",
                None,
                rejected("border", "border-width"),
                (1, 25, 1, 31),
            ),
            reject(
                "a { border-color: red; border: 1px solid black; }",
                None,
                rejected("border", "border-color"),
                (1, 24, 1, 30),
            ),
            reject(
                "a { border-style: dotted; border: 1px solid black; }",
                None,
                rejected("border", "border-style"),
                (1, 27, 1, 33),
            ),
            reject(
                "a { border-image: url(\"foo.png\"); border: 1px solid black; }",
                None,
                rejected("border", "border-image"),
                (1, 35, 1, 41),
            ),
            reject(
                "a { border-image-source: url(\"foo.png\"); border: 1px solid black; }",
                None,
                rejected("border", "border-image-source"),
                (1, 42, 1, 48),
            ),
            reject(
                "a { pAdDiNg-lEfT: 10Px; pAdDiNg: 20Px; }",
                None,
                rejected("pAdDiNg", "pAdDiNg-lEfT"),
                (1, 25, 1, 32),
            ),
            reject(
                "a { PADDING-LEFT: 10PX; PADDING: 20PX; }",
                None,
                rejected("PADDING", "PADDING-LEFT"),
                (1, 25, 1, 32),
            ),
            reject(
                "a { padding-left: 10px; { b { padding-top: 10px; padding: 20px; }}}",
                None,
                rejected("padding", "padding-top"),
                (1, 50, 1, 57),
            ),
            reject(
                "a { border-top-width: 1px; top: 0; bottom: 3px; border: 2px solid blue; }",
                None,
                rejected("border", "border-top-width"),
                (1, 49, 1, 55),
            ),
            reject(
                "a { transition-property: opacity; transition: opacity 1s linear; }",
                None,
                rejected("transition", "transition-property"),
                (1, 35, 1, 45),
            ),
            reject(
                "a { background-repeat: no-repeat; background: url(lion.png); }",
                None,
                rejected("background", "background-repeat"),
                (1, 35, 1, 45),
            ),
            reject(
                "@media (color) { background-repeat: no-repeat; background: url(lion.png); }",
                None,
                rejected("background", "background-repeat"),
                (1, 48, 1, 58),
            ),
            reject(
                "a { @media (color) { background-repeat: no-repeat; background: url(lion.png); }}",
                None,
                rejected("background", "background-repeat"),
                (1, 52, 1, 62),
            ),
            reject(
                "a { -webkit-transition-property: opacity; -webkit-transition: opacity 1s linear; }",
                None,
                rejected("-webkit-transition", "-webkit-transition-property"),
                (1, 43, 1, 61),
            ),
            reject(
                "a { -WEBKIT-transition-property: opacity; -webKIT-transition: opacity 1s linear; }",
                None,
                rejected("-webKIT-transition", "-WEBKIT-transition-property"),
                (1, 43, 1, 61),
            ),
            reject(
                "a { font-variant: small-caps; font: sans-serif; }",
                None,
                rejected("font", "font-variant"),
                (1, 31, 1, 35),
            ),
            reject(
                "a { font-variant: all-small-caps; font: sans-serif; }",
                None,
                rejected("font", "font-variant"),
                (1, 35, 1, 39),
            ),
            reject(
                "a { font-size-adjust: 0.545; font: Verdana; }",
                None,
                rejected("font", "font-size-adjust"),
                (1, 30, 1, 34),
            ),
            reject(
                "a { font-variant-caps: small-caps; font-variant: normal; }",
                None,
                rejected("font-variant", "font-variant-caps"),
                (1, 36, 1, 48),
            ),
        ];

        Tester::new(RULE_NAME, json!([true]), pass, fail).test();
    }

    #[test]
    fn additional_edge_cases() {
        let pass = [
            "a { padding-inline: 5px; & b { padding: 10px; } }",
            "a { --padding-left: 10px; --padding: 20px; }",
        ];
        let fail = [
            reject(
                "a { padding-left: 0; PADDING-LEFT: 5px; padding: 10px; }",
                None,
                rejected("padding", "PADDING-LEFT"),
                (1, 41, 1, 48),
            ),
            reject_warnings(
                "a { border-inline-width: 2px; border-block: 1px solid; border: 1px solid; }",
                None,
                vec![
                    (rejected("border", "border-block"), (1, 56, 1, 62)),
                    (rejected("border", "border-inline-width"), (1, 56, 1, 62)),
                ],
            ),
        ];
        Tester::new(RULE_NAME, json!([true]), pass, fail).test();
    }
}
