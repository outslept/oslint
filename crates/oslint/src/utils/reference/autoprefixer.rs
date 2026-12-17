//! Features that Autoprefixer may prefix, and the case-insensitive lookups over them.
//!
//! Tables hold the canonical spelling that lookup expects. Predicate functions
//! normalize their input before comparing, except [`AUTOPREFIXABLE_PROPERTIES`],
//! which is stored unprefixed because property lookup strips the prefix first.

use super::in_set_ignore_case;

/// Vendor-prefixed at-rule names that Autoprefixer may emit, stored with `@`.
///
/// [`is_autoprefixable_at_rule_name`] accepts the name without `@`.
pub const AUTOPREFIXABLE_AT_RULES: &[&str] = &[
    "@-moz-keyframes",
    "@-moz-document",
    "@-ms-keyframes",
    "@-ms-viewport",
    "@-o-keyframes",
    "@-o-viewport",
    "@-webkit-keyframes",
    "@-webkit-viewport",
];

/// Vendor-prefixed pseudo-class and pseudo-element selectors that Autoprefixer may emit.
///
/// Entries include the leading colons exactly as [`is_autoprefixable_selector`]
/// expects them.
pub const AUTOPREFIXABLE_SELECTORS: &[&str] = &[
    ":-moz-any-link",
    ":-moz-full-screen",
    ":-moz-placeholder",
    ":-moz-placeholder-shown",
    ":-moz-read-only",
    ":-moz-read-write",
    ":-ms-fullscreen",
    ":-ms-input-placeholder",
    ":-webkit-any-link",
    ":-webkit-full-screen",
    "::-moz-placeholder",
    "::-moz-selection",
    "::-ms-input-placeholder",
    "::-webkit-backdrop",
    "::-webkit-input-placeholder",
];

/// Unprefixed property names that [`is_autoprefixable_property`] matches after prefix removal.
///
/// Entries are lowercase.
pub const AUTOPREFIXABLE_PROPERTIES: &[&str] = &[
    "align-content",
    "align-items",
    "align-self",
    "animation",
    "animation-delay",
    "animation-direction",
    "animation-duration",
    "animation-fill-mode",
    "animation-iteration-count",
    "animation-name",
    "animation-play-state",
    "animation-timing-function",
    "appearance",
    "backdrop-filter",
    "backface-visibility",
    "background-clip",
    "background-origin",
    "background-size",
    "border-block-end",
    "border-block-start",
    "border-bottom-left-radius",
    "border-bottom-right-radius",
    "border-image",
    "border-inline-end",
    "border-inline-start",
    "border-radius",
    "border-top-left-radius",
    "border-top-right-radius",
    "box-decoration-break",
    "box-shadow",
    "box-sizing",
    "break-after",
    "break-before",
    "break-inside",
    "clip-path",
    "color-adjust",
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
    "filter",
    "flex",
    "flex-basis",
    "flex-direction",
    "flex-flow",
    "flex-grow",
    "flex-shrink",
    "flex-wrap",
    "flow-from",
    "flow-into",
    "font-feature-settings",
    "font-kerning",
    "font-language-override",
    "font-variant-ligatures",
    "grid-area",
    "grid-column",
    "grid-column-align",
    "grid-column-end",
    "grid-column-start",
    "grid-row",
    "grid-row-align",
    "grid-row-end",
    "grid-row-start",
    "grid-template",
    "grid-template-areas",
    "grid-template-columns",
    "grid-template-rows",
    "hyphens",
    "image-rendering",
    "justify-content",
    "margin-block-end",
    "margin-block-start",
    "margin-inline-end",
    "margin-inline-start",
    "mask",
    "mask-border",
    "mask-border-outset",
    "mask-border-repeat",
    "mask-border-slice",
    "mask-border-source",
    "mask-border-width",
    "mask-clip",
    "mask-composite",
    "mask-image",
    "mask-origin",
    "mask-position",
    "mask-repeat",
    "mask-size",
    "object-fit",
    "object-position",
    "order",
    "overscroll-behavior",
    "padding-block-end",
    "padding-block-start",
    "padding-inline-end",
    "padding-inline-start",
    "perspective",
    "perspective-origin",
    "place-self",
    "region-fragment",
    "scroll-snap-coordinate",
    "scroll-snap-destination",
    "scroll-snap-points-x",
    "scroll-snap-points-y",
    "scroll-snap-type",
    "shape-image-threshold",
    "shape-margin",
    "shape-outside",
    "tab-size",
    "text-align-last",
    "text-decoration",
    "text-decoration-color",
    "text-decoration-line",
    "text-decoration-skip",
    "text-decoration-skip-ink",
    "text-decoration-style",
    "text-emphasis",
    "text-emphasis-color",
    "text-emphasis-position",
    "text-emphasis-style",
    "text-orientation",
    "text-overflow",
    "text-size-adjust",
    "text-spacing",
    "touch-action",
    "transform",
    "transform-origin",
    "transform-style",
    "transition",
    "transition-delay",
    "transition-duration",
    "transition-property",
    "transition-timing-function",
    "user-select",
    "writing-mode",
];

