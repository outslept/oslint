//! Disallows unknown properties (`property-no-unknown`).
//!
//! # Checked Constructs
//!
//! 1. **Standard CSS declarations**: Validates property names against known CSS
//!    specifications and `previouslyKnownProperties`.
//! 2. **At-rule descriptors (`isDescriptorDeclaration`)**: Skips declarations
//!    that belong to at-rules other than nesting-supported conditional/grouping
//!    at-rules (`@container`, `@layer`, `@media`, `@scope`, `@starting-style`,
//!    `@supports`), unless enclosed within a style rule or `@keyframes` block.
//! 3. **Vendor-prefixed properties**: Skipped by default unless `checkPrefixed`
//!    is `true`, in which case vendor-prefixed properties are checked against
//!    `previouslyKnownPrefixedProperties`.
//! 4. **Custom properties & preprocessor syntax**: Skips `--*` custom
//!    properties, custom property sets (`--foo: { ... }`), SCSS/Less variables
//!    and interpolations (`$var`, `namespace.$var`, `@var`, `#{...}`, `@{...}`),
//!    SCSS nested properties (`border: { style: solid; }`), Less property
//!    merges (`transform+`, `transform+_`), and Less detached rulesets.

use crate::{
    context::LintContext,
    lint::{
        semantic::{AstKind, AstNode},
        standard::nearest_container_ancestor,
    },
    utils::{
        OptionMatcher, is_custom_property, is_standard_syntax_property, options_matches,
        parse_option_matchers, secondary_bool, vendor_prefix,
    },
};
use oxc_css_parser::{
    Span,
    ast::{Declaration, InterpolableIdent},
};
use serde_json::{Map, Value};

/// Whether `property` is a known standard CSS property (case-insensitive).
#[must_use]
pub(crate) fn is_known_property(property: &str) -> bool {
    KNOWN_PROPERTIES.contains(&property.to_ascii_lowercase().as_str())
}

/// Formats the diagnostic message for an unknown property name.
#[inline]
#[must_use]
pub fn rejected_message(property: &str) -> String {
    format!("Unknown property \"{property}\"")
}

crate::define_oxstyle_rule! {
    /// Report property names not found in oxstyle's known-property tables.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/property-no-unknown>
    ///
    /// ### What it does
    ///
    /// Enable with `true`. `ignoreProperties`, `ignoreSelectors`, and
    /// `ignoreAtRules` accept exact strings or slash-delimited regexes. Selector
    /// matches use the full selector text; at-rule names omit `@`. Vendor-prefixed
    /// properties are skipped unless `checkPrefixed` is `true`. Custom properties,
    /// declarations in `@font-face` or Less detached rulesets, and declarations
    /// inside at-rules without an enclosing style rule are skipped.
    ///
    /// ```css
    /// a { wdth: 10px; } /* Unknown property */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid mistyped properties, e.g. `colour`. Browsers
    /// [ignore the whole declaration](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Syntax/Error_handling#errors_within_css_declaration_blocks).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    ///   colr: blue;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    ///   color: green;
    /// }
    /// ```
    "property-no-unknown", correctness, recommended = true;

    #[derive(Debug, Default, Clone)]
    pub struct PropertyNoUnknown {
        /// Matcher patterns for `ignoreProperties`.
        ignore_properties: Vec<OptionMatcher>,
        /// Matcher patterns for `ignoreSelectors`.
        ignore_selectors: Vec<OptionMatcher>,
        /// Matcher patterns for `ignoreAtRules`.
        ignore_at_rules: Vec<OptionMatcher>,
        /// Whether vendor-prefixed properties should be checked (`checkPrefixed`).
        check_prefixed: bool,
    }
}

impl PropertyNoUnknown {
    /// Creates a new rule instance from the optional secondary configuration object.
    #[must_use]
    pub fn from_config(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore_properties: parse_option_matchers(secondary, "ignoreProperties"),
            ignore_selectors: parse_option_matchers(secondary, "ignoreSelectors"),
            ignore_at_rules: parse_option_matchers(secondary, "ignoreAtRules"),
            check_prefixed: secondary_bool(secondary, "checkPrefixed").unwrap_or(false),
        }
    }
}

/// At-rules that support direct style declarations (`nestingSupportedAtKeywords` in Stylelint).
const NESTING_SUPPORTED_AT_KEYWORDS: &[&str] = &[
    "container",
    "layer",
    "media",
    "scope",
    "starting-style",
    "supports",
];

