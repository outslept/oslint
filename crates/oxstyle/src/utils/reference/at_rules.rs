//! Reference tables for at-rule names, media features, and at-rule descriptors.
//!
//! Keyword entries are lowercase unless a table's documentation says otherwise.
//! At-rule names are stored without the leading `@`. Media features that support
//! `min-`/`max-` forms are split into base and prefixed tables so callers can
//! normalize input once.

/// Deprecated at-rule names without the leading `@`.
///
/// The names are accepted for compatibility and are included in [`AT_KEYWORDS`].
pub const DEPRECATED_AT_KEYWORDS: &[&str] = &["document", "nest", "viewport"];

/// At-rule names that support nesting, stored without the leading `@`.
///
/// These entries are included in [`AT_KEYWORDS`].
pub const NESTING_SUPPORTED_AT_KEYWORDS: &[&str] = &[
    "apply",
    "container",
    "layer",
    "media",
    "scope",
    "starting-style",
    "supports",
];

/// At-rule names whose blocks may contain declarations directly.
///
/// Entries are stored without the leading `@`.
pub const DECLARATION_CONTAINING_AT_KEYWORDS: &[&str] = &["mixin", "scope"];

/// Margin-box at-rule names allowed inside `@page`, stored without `@`.
pub const PAGE_MARGIN_AT_KEYWORDS: &[&str] = &[
    "top-left-corner",
    "top-left",
    "top-center",
    "top-right",
    "top-right-corner",
    "bottom-left-corner",
    "bottom-left",
    "bottom-center",
    "bottom-right",
    "bottom-right-corner",
    "left-top",
    "left-middle",
    "left-bottom",
    "right-top",
    "right-middle",
    "right-bottom",
];

/// Nested at-rule names allowed inside `@font-feature-values`, stored without `@`.
pub const FONT_FEATURE_VALUE_TYPES: &[&str] = &[
    "annotation",
    "character-variant",
    "historical-forms",
    "ornaments",
    "styleset",
    "stylistic",
    "swash",
];

/// Known at-rule names, including deprecated entries, stored without `@`.
///
/// The table concatenates the deprecated, nesting, page-margin, and
/// font-feature-value groups with the remaining supported names. Entries are
/// lowercase; normalize input before exact membership checks.
pub const AT_KEYWORDS: &[&str] = concat_slices!(
    DEPRECATED_AT_KEYWORDS,
    NESTING_SUPPORTED_AT_KEYWORDS,
    PAGE_MARGIN_AT_KEYWORDS,
    FONT_FEATURE_VALUE_TYPES,
    &[
        "counter-style",
        "custom-media",
        "custom-selector",
        "font-face",
        "font-feature-values",
        "font-palette-values",
        "function",
        "import",
        "keyframes",
        "namespace",
        "page",
        "position-try",
        "property",
        "scroll-timeline",
        "view-transition",
    ],
);

/// Deprecated media type names still accepted by media queries.
///
/// Entries are lowercase.
pub const DEPRECATED_MEDIA_TYPES_NAMES: &[&str] = &[
    "aural",
    "braille",
    "embossed",
    "handheld",
    "projection",
    "speech",
    "tty",
    "tv",
];

/// Known vendor prefixes including both delimiting hyphens, stored lowercase.
///
/// Concatenating an entry with a name yields a vendor-prefixed identifier.
pub const PREFIXES: &[&str] = &[
    "-webkit-", "-moz-", "-ms-", "-o-", "-xv-", "-apple-", "-wap-", "-khtml-",
];

/// Deprecated media feature base names without `min-` or `max-`.
///
/// These entries are included in [`RANGE_TYPE_MEDIA_FEATURE_NAMES`].
pub const DEPRECATED_MEDIA_FEATURE_NAMES: &[&str] =
    &["device-aspect-ratio", "device-height", "device-width"];

/// Base names of media features that accept range syntax, including deprecated entries.
///
/// The `min-` and `max-` forms are in
/// [`RANGE_TYPE_MEDIA_FEATURE_NAMES_WITH_MIN_MAX_PREFIX`].
pub const RANGE_TYPE_MEDIA_FEATURE_NAMES: &[&str] = concat_slices!(
    DEPRECATED_MEDIA_FEATURE_NAMES,
    &[
        "aspect-ratio",
        "color",
        "color-index",
        "height",
        "horizontal-viewport-segments",
        "monochrome",
        "resolution",
        "vertical-viewport-segments",
        "width",
    ],
);