/// Vendor-prefixed value keywords and bare function names that Autoprefixer may emit.
///
/// [`is_autoprefixable_property_value`] compares against this table
/// ASCII case-insensitively and does not strip prefixes.
pub const AUTOPREFIXABLE_PROPERTY_VALUES: &[&str] = &[
    "-moz-all",
    "-moz-calc",
    "-moz-crisp-edges",
    "-moz-element",
    "-moz-fit-content",
    "-moz-grab",
    "-moz-grabbing",
    "-moz-initial",
    "-moz-isolate",
    "-moz-isolate-override",
    "-moz-linear-gradient",
    "-moz-max-content",
    "-moz-min-content",
    "-moz-pre-wrap",
    "-moz-plaintext",
    "-moz-radial-gradient",
    "-moz-repeating-linear-gradient",
    "-moz-repeating-radial-gradient",
    "-moz-zoom-in",
    "-moz-zoom-out",
    "-ms-flexbox",
    "-ms-grid",
    "-ms-inline-grid",
    "-ms-linear-gradient",
    "-ms-radial-gradient",
    "-ms-repeating-linear-gradient",
    "-ms-repeating-radial-gradient",
    "-o-crisp-edges",
    "-o-linear-gradient",
    "-o-pre-wrap",
    "-o-radial-gradient",
    "-o-repeating-linear-gradient",
    "-o-repeating-radial-gradient",
    "-webkit-calc",
    "-webkit-cross-fade",
    "-webkit-filter",
    "-webkit-fit-content",
    "-webkit-flex",
    "-webkit-grab",
    "-webkit-grabbing",
    "-webkit-image-set",
    "-webkit-inline-flex",
    "-webkit-isolate",
    "-webkit-linear-gradient",
    "-webkit-max-content",
    "-webkit-min-content",
    "-webkit-plaintext",
    "-webkit-radial-gradient",
    "-webkit-repeating-linear-gradient",
    "-webkit-repeating-radial-gradient",
    "-webkit-sticky",
    "-webkit-zoom-in",
    "-webkit-zoom-out",
    "-xv-digits",
    "-xv-literal-punctuation",
    "-xv-no-punctuation",
    "-moz-arabic-indic",
    "-moz-bengali",
    "-moz-cjk-earthly-branch",
    "-moz-cjk-heavenly-stem",
    "-moz-devanagari",
    "-moz-ethiopic-numeric",
    "-moz-gujarati",
    "-moz-gurmukhi",
    "-moz-hangul",
    "-moz-hangul-consonant",
    "-moz-japanese-formal",
    "-moz-japanese-informal",
    "-moz-kannada",
    "-moz-khmer",
    "-moz-lao",
    "-moz-malayalam",
    "-moz-myanmar",
    "-moz-oriya",
    "-moz-persian",
    "-moz-simp-chinese-formal",
    "-moz-simp-chinese-informal",
    "-moz-tamil",
    "-moz-telugu",
    "-moz-thai",
    "-moz-trad-chinese-formal",
    "-moz-trad-chinese-informal",
];

/// Returns whether the at-rule name is tracked as prefixable.
///
/// The `name` argument must not include the leading `@`; an input that starts
/// with `@` returns `false` rather than being stripped, so callers must pass a
/// bare name. Matching against [`AUTOPREFIXABLE_AT_RULES`] is ASCII
/// case-insensitive.
pub fn is_autoprefixable_at_rule_name(name: &str) -> bool {
    if name.starts_with('@') {
        return false;
    }
    let mut buf = String::with_capacity(name.len() + 1);
    buf.push('@');
    buf.push_str(&name.to_ascii_lowercase());
    in_set_ignore_case(AUTOPREFIXABLE_AT_RULES, &buf)
}

/// Returns whether the selector is tracked as prefixable.
///
/// The `identifier` argument must include the leading colons, matching the
/// entries in [`AUTOPREFIXABLE_SELECTORS`]. Matching is ASCII case-insensitive.
pub fn is_autoprefixable_selector(identifier: &str) -> bool {
    in_set_ignore_case(AUTOPREFIXABLE_SELECTORS, identifier)
}

/// Returns whether the media feature name contains `device-pixel-ratio`.
///
/// The check is an ASCII case-insensitive substring test rather than a table
/// lookup: it does not require a vendor prefix and does not validate the rest
/// of the name.
pub fn is_autoprefixable_media_feature_name(media_feature: &str) -> bool {
    media_feature
        .to_ascii_lowercase()
        .contains("device-pixel-ratio")
}

/// Returns whether the property is tracked as prefixable.
///
/// The `identifier` argument must carry a syntactic vendor prefix; the prefix
/// itself need not name a known vendor. After the prefix is removed, the name
/// is compared against [`AUTOPREFIXABLE_PROPERTIES`] ASCII case-insensitively.
pub fn is_autoprefixable_property(identifier: &str) -> bool {
    let Some(prefix) = crate::utils::text::vendor_prefix(identifier) else {
        return false;
    };
    in_set_ignore_case(AUTOPREFIXABLE_PROPERTIES, &identifier[prefix.len()..])
}