/// Previously known vendor-prefixed properties accepted when `checkPrefixed: true`.
const KNOWN_PREFIXED_PROPERTIES: &[&str] = &[
    "-webkit-overflow-scrolling",
    "-moz-box-flex",
    "-khtml-opacity",
    "-moz-align-self",
];

/// Known standard CSS properties (including SVG presentation attributes and `previouslyKnownProperties`).
const KNOWN_PROPERTIES: &[&str] = &[
    "accent-color",
    "align-content",
    "align-items",
    "align-self",
    "alignment-baseline",
    "all",
    "anchor-name",
    "anchor-scope",
    "animation",
    "animation-composition",
    "animation-delay",
    "animation-direction",
    "animation-duration",
    "animation-fill-mode",
    "animation-iteration-count",
    "animation-name",
    "animation-play-state",
    "animation-range",
    "animation-range-end",
    "animation-range-start",
    "animation-timeline",
    "animation-timing-function",
    "appearance",
    "aspect-ratio",
    "backdrop-filter",
    "backface-visibility",
    "background",
    "background-attachment",
    "background-blend-mode",
    "background-clip",
    "background-color",
    "background-image",
    "background-origin",
    "background-position",
    "background-position-x",
    "background-position-y",
    "background-repeat",
    "background-size",
    "baseline-shift",
    "baseline-source",
    "block-size",
    "border",
    "border-block",
    "border-block-color",
    "border-block-end",
    "border-block-end-color",
    "border-block-end-style",
    "border-block-end-width",
    "border-block-start",
    "border-block-start-color",
    "border-block-start-style",
    "border-block-start-width",
    "border-block-style",
    "border-block-width",
    "border-bottom",
    "border-bottom-color",
    "border-bottom-left-radius",
    "border-bottom-right-radius",
    "border-bottom-style",
    "border-bottom-width",
    "border-collapse",
    "border-color",
    "border-end-end-radius",
    "border-end-start-radius",
    "border-image",
    "border-image-outset",
    "border-image-repeat",
    "border-image-slice",
    "border-image-source",
    "border-image-width",
    "border-inline",
    "border-inline-color",
    "border-inline-end",
    "border-inline-end-color",
    "border-inline-end-style",
    "border-inline-end-width",
    "border-inline-start",
    "border-inline-start-color",
    "border-inline-start-style",
    "border-inline-start-width",
    "border-inline-style",
    "border-inline-width",
    "border-left",
    "border-left-color",
    "border-left-style",
    "border-left-width",
    "border-radius",
    "border-right",
    "border-right-color",
    "border-right-style",
    "border-right-width",
    "border-spacing",
    "border-start-end-radius",
    "border-start-start-radius",
    "border-style",
    "border-top",
    "border-top-color",
    "border-top-left-radius",
    "border-top-right-radius",
    "border-top-style",
    "border-top-width",
    "border-width",
    "bottom",
    "box-decoration-break",
    "box-reflect",
    "box-shadow",
    "box-sizing",
    "break-after",
    "break-before",
    "break-inside",
    "caption-side",
    "caret-color",
    "clear",
    "clip",
    "clip-path",
    "clip-rule",
    "color",
    "color-interpolation",
    "color-interpolation-filters",
    "color-rendering",
    "color-scheme",
    "column-count",
    "column-fill",
    "column-gap",
    "column-rule",
    "column-rule-color",
    "column-rule-style",
    "column-rule-width",
    "column-span",
    "column-width",
    "columns",
    "contain",
    "contain-intrinsic-block-size",
    "contain-intrinsic-height",
    "contain-intrinsic-inline-size",
    "contain-intrinsic-size",
    "contain-intrinsic-width",
    "container",
    "container-name",
    "container-type",
    "content",
    "content-visibility",
    "corner-shape",
    "counter-increment",
    "counter-reset",
    "counter-set",
    "cursor",
    "cx",
    "cy",
    "d",
    "direction",
    "display",
    "dominant-baseline",
    "empty-cells",
    "field-sizing",
    "fill",
    "fill-opacity",
    "fill-rule",
    "filter",
    "flex",
    "flex-basis",
    "flex-direction",
    "flex-flow",
    "flex-grow",
    "flex-shrink",
    "flex-wrap",
    "flood-color",
    "flood-opacity",
    "float",
    "font",
    "font-display",
    "font-family",
    "font-feature-settings",
    "font-kerning",
    "font-language-override",
    "font-optical-sizing",
    "font-palette",
    "font-size",
    "font-size-adjust",
    "font-smooth",
    "font-smoothing",
    "font-stretch",
    "font-style",
    "font-synthesis",
    "font-synthesis-position",
    "font-synthesis-small-caps",
    "font-synthesis-style",
    "font-synthesis-weight",
    "font-variant",
    "font-variant-alternates",
    "font-variant-caps",
    "font-variant-east-asian",
    "font-variant-emoji",
    "font-variant-ligatures",
    "font-variant-numeric",
    "font-variant-position",
    "font-variation-settings",
    "font-weight",
    "forced-color-adjust",
    "gap",
    "grid",
    "grid-area",
    "grid-auto-columns",
    "grid-auto-flow",
    "grid-auto-rows",
    "grid-column",
    "grid-column-end",
    "grid-column-gap",
    "grid-column-start",
    "grid-gap",
    "grid-row",
    "grid-row-end",
    "grid-row-gap",
    "grid-row-start",
    "grid-template",
    "grid-template-areas",
    "grid-template-columns",
    "grid-template-rows",
    "hanging-punctuation",
    "height",
    "hyphenate-character",
    "hyphenate-limit-chars",
    "hyphens",
    "image-orientation",
    "image-rendering",
    "image-resolution",
    "inherits",
    "initial-letter",
    "initial-value",
    "inline-size",
    "inset",
    "inset-block",
    "inset-block-end",
    "inset-block-start",
    "inset-inline",
    "inset-inline-end",
    "inset-inline-start",
    "interpolate-size",
    "isolation",
    "justify-content",
    "justify-items",
    "justify-self",
    "left",
    "letter-spacing",
    "lighting-color",
    "line-break",
    "line-clamp",
    "line-height",
    "list-style",
    "list-style-image",
    "list-style-position",
    "list-style-type",
    "margin",
    "margin-block",
    "margin-block-end",
    "margin-block-start",
    "margin-bottom",
    "margin-inline",
    "margin-inline-end",
    "margin-inline-start",
    "margin-left",
    "margin-right",
    "margin-top",
    "marker",
    "marker-end",
    "marker-mid",
    "marker-start",
    "mask",
    "mask-border",
    "mask-border-mode",
    "mask-border-outset",
    "mask-border-repeat",
    "mask-border-slice",
    "mask-border-source",
    "mask-border-width",
    "mask-clip",
    "mask-composite",
    "mask-image",
    "mask-mode",
    "mask-origin",
    "mask-position",
    "mask-repeat",
    "mask-size",
    "mask-type",
    "math-depth",
    "math-shift",
    "math-style",
    "max-block-size",
    "max-height",
    "max-inline-size",
    "max-width",
    "min-block-size",
    "min-height",
    "min-inline-size",
    "min-width",
    "mix-blend-mode",
    "navigation",
    "object-fit",
    "object-position",
    "offset",
    "offset-anchor",
    "offset-distance",
    "offset-path",
    "offset-position",
    "offset-rotate",
    "opacity",
    "order",
    "orphans",
    "outline",
    "outline-color",
    "outline-offset",
    "outline-style",
    "outline-width",
    "overflow",
    "overflow-anchor",
    "overflow-block",
    "overflow-clip-margin",
    "overflow-inline",
    "overflow-wrap",
    "overflow-x",
    "overflow-y",
    "overlay",
    "overscroll-behavior",
    "overscroll-behavior-block",
    "overscroll-behavior-inline",
    "overscroll-behavior-x",
    "overscroll-behavior-y",
    "padding",
    "padding-block",
    "padding-block-end",
    "padding-block-start",
    "padding-bottom",
    "padding-inline",
    "padding-inline-end",
    "padding-inline-start",
    "padding-left",
    "padding-right",
    "padding-top",
    "page",
    "page-break-after",
    "page-break-before",
    "page-break-inside",
    "paint-order",
    "perspective",
    "perspective-origin",
    "place-content",
    "place-items",
    "place-self",
    "pointer-events",
    "position",
    "position-anchor",
    "position-area",
    "position-try",
    "position-try-fallbacks",
    "position-try-order",
    "position-visibility",
    "print-color-adjust",
    "quotes",
    "r",
    "resize",
    "right",
    "rotate",
    "row-gap",
    "ruby-align",
    "ruby-position",
    "rx",
    "ry",
    "scale",
    "scroll-behavior",
    "scroll-margin",
    "scroll-margin-block",
    "scroll-margin-block-end",
    "scroll-margin-block-start",
    "scroll-margin-bottom",
    "scroll-margin-inline",
    "scroll-margin-inline-end",
    "scroll-margin-inline-start",
    "scroll-margin-left",
    "scroll-margin-right",
    "scroll-margin-top",
    "scroll-padding",
    "scroll-padding-block",
    "scroll-padding-block-end",
    "scroll-padding-block-start",
    "scroll-padding-bottom",
    "scroll-padding-inline",
    "scroll-padding-inline-end",
    "scroll-padding-inline-start",
    "scroll-padding-left",
    "scroll-padding-right",
    "scroll-padding-top",
    "scroll-snap-align",
    "scroll-snap-stop",
    "scroll-snap-type",
    "scroll-timeline",
    "scroll-timeline-axis",
    "scroll-timeline-name",
    "scrollbar-color",
    "scrollbar-gutter",
    "scrollbar-width",
    "shape-image-threshold",
    "shape-margin",
    "shape-outside",
    "shape-rendering",
    "size",
    "size-adjust",
    "speak",
    "src",
    "stop-color",
    "stop-opacity",
    "stroke",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-opacity",
    "stroke-width",
    "syntax",
    "tab-size",
    "table-layout",
    "text-align",
    "text-align-last",
    "text-anchor",
    "text-box",
    "text-box-edge",
    "text-box-trim",
    "text-combine-upright",
    "text-decoration",
    "text-decoration-color",
    "text-decoration-line",
    "text-decoration-skip",
    "text-decoration-skip-ink",
    "text-decoration-style",
    "text-decoration-thickness",
    "text-emphasis",
    "text-emphasis-color",
    "text-emphasis-position",
    "text-emphasis-style",
    "text-indent",
    "text-justify",
    "text-orientation",
    "text-overflow",
    "text-rendering",
    "text-shadow",
    "text-size-adjust",
    "text-spacing-trim",
    "text-transform",
    "text-underline-offset",
    "text-underline-position",
    "text-wrap",
    "text-wrap-mode",
    "text-wrap-style",
    "timeline-scope",
    "top",
    "touch-action",
    "transform",
    "transform-box",
    "transform-origin",
    "transform-style",
    "transition",
    "transition-behavior",
    "transition-delay",
    "transition-duration",
    "transition-property",
    "transition-timing-function",
    "translate",
    "unicode-bidi",
    "unicode-range",
    "user-select",
    "vector-effect",
    "vertical-align",
    "view-timeline",
    "view-timeline-axis",
    "view-timeline-inset",
    "view-timeline-name",
    "view-transition-class",
    "view-transition-name",
    "visibility",
    "white-space",
    "white-space-collapse",
    "widows",
    "width",
    "will-change",
    "word-break",
    "word-spacing",
    "word-wrap",
    "writing-mode",
    "x",
    "y",
    "z-index",
    "zoom",
];