/// `min-` and `max-` forms of names in [`RANGE_TYPE_MEDIA_FEATURE_NAMES`].
///
/// Both prefixes are listed for every base feature that supports range syntax.
pub const RANGE_TYPE_MEDIA_FEATURE_NAMES_WITH_MIN_MAX_PREFIX: &[&str] = &[
    "min-device-aspect-ratio",
    "max-device-aspect-ratio",
    "min-device-height",
    "max-device-height",
    "min-device-width",
    "max-device-width",
    "min-aspect-ratio",
    "max-aspect-ratio",
    "min-color",
    "max-color",
    "min-color-index",
    "max-color-index",
    "min-height",
    "max-height",
    "min-horizontal-viewport-segments",
    "max-horizontal-viewport-segments",
    "min-monochrome",
    "max-monochrome",
    "min-resolution",
    "max-resolution",
    "min-vertical-viewport-segments",
    "max-vertical-viewport-segments",
    "min-width",
    "max-width",
];

/// Discrete media feature names that use keywords or enumerated values.
///
/// Use [`media_feature_name_allowed_value_keywords`] for the listed keyword
/// values.
pub const DISCRETE_TYPE_MEDIA_FEATURE_NAMES: &[&str] = &[
    "any-hover",
    "any-pointer",
    "color-gamut",
    "display-mode",
    "dynamic-range",
    "environment-blending",
    "forced-colors",
    "grid",
    "hover",
    "inverted-colors",
    "light-level",
    "nav-controls",
    "orientation",
    "overflow-block",
    "overflow-inline",
    "pointer",
    "prefers-color-scheme",
    "prefers-contrast",
    "prefers-reduced-data",
    "prefers-reduced-motion",
    "prefers-reduced-transparency",
    "scan",
    "scripting",
    "update",
    "video-color-gamut",
    "video-dynamic-range",
];

/// All tracked media feature names, including range, prefixed, and discrete forms.
///
/// Entries are lowercase; use
/// [`media_feature_name_allowed_value_keywords`] and
/// [`media_feature_name_allowed_value_types`] to query accepted values.
pub const MEDIA_FEATURE_NAMES: &[&str] = concat_slices!(
    RANGE_TYPE_MEDIA_FEATURE_NAMES,
    RANGE_TYPE_MEDIA_FEATURE_NAMES_WITH_MIN_MAX_PREFIX,
    DISCRETE_TYPE_MEDIA_FEATURE_NAMES,
);

/// Returns keyword values accepted by a media feature, or `None` when unknown.
///
/// The `feature_name` argument must be an exact lowercase base name; strip any
/// `min-` or `max-` prefix and normalize case before calling. `None` only means
/// no keyword list is recorded, not that typed values are forbidden; see
/// [`media_feature_name_allowed_value_types`].
pub fn media_feature_name_allowed_value_keywords(
    feature_name: &str,
) -> Option<&'static [&'static str]> {
    match feature_name {
        "any-hover" => Some(&["none", "hover"]),
        "any-pointer" => Some(&["none", "coarse", "fine"]),
        "color-gamut" => Some(&["srgb", "p3", "rec2020"]),
        "display-mode" => Some(&[
            "fullscreen",
            "standalone",
            "minimal-ui",
            "browser",
            "picture-in-picture",
        ]),
        "dynamic-range" => Some(&["standard", "high"]),
        "environment-blending" => Some(&["opaque", "additive", "subtractive"]),
        "forced-colors" => Some(&["none", "active"]),
        "hover" => Some(&["none", "hover"]),
        "inverted-colors" => Some(&["none", "inverted"]),
        "nav-controls" => Some(&["none", "back"]),
        "orientation" => Some(&["portrait", "landscape"]),
        "overflow-block" => Some(&["none", "scroll", "paged"]),
        "overflow-inline" => Some(&["none", "scroll"]),
        "pointer" => Some(&["none", "coarse", "fine"]),
        "prefers-color-scheme" => Some(&["light", "dark"]),
        "prefers-contrast" => Some(&["no-preference", "less", "more", "custom"]),
        "prefers-reduced-data" => Some(&["no-preference", "reduce"]),
        "prefers-reduced-motion" => Some(&["no-preference", "reduce"]),
        "prefers-reduced-transparency" => Some(&["no-preference", "reduce"]),
        "resolution" => Some(&["infinite"]),
        "scan" => Some(&["interlace", "progressive"]),
        "scripting" => Some(&["none", "initial-only", "enabled"]),
        "update" => Some(&["none", "slow", "fast"]),
        "video-color-gamut" => Some(&["srgb", "p3", "rec2020"]),
        "video-dynamic-range" => Some(&["standard", "high"]),
        _ => None,
    }
}