/// Returns whether the value is tracked as prefixable.
///
/// The `value` argument includes the leading vendor prefix, as the entries in
/// [`AUTOPREFIXABLE_PROPERTY_VALUES`] do; no prefix is stripped here. Matching
/// is ASCII case-insensitive.
pub fn is_autoprefixable_property_value(value: &str) -> bool {
    in_set_ignore_case(AUTOPREFIXABLE_PROPERTY_VALUES, value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::reference::test_support::{assert_bool, assert_subset};

    #[test]
    fn is_autoprefixable_at_rule_name_expects_a_name_without_at_sign_and_ignores_case() {
        assert_bool(
            is_autoprefixable_at_rule_name,
            &[
                ("-moz-keyframes", true),
                ("-ms-viewport", true),
                ("-moz-document", true),
                ("keyframes", false),
                ("viewport", false),
            ],
        );
        assert_bool(
            is_autoprefixable_at_rule_name,
            &[
                ("-WEBKIT-Keyframes", true),
                ("-o-viewport", true),
                ("-webkit-document", false),
                ("", false),
                // The name is given without `@`; a leading `@` never matches.
                ("@-moz-keyframes", false),
            ],
        );
    }

    #[test]
    fn is_autoprefixable_selector_requires_leading_colons_and_ignores_case() {
        assert_bool(
            is_autoprefixable_selector,
            &[
                (":-moz-any-link", true),
                ("::-webkit-backdrop", true),
                (":-ms-input-placeholder", true),
                ("::-webkit-input-placeholder", true),
                ("::placeholder", false),
                (":any-link", false),
            ],
        );
        assert_bool(
            is_autoprefixable_selector,
            &[
                (":-MOZ-Full-Screen", true),
                ("-moz-any-link", false),
                ("::-moz-any-link", false),
                ("", false),
            ],
        );
    }

    #[test]
    fn is_autoprefixable_media_feature_name_looks_for_device_pixel_ratio_ignoring_case() {
        assert_bool(
            is_autoprefixable_media_feature_name,
            &[
                ("-webkit-min-device-pixel-ratio", true),
                ("-webkit-device-pixel-ratio", true),
                ("-moz-max-device-pixel-ratio", true),
                ("-o-min-device-pixel-ratio", true),
                ("-WEBKIT-MIN-DEVICE-PIXEL-RATIO", true),
                ("-ms-device-pixel-ratio", true),
                // Pinned: the match is a case-insensitive "contains".
                ("min-device-pixel-ratio", true),
                ("-webkit-min-width", false),
                ("width", false),
                ("", false),
            ],
        );
    }

    #[test]
    fn is_autoprefixable_property_requires_a_vendor_prefix_and_a_listed_name() {
        assert_bool(
            is_autoprefixable_property,
            &[
                ("-webkit-transition", true),
                ("transition", false),
                ("-webkit-touch-callout", false),
                ("-ms-interpolation-mode", false),
            ],
        );
        assert_bool(
            is_autoprefixable_property,
            &[
                ("-moz-user-select", true),
                ("-ms-flex", true),
                ("-WEBKIT-Transform", true),
                ("--transition", false),
                ("-webkit-", false),
                ("", false),
            ],
        );
    }

    #[test]
    fn is_autoprefixable_property_value_matches_listed_values_ignoring_case() {
        assert_bool(
            is_autoprefixable_property_value,
            &[("-webkit-max-content", true), ("max-content", false)],
        );
        assert_bool(
            is_autoprefixable_property_value,
            &[
                ("-MOZ-Calc", true),
                ("-ms-grid", true),
                ("-moz-thai", true),
                ("-webkit-box", false),
                ("", false),
            ],
        );
    }

    #[test]
    fn autoprefixer_tables_contain_the_sampled_upstream_entries() {
        let cases: &[(&str, &[&str], &[&str])] = &[
            (
                "AUTOPREFIXABLE_AT_RULES",
                AUTOPREFIXABLE_AT_RULES,
                &["@-moz-keyframes", "@-ms-viewport", "@-moz-document"],
            ),
            (
                "AUTOPREFIXABLE_SELECTORS",
                AUTOPREFIXABLE_SELECTORS,
                &[":-moz-any-link", "::-webkit-backdrop", "::-moz-selection"],
            ),
            (
                "AUTOPREFIXABLE_PROPERTIES",
                AUTOPREFIXABLE_PROPERTIES,
                &["transition", "user-select", "appearance", "writing-mode"],
            ),
            (
                "AUTOPREFIXABLE_PROPERTY_VALUES",
                AUTOPREFIXABLE_PROPERTY_VALUES,
                &[
                    "-webkit-max-content",
                    "-moz-calc",
                    "-ms-flexbox",
                    "-moz-thai",
                ],
            ),
        ];
        for &(name, table, samples) in cases {
            assert_subset(name, samples, table);
        }
    }
}