/// Checks whether a declaration is an at-rule descriptor (`isDescriptorDeclaration` in Stylelint).
///
/// Walks ancestors from the declaration toward the stylesheet root:
/// - If a `QualifiedRule` or `KeyframeBlock` is encountered first, the declaration is a style property (`false`).
/// - If an `AtRule` whose name is not in `NESTING_SUPPORTED_AT_KEYWORDS` is encountered, it is a descriptor (`true`).
fn is_descriptor_declaration(ctx: &LintContext<'_>, node: &AstNode<'_>) -> bool {
    for ancestor in ctx.nodes().ancestors(node.id()) {
        match ancestor.kind() {
            AstKind::QualifiedRule(_) | AstKind::KeyframeBlock(_) => return false,
            AstKind::AtRule(at_rule) => {
                let name_lower = at_rule.name.name.to_ascii_lowercase();
                if !NESTING_SUPPORTED_AT_KEYWORDS.contains(&name_lower.as_str()) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

impl crate::rules::CssRule for PropertyNoUnknown {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(PropertyNoUnknown::from_config(secondary_map))
    }
    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        self.check_declaration(decl, node, ctx);
    }
}

crate::impl_rule_runner!(PropertyNoUnknown, run = [Declaration]);

impl PropertyNoUnknown {
    fn check_declaration<'a>(
        &self,
        decl: &'a Declaration<'a>,
        node: &AstNode<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if !ctx.is_standard_declaration(decl) || is_descriptor_declaration(ctx, node) {
            return;
        }

        let InterpolableIdent::Literal(ident) = &decl.name else {
            return;
        };

        let raw_prop: &str = ident.name;
        let (prop, span) = raw_prop
            .strip_prefix('*')
            .map_or((raw_prop, ident.span), |stripped| {
                (
                    stripped,
                    Span {
                        start: ident.span.start + 1,
                        end: ident.span.end,
                    },
                )
            });

        if !is_standard_syntax_property(prop) || is_custom_property(prop) {
            return;
        }

        if !self.check_prefixed && vendor_prefix(prop).is_some() {
            return;
        }

        if options_matches(&self.ignore_properties, prop) {
            return;
        }

        if let Some(AstKind::QualifiedRule(rule)) = nearest_container_ancestor(ctx, node)
            && options_matches(&self.ignore_selectors, ctx.slice(rule.selector.span).trim())
        {
            return;
        }

        if ctx.nodes().ancestors(node.id()).any(|ancestor| {
            matches!(
                ancestor.kind(),
                AstKind::AtRule(at_rule) if options_matches(&self.ignore_at_rules, at_rule.name.name)
            )
        }) {
            return;
        }

        let lower = prop.to_ascii_lowercase();
        if KNOWN_PROPERTIES.contains(&lower.as_str())
            || (self.check_prefixed
                && (KNOWN_PREFIXED_PROPERTIES.contains(&lower.as_str())
                    || crate::utils::PREVIOUSLY_KNOWN_PREFIXED_PROPERTIES
                        .contains(&lower.as_str())))
        {
            return;
        }

        ctx.report(Self::NAME, span, rejected_message(prop));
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
            ".foo { color: green; }",
            ".foo { COLoR: green; }",
            ".foo { fill: black; }",
            ".foo { corner-shape: bevel; }",
            ".foo { -webkit-align-self: center; }",
            ".foo { align-self: center; }",
            ".foo { --bg-color: white; }",
            ".foo { -moz-align-self: center; }",
            ".foo { *width: 100px; }",
            ".foo { --custom-property-set: { colr: blue; } }",
            "@font-face { foo: 0; }",
            "@position-try --foo { @supports (bar: 0) { bar: 0 } }",
            "@foo { bar: 0; }",
        ];

        let fail = [
            reject(
                ".foo { colr: blue; }",
                None,
                rejected_message("colr"),
                (1, 8, 1, 12),
            ),
            reject(
                ".foo { COLR: blue; }",
                None,
                rejected_message("COLR"),
                (1, 8, 1, 12),
            ),
            reject(
                ".foo {\n  colr: blue;\n}",
                None,
                rejected_message("colr"),
                (2, 3, 2, 7),
            ),
            reject(
                ".foo { wdth: 100px; }",
                None,
                rejected_message("wdth"),
                (1, 8, 1, 12),
            ),
            reject(
                ".foo { *wdth: 100px; }",
                None,
                rejected_message("wdth"),
                (1, 9, 1, 13),
            ),
            reject(
                ":export { my-property: red; }",
                None,
                rejected_message("my-property"),
                (1, 11, 1, 22),
            ),
            reject(
                "@-moz-document url-prefix() { .foo { colr: blue; } }",
                None,
                rejected_message("colr"),
                (1, 38, 1, 42),
            ),
            reject(
                "@foo { .foo { bar: 0; } }",
                None,
                rejected_message("bar"),
                (1, 15, 1, 18),
            ),
        ];

        Tester::new("property-no-unknown", json!([true]), pass, fail).test();
    }

    #[test]
    fn stylelint_scss() {
        let pass = [
            ".foo { $bgColor: white; }",
            ".foo { namespace.$bgColor: white; }",
            ".foo { #{$prop}: black; }",
            ".foo { border: { style: solid; } }",
        ];

        Tester::new("property-no-unknown", json!([true]), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_less() {
        let pass = [
            ".foo { @bgColor: white; }",
            ".foo { @{prop}: black; }",
            ".foo { transform+: rotate(15deg); }",
            ".foo { transform+_: rotate(15deg); }",
            "@foo: { prop: red; }",
        ];

        Tester::new("property-no-unknown", json!([true]), pass, [])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_ignore_properties_and_check_prefixed() {
        let pass = [
            ".foo { -webkit-overflow-scrolling: auto; }",
            ".foo { -moz-overflow-scrolling: auto; }",
            ".foo { my-property: 1; }",
            ".foo { my-other-property: 1; }",
        ];

        let fail = [
            reject(
                ".foo { overflow-scrolling: auto; }",
                None,
                rejected_message("overflow-scrolling"),
                (1, 8, 1, 26),
            ),
            reject(
                ".foo { not-my-property: 1; }",
                None,
                rejected_message("not-my-property"),
                (1, 8, 1, 23),
            ),
        ];

        Tester::new(
            "property-no-unknown",
            json!([
                true,
                {
                    "ignoreProperties": ["-moz-overflow-scrolling", "/^my-/"],
                    "checkPrefixed": true
                }
            ]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_ignore_properties_regex_only() {
        Tester::new(
            "property-no-unknown",
            json!([
                true,
                {
                    "ignoreProperties": ["/^my-/"],
                    "checkPrefixed": true
                }
            ]),
            [".foo { my-property: 1; }"],
            [reject(
                ".foo { not-my-property: 1; }",
                None,
                rejected_message("not-my-property"),
                (1, 8, 1, 23),
            )],
        )
        .test();
    }

    #[test]
    fn stylelint_check_prefixed() {
        let pass = [
            "a { -webkit-overflow-scrolling: auto; }",
            "a { -moz-box-flex: 0; }",
            "a { -khtml-opacity: 0.5; }",
            "a { -moz-align-self: center; }",
            "@view-transition { navigation: auto }",
        ];

        let fail = [reject(
            ".foo { -moz-overflow-scrolling: auto; }",
            None,
            rejected_message("-moz-overflow-scrolling"),
            (1, 8, 1, 31),
        )];

        Tester::new(
            "property-no-unknown",
            json!([true, { "checkPrefixed": true }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_ignore_selectors_strings() {
        let pass = [":export { my-property: 1; }"];

        let fail = [
            reject(
                ":not-export { my-property: 1; }",
                None,
                rejected_message("my-property"),
                (1, 15, 1, 26),
            ),
            reject(
                ":import(\"path/to/file.css\") { my-property: 1; }",
                None,
                rejected_message("my-property"),
                (1, 31, 1, 42),
            ),
        ];

        Tester::new(
            "property-no-unknown",
            json!([true, { "ignoreSelectors": [":export", ":import"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_ignore_selectors_regex() {
        let pass = [
            ":export { my-property: 1; }",
            ":import(\"path/to/file.css\") { my-property: 1; }",
        ];

        let fail = [reject(
            ":exprat { my-property: 1; }",
            None,
            rejected_message("my-property"),
            (1, 11, 1, 22),
        )];

        Tester::new(
            "property-no-unknown",
            json!([true, { "ignoreSelectors": ["/:export/", "/^:import/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_ignore_at_rules() {
        let pass = [
            "@supports (display: grid) { my-property: 1; }",
            "@layer { foo: 1; }",
            "@supports (display:grid) { @media (min-width: 10px) { foo: 1; } }",
            "@supports (display:grid) { @media (min-width: 10px) { a { foo: 1; } } }",
            "@layer { a { foo: 1; } }",
        ];

        let fail = [
            reject(
                "@media screen { a { foo: 1; } }",
                None,
                rejected_message("foo"),
                (1, 21, 1, 24),
            ),
            reject("a { foo: 1; }", None, rejected_message("foo"), (1, 5, 1, 8)),
        ];

        Tester::new(
            "property-no-unknown",
            json!([true, { "ignoreAtRules": ["supports", "/^lay/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn size_adjust_and_keyframes_regression() {
        let pass = [
            "a { size-adjust: 100%; }",
            "a { font-smooth: always; }",
            "@keyframes spin { from { transform: rotate(0deg); } }",
        ];

        let fail = [
            reject(
                "@keyframes spin { from { unknown-prop: 1; } }",
                None,
                rejected_message("unknown-prop"),
                (1, 26, 1, 38),
            ),
            reject(
                "@supports (display: grid) { my-property: 1; }",
                None,
                rejected_message("my-property"),
                (1, 29, 1, 40),
            ),
        ];

        Tester::new("property-no-unknown", json!(true), pass, fail).test();
    }
}