/// Returns value-type labels accepted by a media feature, or `None` when unknown.
///
/// The `feature_name` argument must be an exact lowercase base name; strip any
/// `min-` or `max-` prefix and normalize case before calling. Keyword values are
/// tracked separately in [`media_feature_name_allowed_value_keywords`], so a
/// feature can legitimately have no entry in either table.
pub fn media_feature_name_allowed_value_types(
    feature_name: &str,
) -> Option<&'static [&'static str]> {
    match feature_name {
        "aspect-ratio" => Some(&["ratio"]),
        "color" => Some(&["integer"]),
        "color-index" => Some(&["integer"]),
        "device-aspect-ratio" => Some(&["ratio"]),
        "device-height" => Some(&["length"]),
        "device-width" => Some(&["length"]),
        "grid" => Some(&["mq-boolean"]),
        "height" => Some(&["length"]),
        "horizontal-viewport-segments" => Some(&["integer"]),
        "monochrome" => Some(&["integer"]),
        "resolution" => Some(&["resolution"]),
        "vertical-viewport-segments" => Some(&["integer"]),
        "width" => Some(&["length"]),
        _ => None,
    }
}

/// Descriptor names tracked for `@color-profile`, stored lowercase.
pub const COLOR_PROFILE_DESCRIPTORS: &[&str] = &["components", "rendering-intent", "src"];

/// Descriptor names tracked for `@counter-style`, stored lowercase.
pub const COUNTER_STYLE_DESCRIPTORS: &[&str] = &[
    "additive-symbols",
    "fallback",
    "negative",
    "pad",
    "prefix",
    "range",
    "speak-as",
    "suffix",
    "symbols",
    "system",
];

/// `@font-face` descriptor names, including a legacy Mozilla spelling.
pub const FONT_FACE_DESCRIPTORS: &[&str] = &[
    "-moz-font-feature-settings",
    "ascent-override",
    "descent-override",
    "font-display",
    "font-family",
    "font-feature-settings",
    "font-language-override",
    "font-named-instance",
    "font-stretch",
    "font-style",
    "font-variation-settings",
    "font-weight",
    "font-width",
    "line-gap-override",
    "size-adjust",
    "src",
    "unicode-range",
];

/// Top-level descriptor names for `@font-feature-values`, excluding nested at-rule names.
pub const FONT_FEATURE_VALUES_DESCRIPTORS: &[&str] = &["font-display"];

/// Descriptor names tracked for `@font-palette-values`, stored lowercase.
pub const FONT_PALETTE_VALUES_DESCRIPTORS: &[&str] =
    &["base-palette", "font-family", "override-colors"];

/// `@page` descriptor names, excluding ordinary page-context properties.
pub const PAGE_DESCRIPTORS: &[&str] =
    &["bleed", "marks", "orientation", "page-orientation", "size"];

/// Declaration names tracked as descriptors for `@position-try`, stored lowercase.
pub const POSITION_TRY_DESCRIPTORS: &[&str] = &[
    "align-self",
    "block-size",
    "bottom",
    "height",
    "inline-size",
    "inset",
    "inset-area",
    "inset-block",
    "inset-block-end",
    "inset-block-start",
    "inset-inline",
    "inset-inline-end",
    "inset-inline-start",
    "justify-self",
    "left",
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
    "max-block-size",
    "max-height",
    "max-inline-size",
    "max-width",
    "min-block-size",
    "min-height",
    "min-inline-size",
    "min-width",
    "place-self",
    "position-anchor",
    "position-area",
    "right",
    "top",
    "width",
];

/// Descriptor names for custom property registration with `@property`.
pub const PROPERTY_DESCRIPTORS: &[&str] = &["inherits", "initial-value", "syntax"];

/// Descriptor names tracked for `@view-transition`, stored lowercase.
pub const VIEW_TRANSITION_DESCRIPTORS: &[&str] = &["navigation", "types"];

/// Descriptor names shared by `@viewport`, `@-ms-viewport`, and `@-o-viewport`.
pub const VIEWPORT_DESCRIPTORS: &[&str] = &[
    "height",
    "max-height",
    "max-width",
    "max-zoom",
    "min-height",
    "min-width",
    "min-zoom",
    "orientation",
    "user-zoom",
    "viewport-fit",
    "width",
    "zoom",
];

/// Returns tracked descriptor names for an at-rule, or `None` when untracked.
///
/// The `at_rule_name` argument is matched ASCII case-insensitively and must not
/// include the leading `@`. Only the vendor-prefixed viewport spellings listed
/// in this module are recognized; arbitrary vendor prefixes are not stripped.
pub fn at_rule_descriptors(at_rule_name: &str) -> Option<&'static [&'static str]> {
    match at_rule_name.to_ascii_lowercase().as_str() {
        "color-profile" => Some(COLOR_PROFILE_DESCRIPTORS),
        "counter-style" => Some(COUNTER_STYLE_DESCRIPTORS),
        "font-face" => Some(FONT_FACE_DESCRIPTORS),
        "font-feature-values" => Some(FONT_FEATURE_VALUES_DESCRIPTORS),
        "font-palette-values" => Some(FONT_PALETTE_VALUES_DESCRIPTORS),
        "page" => Some(PAGE_DESCRIPTORS),
        "position-try" => Some(POSITION_TRY_DESCRIPTORS),
        "property" => Some(PROPERTY_DESCRIPTORS),
        "view-transition" => Some(VIEW_TRANSITION_DESCRIPTORS),
        "viewport" | "-ms-viewport" | "-o-viewport" => Some(VIEWPORT_DESCRIPTORS),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::reference::test_support::assert_subset;

    #[test]
    fn media_feature_name_allowed_value_keywords_are_case_sensitive() {
        let cases: &[(&str, Option<&[&str]>)] = &[
            ("hover", Some(&["none", "hover"])),
            ("any-pointer", Some(&["none", "coarse", "fine"])),
            ("prefers-color-scheme", Some(&["light", "dark"])),
            (
                "prefers-contrast",
                Some(&["no-preference", "less", "more", "custom"]),
            ),
            ("resolution", Some(&["infinite"])),
            ("scripting", Some(&["none", "initial-only", "enabled"])),
            (
                "display-mode",
                Some(&[
                    "fullscreen",
                    "standalone",
                    "minimal-ui",
                    "browser",
                    "picture-in-picture",
                ]),
            ),
            ("width", None),
            ("grid", None),
            ("HOVER", None),
            ("", None),
        ];
        for &(input, expected) in cases {
            assert_eq!(
                media_feature_name_allowed_value_keywords(input),
                expected,
                "{input:?}"
            );
        }
        for name in DISCRETE_TYPE_MEDIA_FEATURE_NAMES {
            if !matches!(*name, "grid" | "light-level") {
                assert!(
                    media_feature_name_allowed_value_keywords(name).is_some(),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn media_feature_name_allowed_value_types_lookup() {
        let cases: &[(&str, Option<&[&str]>)] = &[
            ("aspect-ratio", Some(&["ratio"])),
            ("device-aspect-ratio", Some(&["ratio"])),
            ("color", Some(&["integer"])),
            ("monochrome", Some(&["integer"])),
            ("width", Some(&["length"])),
            ("device-height", Some(&["length"])),
            ("resolution", Some(&["resolution"])),
            ("grid", Some(&["mq-boolean"])),
            ("min-width", None),
            ("hover", None),
            ("WIDTH", None),
            ("", None),
        ];
        for &(input, expected) in cases {
            assert_eq!(
                media_feature_name_allowed_value_types(input),
                expected,
                "{input:?}"
            );
        }
        for name in RANGE_TYPE_MEDIA_FEATURE_NAMES {
            assert!(
                media_feature_name_allowed_value_types(name).is_some(),
                "{name}"
            );
        }
    }

    #[test]
    fn at_rule_descriptors_are_looked_up_ignoring_case_without_the_at_sign() {
        let cases: &[(&str, Option<&[&str]>)] = &[
            ("color-profile", Some(COLOR_PROFILE_DESCRIPTORS)),
            ("counter-style", Some(COUNTER_STYLE_DESCRIPTORS)),
            ("font-face", Some(FONT_FACE_DESCRIPTORS)),
            ("FONT-FACE", Some(FONT_FACE_DESCRIPTORS)),
            ("font-feature-values", Some(FONT_FEATURE_VALUES_DESCRIPTORS)),
            ("font-palette-values", Some(FONT_PALETTE_VALUES_DESCRIPTORS)),
            ("page", Some(PAGE_DESCRIPTORS)),
            ("Page", Some(PAGE_DESCRIPTORS)),
            ("position-try", Some(POSITION_TRY_DESCRIPTORS)),
            ("property", Some(PROPERTY_DESCRIPTORS)),
            ("view-transition", Some(VIEW_TRANSITION_DESCRIPTORS)),
            ("viewport", Some(VIEWPORT_DESCRIPTORS)),
            ("-ms-viewport", Some(VIEWPORT_DESCRIPTORS)),
            ("-o-viewport", Some(VIEWPORT_DESCRIPTORS)),
            ("media", None),
            ("@font-face", None),
            ("-webkit-viewport", None),
            ("", None),
        ];
        for &(input, expected) in cases {
            assert_eq!(at_rule_descriptors(input), expected, "{input:?}");
        }
        let samples: &[(&str, &[&str])] = &[
            (
                "font-face",
                &["src", "font-display", "unicode-range", "size-adjust"],
            ),
            (
                "counter-style",
                &["system", "symbols", "additive-symbols", "speak-as"],
            ),
            ("property", &["syntax", "inherits", "initial-value"]),
            ("page", &["size", "marks", "bleed"]),
            ("position-try", &["top", "position-area", "margin-inline"]),
        ];
        for &(at_rule, expected) in samples {
            assert_subset(at_rule, expected, at_rule_descriptors(at_rule).unwrap());
        }
    }

    #[test]
    fn at_rule_tables_contain_the_sampled_upstream_entries() {
        let cases: &[(&str, &[&str], &[&str])] = &[
            (
                "DEPRECATED_AT_KEYWORDS",
                DEPRECATED_AT_KEYWORDS,
                &["document", "nest", "viewport"],
            ),
            (
                "NESTING_SUPPORTED_AT_KEYWORDS",
                NESTING_SUPPORTED_AT_KEYWORDS,
                &[
                    "container",
                    "layer",
                    "media",
                    "scope",
                    "starting-style",
                    "supports",
                ],
            ),
            (
                "PAGE_MARGIN_AT_KEYWORDS",
                PAGE_MARGIN_AT_KEYWORDS,
                &["top-left-corner", "bottom-center", "right-bottom"],
            ),
            (
                "FONT_FEATURE_VALUE_TYPES",
                FONT_FEATURE_VALUE_TYPES,
                &["annotation", "styleset", "swash"],
            ),
            (
                "AT_KEYWORDS",
                AT_KEYWORDS,
                &[
                    "apply",
                    "font-face",
                    "import",
                    "keyframes",
                    "namespace",
                    "property",
                    "position-try",
                    "view-transition",
                ],
            ),
            (
                "DEPRECATED_MEDIA_TYPES_NAMES",
                DEPRECATED_MEDIA_TYPES_NAMES,
                &["aural", "tty", "tv"],
            ),
            ("PREFIXES", PREFIXES, &["-webkit-", "-moz-", "-ms-", "-o-"]),
            (
                "RANGE_TYPE_MEDIA_FEATURE_NAMES",
                RANGE_TYPE_MEDIA_FEATURE_NAMES,
                &["width", "aspect-ratio", "resolution", "device-width"],
            ),
            (
                "RANGE_TYPE_MEDIA_FEATURE_NAMES_WITH_MIN_MAX_PREFIX",
                RANGE_TYPE_MEDIA_FEATURE_NAMES_WITH_MIN_MAX_PREFIX,
                &["min-width", "max-resolution", "min-color-index"],
            ),
            (
                "DISCRETE_TYPE_MEDIA_FEATURE_NAMES",
                DISCRETE_TYPE_MEDIA_FEATURE_NAMES,
                &["hover", "prefers-color-scheme", "scripting", "update"],
            ),
            (
                "MEDIA_FEATURE_NAMES",
                MEDIA_FEATURE_NAMES,
                &["width", "min-width", "hover", "device-aspect-ratio"],
            ),
        ];
        for &(name, table, samples) in cases {
            assert_subset(name, samples, table);
        }
    }
}
