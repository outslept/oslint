//! Property tables: shorthands and their groups, color and time classification,
//! historical names, and flow-relative mappings.
//!
//! Tables store lowercase names. Lookups compare exact spellings and do not
//! trim whitespace, fold Unicode case, or decode CSS escapes. Flow-relative
//! mappings assume horizontal writing mode and left-to-right direction.

/// Property names whose values may contain author-defined identifiers.
///
/// A custom identifier here is a name the author chooses, such as an
/// animation or keyframe name, a font family, a counter, a grid-line name, or
/// a list-style type. It is not a `--`-prefixed custom property. Entries are
/// lowercase.
pub const ACCEPT_CUSTOM_IDENTS_PROPERTIES: &[&str] = &[
    "animation",
    "animation-name",
    "font",
    "font-family",
    "counter-increment",
    "grid-row",
    "grid-column",
    "grid-area",
    "list-style",
    "list-style-type",
];

/// Property names whose values may name other CSS properties.
///
/// Entries are lowercase. A rule using this table still has to locate and
/// validate the named properties inside the value; the table only identifies
/// which properties can contain such names.
pub const ACCEPT_PROPERTY_NAMES_PROPERTIES: &[&str] =
    &["transition", "transition-property", "will-change"];

/// Property names that accept a single color value, including SVG color properties.
///
/// Entries are lowercase. Properties whose values can carry more than one
/// color are in [`MULTI_VALUE_COLOR_PROPERTIES`]; this table is the
/// single-value half of [`COLOR_PROPERTIES`].
pub const SINGLE_VALUE_COLOR_PROPERTIES: &[&str] = &[
    "accent-color",
    "background-color",
    "border-block-color",
    "border-block-end-color",
    "border-block-start-color",
    "border-bottom-color",
    "border-inline-color",
    "border-inline-end-color",
    "border-inline-start-color",
    "border-left-color",
    "border-right-color",
    "border-top-color",
    "caret-color",
    "color",
    "column-rule-color",
    "outline-color",
    "text-decoration-color",
    "text-emphasis-color",
    // Group SVG-only color properties at the end of the table.
    "flood-color",
    "lighting-color",
    "stop-color",
];

/// Property names that accept more than one color value.
///
/// Entries are lowercase. Longhands that take a single color are in
/// [`SINGLE_VALUE_COLOR_PROPERTIES`].
pub const MULTI_VALUE_COLOR_PROPERTIES: &[&str] = &["border-color", "scrollbar-color"];

/// Combined single- and multiple-value color properties.
///
/// Concatenates [`SINGLE_VALUE_COLOR_PROPERTIES`] and
/// [`MULTI_VALUE_COLOR_PROPERTIES`] in that order. Use this when a rule only
/// needs to know whether a property can accept a color at all.
pub const COLOR_PROPERTIES: &[&str] =
    concat_slices!(SINGLE_VALUE_COLOR_PROPERTIES, MULTI_VALUE_COLOR_PROPERTIES,);

/// Animation and transition longhands that take a duration or delay.
///
/// Entries are lowercase longhands. Their shorthand spellings are in
/// [`SHORTHAND_TIME_PROPERTIES`].
pub const LONGHAND_TIME_PROPERTIES: &[&str] = &[
    "transition-duration",
    "transition-delay",
    "animation-duration",
    "animation-delay",
];

/// Shorthands whose components can include durations and delays.
///
/// Entries are lowercase. Their time-taking longhands are in
/// [`LONGHAND_TIME_PROPERTIES`].
pub const SHORTHAND_TIME_PROPERTIES: &[&str] = &["transition", "animation"];

/// Property names recognized in the `@page` context, apart from page descriptors.
///
/// Entries are lowercase. Page descriptors such as `size` and `marks` are
/// tracked with the other at-rule descriptors, not here.
pub const PAGE_CONTEXT_PROPERTIES: &[&str] = &[
    "direction",
    "background-color",
    "background-image",
    "background-repeat",
    "background-attachment",
    "background-position",
    "background",
    "border-top-width",
    "border-right-width",
    "border-bottom-width",
    "border-left-width",
    "border-width",
    "border-top-color",
    "border-right-color",
    "border-bottom-color",
    "border-left-color",
    "border-color",
    "border-top-style",
    "border-right-style",
    "border-bottom-style",
    "border-left-style",
    "border-style",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border",
    "counter-reset",
    "counter-increment",
    "color",
    "font-family",
    "font-size",
    "font-style",
    "font-variant",
    "font-weight",
    "font",
    "height",
    "min-height",
    "max-height",
    "line-height",
    "margin-top",
    "margin-right",
    "margin-bottom",
    "margin-left",
    "margin",
    "outline-width",
    "outline-style",
    "outline-color",
    "outline",
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
    "padding",
    "quotes",
    "letter-spacing",
    "text-align",
    "text-decoration",
    "text-indent",
    "text-transform",
    "white-space",
    "word-spacing",
    "visibility",
    "width",
    "min-width",
    "max-width",
];

/// Property names recognized inside page margin-box at-rules.
///
/// Entries are lowercase. The set extends [`PAGE_CONTEXT_PROPERTIES`] with
/// `unicode-bidi`, `content`, `overflow`, `vertical-align`, and `z-index`.
pub const MARGIN_CONTEXT_PROPERTIES: &[&str] = &[
    "direction",
    "unicode-bidi",
    "background-color",
    "background-image",
    "background-repeat",
    "background-attachment",
    "background-position",
    "background",
    "border-top-width",
    "border-right-width",
    "border-bottom-width",
    "border-left-width",
    "border-width",
    "border-top-color",
    "border-right-color",
    "border-bottom-color",
    "border-left-color",
    "border-color",
    "border-top-style",
    "border-right-style",
    "border-bottom-style",
    "border-left-style",
    "border-style",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border",
    "counter-reset",
    "counter-increment",
    "content",
    "color",
    "font-family",
    "font-size",
    "font-style",
    "font-variant",
    "font-weight",
    "font",
    "height",
    "min-height",
    "max-height",
    "line-height",
    "margin-top",
    "margin-right",
    "margin-bottom",
    "margin-left",
    "margin",
    "outline-width",
    "outline-style",
    "outline-color",
    "outline",
    "overflow",
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
    "padding",
    "quotes",
    "letter-spacing",
    "text-align",
    "text-decoration",
    "text-indent",
    "text-transform",
    "white-space",
    "word-spacing",
    "vertical-align",
    "visibility",
    "width",
    "min-width",
    "max-width",
    "z-index",
];

/// Returns the properties that `border` or `font` resets to their initial values.
///
/// `shorthand` must be an exact lowercase shorthand name. A match lists reset-
/// only longhands that the shorthand does not set explicitly; unmapped
/// spellings, including other shorthand names, return `None`.
pub fn shorthand_to_reset_to_initial_property(shorthand: &str) -> Option<&'static [&'static str]> {
    match shorthand {
        "border" => Some(&[
            "border-image",
            "border-image-outset",
            "border-image-repeat",
            "border-image-slice",
            "border-image-source",
            "border-image-width",
        ]),
        "font" => Some(&[
            "font-feature-settings",
            "font-kerning",
            "font-language-override",
            "font-optical-sizing",
            "font-size-adjust",
            "font-variant-alternates",
            "font-variant-caps",
            "font-variant-east-asian",
            "font-variant-emoji",
            "font-variant-ligatures",
            "font-variant-numeric",
            "font-variant-position",
            "font-variation-settings",
        ]),
        _ => None,
    }
}

/// Returns the logical counterparts of a physical shorthand, if mapped.
///
/// `shorthand` must be an exact lowercase physical shorthand name. The
/// returned list can mix logical shorthands such as `border-block` with
/// longhands such as `border-inline-start-width`; it is not a declaration
/// expansion, and order carries no meaning. Unmapped spellings, including
/// longhands, return `None`.
pub fn physical_shorthand_to_flow_relative_properties(
    shorthand: &str,
) -> Option<&'static [&'static str]> {
    match shorthand {
        "border" => Some(&[
            "border-block",
            "border-block-start",
            "border-block-end",
            "border-inline",
            "border-inline-start",
            "border-inline-end",
            "border-block-width",
            "border-block-start-width",
            "border-block-end-width",
            "border-inline-width",
            "border-inline-start-width",
            "border-inline-end-width",
            "border-block-style",
            "border-block-start-style",
            "border-block-end-style",
            "border-inline-style",
            "border-inline-start-style",
            "border-inline-end-style",
            "border-block-color",
            "border-block-start-color",
            "border-block-end-color",
            "border-inline-color",
            "border-inline-start-color",
            "border-inline-end-color",
        ]),
        "border-color" => Some(&[
            "border-block-color",
            "border-block-start-color",
            "border-block-end-color",
            "border-inline-color",
            "border-inline-start-color",
            "border-inline-end-color",
        ]),
        "border-radius" => Some(&[
            "border-start-start-radius",
            "border-start-end-radius",
            "border-end-start-radius",
            "border-end-end-radius",
        ]),
        "border-style" => Some(&[
            "border-block-style",
            "border-block-start-style",
            "border-block-end-style",
            "border-inline-style",
            "border-inline-start-style",
            "border-inline-end-style",
        ]),
        "border-width" => Some(&[
            "border-block-width",
            "border-block-start-width",
            "border-block-end-width",
            "border-inline-width",
            "border-inline-start-width",
            "border-inline-end-width",
        ]),
        "contain-intrinsic-size" => Some(&[
            "contain-intrinsic-block-size",
            "contain-intrinsic-inline-size",
        ]),
        "inset" => Some(&[
            "inset-block",
            "inset-block-start",
            "inset-block-end",
            "inset-inline",
            "inset-inline-start",
            "inset-inline-end",
        ]),
        "margin" => Some(&[
            "margin-block",
            "margin-block-start",
            "margin-block-end",
            "margin-inline",
            "margin-inline-start",
            "margin-inline-end",
        ]),
        "overflow" => Some(&["overflow-block", "overflow-inline"]),
        "overscroll-behavior" => Some(&["overscroll-behavior-block", "overscroll-behavior-inline"]),
        "padding" => Some(&[
            "padding-block",
            "padding-block-start",
            "padding-block-end",
            "padding-inline",
            "padding-inline-start",
            "padding-inline-end",
        ]),
        "scroll-margin" => Some(&[
            "scroll-margin-block",
            "scroll-margin-block-start",
            "scroll-margin-block-end",
            "scroll-margin-inline",
            "scroll-margin-inline-start",
            "scroll-margin-inline-end",
        ]),
        "scroll-padding" => Some(&[
            "scroll-padding-block",
            "scroll-padding-block-start",
            "scroll-padding-block-end",
            "scroll-padding-inline",
            "scroll-padding-inline-start",
            "scroll-padding-inline-end",
        ]),
        _ => None,
    }
}

/// Shorthand names with entries in [`longhand_sub_properties_of_shorthand`].
///
/// Entries are lowercase. The list is the key set of that lookup, so adding a
/// new arm requires adding the same name here as well.
pub const SHORTHAND_PROPERTIES: &[&str] = &[
    "animation",
    "background",
    "border",
    "border-block",
    "border-block-end",
    "border-block-start",
    "border-bottom",
    "border-color",
    "border-image",
    "border-inline",
    "border-inline-end",
    "border-inline-start",
    "border-left",
    "border-radius",
    "border-right",
    "border-style",
    "border-top",
    "border-width",
    "column-rule",
    "columns",
    "contain-intrinsic-size",
    "flex",
    "flex-flow",
    "font",
    "font-synthesis",
    "font-variant",
    "gap",
    "grid",
    "grid-area",
    "grid-column",
    "grid-gap",
    "grid-row",
    "grid-template",
    "inset",
    "inset-block",
    "inset-inline",
    "list-style",
    "margin",
    "margin-block",
    "margin-inline",
    "mask",
    "outline",
    "overflow",
    "overscroll-behavior",
    "padding",
    "padding-block",
    "padding-inline",
    "place-content",
    "place-items",
    "place-self",
    "scroll-margin",
    "scroll-margin-block",
    "scroll-margin-inline",
    "scroll-padding",
    "scroll-padding-block",
    "scroll-padding-inline",
    "text-decoration",
    "text-emphasis",
    "transition",
];

/// Returns tracked subproperties of a shorthand, or `None` when unmapped.
///
/// `shorthand` must be an exact lowercase name. The result can include nested
/// shorthands such as `border-width` inside `border`, but it never includes
/// reset-only properties; those are tracked separately by
/// [`shorthand_to_reset_to_initial_property`].
pub fn longhand_sub_properties_of_shorthand(shorthand: &str) -> Option<&'static [&'static str]> {
    match shorthand {
        "animation" => Some(&[
            "animation-name",
            "animation-duration",
            "animation-timing-function",
            "animation-delay",
            "animation-iteration-count",
            "animation-direction",
            "animation-fill-mode",
            "animation-play-state",
        ]),
        "background" => Some(&[
            "background-image",
            "background-size",
            "background-position",
            "background-repeat",
            "background-origin",
            "background-clip",
            "background-attachment",
            "background-color",
        ]),
        "border" => Some(&[
            "border-top-width",
            "border-right-width",
            "border-bottom-width",
            "border-left-width",
            "border-top-style",
            "border-right-style",
            "border-bottom-style",
            "border-left-style",
            "border-top-color",
            "border-right-color",
            "border-bottom-color",
            "border-left-color",
            "border-width",
            "border-style",
            "border-color",
        ]),
        "border-block" => Some(&[
            "border-block-width",
            "border-block-style",
            "border-block-color",
        ]),
        "border-block-end" => Some(&[
            "border-block-end-width",
            "border-block-end-style",
            "border-block-end-color",
        ]),
        "border-block-start" => Some(&[
            "border-block-start-width",
            "border-block-start-style",
            "border-block-start-color",
        ]),
        "border-bottom" => Some(&[
            "border-bottom-width",
            "border-bottom-style",
            "border-bottom-color",
        ]),
        "border-color" => Some(&[
            "border-top-color",
            "border-right-color",
            "border-bottom-color",
            "border-left-color",
        ]),
        "border-image" => Some(&[
            "border-image-source",
            "border-image-slice",
            "border-image-width",
            "border-image-outset",
            "border-image-repeat",
        ]),
        "border-inline" => Some(&[
            "border-inline-width",
            "border-inline-style",
            "border-inline-color",
        ]),
        "border-inline-end" => Some(&[
            "border-inline-end-width",
            "border-inline-end-style",
            "border-inline-end-color",
        ]),
        "border-inline-start" => Some(&[
            "border-inline-start-width",
            "border-inline-start-style",
            "border-inline-start-color",
        ]),
        "border-left" => Some(&[
            "border-left-width",
            "border-left-style",
            "border-left-color",
        ]),
        "border-radius" => Some(&[
            "border-top-left-radius",
            "border-top-right-radius",
            "border-bottom-right-radius",
            "border-bottom-left-radius",
        ]),
        "border-right" => Some(&[
            "border-right-width",
            "border-right-style",
            "border-right-color",
        ]),
        "border-style" => Some(&[
            "border-top-style",
            "border-right-style",
            "border-bottom-style",
            "border-left-style",
        ]),
        "border-top" => Some(&["border-top-width", "border-top-style", "border-top-color"]),
        "border-width" => Some(&[
            "border-top-width",
            "border-right-width",
            "border-bottom-width",
            "border-left-width",
        ]),
        "column-rule" => Some(&[
            "column-rule-width",
            "column-rule-style",
            "column-rule-color",
        ]),
        "columns" => Some(&["column-width", "column-count"]),
        "contain-intrinsic-size" => Some(&["contain-intrinsic-width", "contain-intrinsic-height"]),
        "flex" => Some(&["flex-grow", "flex-shrink", "flex-basis"]),
        "flex-flow" => Some(&["flex-direction", "flex-wrap"]),
        "font" => Some(&[
            "font-style",
            "font-variant",
            "font-weight",
            "font-stretch",
            "font-size",
            "line-height",
            "font-family",
        ]),
        "font-synthesis" => Some(&[
            "font-synthesis-weight",
            "font-synthesis-style",
            "font-synthesis-small-caps",
        ]),
        "font-variant" => Some(&[
            "font-variant-ligatures",
            "font-variant-position",
            "font-variant-caps",
            "font-variant-numeric",
            "font-variant-alternates",
            "font-variant-east-asian",
            "font-variant-emoji",
        ]),
        "gap" => Some(&["row-gap", "column-gap"]),
        "grid" => Some(&[
            "grid-template-rows",
            "grid-template-columns",
            "grid-template-areas",
            "grid-auto-rows",
            "grid-auto-columns",
            "grid-auto-flow",
            "grid-column-gap",
            "grid-row-gap",
        ]),
        "grid-area" => Some(&[
            "grid-row-start",
            "grid-column-start",
            "grid-row-end",
            "grid-column-end",
        ]),
        "grid-column" => Some(&["grid-column-start", "grid-column-end"]),
        "grid-gap" => Some(&["grid-row-gap", "grid-column-gap"]),
        "grid-row" => Some(&["grid-row-start", "grid-row-end"]),
        "grid-template" => Some(&[
            "grid-template-columns",
            "grid-template-rows",
            "grid-template-areas",
        ]),
        "inset" => Some(&["top", "right", "bottom", "left"]),
        "inset-block" => Some(&["inset-block-start", "inset-block-end"]),
        "inset-inline" => Some(&["inset-inline-start", "inset-inline-end"]),
        "list-style" => Some(&["list-style-type", "list-style-position", "list-style-image"]),
        "margin" => Some(&["margin-top", "margin-right", "margin-bottom", "margin-left"]),
        "margin-block" => Some(&["margin-block-start", "margin-block-end"]),
        "margin-inline" => Some(&["margin-inline-start", "margin-inline-end"]),
        "mask" => Some(&[
            "mask-image",
            "mask-mode",
            "mask-position",
            "mask-size",
            "mask-repeat",
            "mask-origin",
            "mask-clip",
            "mask-composite",
        ]),
        "outline" => Some(&["outline-color", "outline-style", "outline-width"]),
        "overflow" => Some(&["overflow-x", "overflow-y"]),
        "overscroll-behavior" => Some(&["overscroll-behavior-x", "overscroll-behavior-y"]),
        "padding" => Some(&[
            "padding-top",
            "padding-right",
            "padding-bottom",
            "padding-left",
        ]),
        "padding-block" => Some(&["padding-block-start", "padding-block-end"]),
        "padding-inline" => Some(&["padding-inline-start", "padding-inline-end"]),
        "place-content" => Some(&["align-content", "justify-content"]),
        "place-items" => Some(&["align-items", "justify-items"]),
        "place-self" => Some(&["align-self", "justify-self"]),
        "scroll-margin" => Some(&[
            "scroll-margin-top",
            "scroll-margin-right",
            "scroll-margin-bottom",
            "scroll-margin-left",
        ]),
        "scroll-margin-block" => Some(&["scroll-margin-block-start", "scroll-margin-block-end"]),
        "scroll-margin-inline" => Some(&["scroll-margin-inline-start", "scroll-margin-inline-end"]),
        "scroll-padding" => Some(&[
            "scroll-padding-top",
            "scroll-padding-right",
            "scroll-padding-bottom",
            "scroll-padding-left",
        ]),
        "scroll-padding-block" => Some(&["scroll-padding-block-start", "scroll-padding-block-end"]),
        "scroll-padding-inline" => {
            Some(&["scroll-padding-inline-start", "scroll-padding-inline-end"])
        }
        "text-decoration" => Some(&[
            "text-decoration-line",
            "text-decoration-style",
            "text-decoration-color",
            "text-decoration-thickness",
        ]),
        "text-emphasis" => Some(&["text-emphasis-style", "text-emphasis-color"]),
        "transition" => Some(&[
            "transition-property",
            "transition-duration",
            "transition-timing-function",
            "transition-delay",
        ]),
        _ => None,
    }
}

/// Historical unprefixed property names kept so obsolete spellings still resolve.
///
/// Entries are lowercase. Vendor-prefixed counterparts are in
/// [`PREVIOUSLY_KNOWN_PREFIXED_PROPERTIES`]. Membership does not imply the
/// spellings are valid current CSS; the consuming rule decides how to treat
/// them.
pub const PREVIOUSLY_KNOWN_PROPERTIES: &[&str] = &[
    "accelerator",
    "alt",
    "animation-trigger-behavior",
    "animation-trigger-exit-range",
    "animation-trigger-exit-range-end",
    "animation-trigger-exit-range-start",
    "animation-trigger-range",
    "animation-trigger-range-end",
    "animation-trigger-range-start",
    "animation-trigger-timeline",
    "app-region",
    "audio-level",
    "buffered-rendering",
    "chains",
    "color-profile",
    "color-rendering",
    "column-progression",
    "column-rule-outset",
    "display-align",
    "elevation",
    "enable-background",
    "epub-caption-side",
    "epub-hyphens",
    "epub-text-combine",
    "epub-text-emphasis",
    "epub-text-emphasis-color",
    "epub-text-emphasis-style",
    "epub-text-orientation",
    "epub-text-transform",
    "epub-word-break",
    "epub-writing-mode",
    "flow",
    "input-format",
    "inset-area",
    "item-slack",
    "layout-flow",
    "layout-grid",
    "layout-grid-char",
    "layout-grid-line",
    "layout-grid-mode",
    "layout-grid-type",
    "line-increment",
    "marker-knockout-left",
    "marker-knockout-right",
    "marker-offset",
    "marker-pattern",
    "marker-segment",
    "mask-position-x",
    "mask-position-y",
    "mask-source-type",
    "motion",
    "motion-offset",
    "motion-path",
    "motion-rotation",
    "nav-down",
    "nav-index",
    "nav-left",
    "nav-right",
    "nav-up",
    "navigation",
    "offset-block-end",
    "offset-block-start",
    "offset-inline-end",
    "offset-inline-start",
    "offset-rotation",
    "pen-action",
    "perspective-origin-x",
    "perspective-origin-y",
    "pitch",
    "pitch-range",
    "play-during",
    "position-try-options",
    "property-name",
    "richness",
    "row-rule-outset",
    "rule-outset",
    "rule-paint-order",
    "running",
    "scroll-snap-margin",
    "scroll-snap-margin-bottom",
    "scroll-snap-margin-left",
    "scroll-snap-margin-right",
    "scroll-snap-margin-top",
    "scroll-start-target",
    "scrollbar-arrow-color",
    "scrollbar-base-color",
    "scrollbar-dark-shadow-color",
    "scrollbar-darkshadow-color",
    "scrollbar-face-color",
    "scrollbar-highlight-color",
    "scrollbar-shadow-color",
    "scrollbar-track-color",
    "scrollbar3d-light-color",
    "scrollbar3dlight-color",
    "snap-height",
    "solid-color",
    "solid-opacity",
    "speak-header",
    "speak-numeral",
    "speak-punctuation",
    "speech-rate",
    "stress",
    "supported-color-schemes",
    "text-decoration-blink",
    "text-decoration-line-through",
    "text-decoration-none",
    "text-decoration-overline",
    "text-decoration-skip-inset",
    "text-decoration-trim",
    "text-decoration-underline",
    "text-justify-trim",
    "text-kashida",
    "text-kashida-space",
    "text-line-through",
    "text-line-through-color",
    "text-line-through-mode",
    "text-line-through-style",
    "text-line-through-width",
    "text-overline",
    "text-overline-color",
    "text-overline-mode",
    "text-overline-style",
    "text-overline-width",
    "text-underline",
    "text-underline-color",
    "text-underline-mode",
    "text-underline-style",
    "text-underline-width",
    "touch-action-delay",
    "transform-origin-x",
    "transform-origin-y",
    "transform-origin-z",
    "uc-alt-skin",
    "uc-skin",
    "viewport-fill",
    "viewport-fill-opacity",
    "volume",
];

/// Historical property names retained together with their vendor prefixes.
///
/// Entries are lowercase and include the leading `-`. Pair with
/// [`PREVIOUSLY_KNOWN_PROPERTIES`] when a rule needs every historical name
/// regardless of prefix.
pub const PREVIOUSLY_KNOWN_PREFIXED_PROPERTIES: &[&str] = &[
    "-epub-text-combine",
    "-internal-text-autosizing-status",
    "-wap-accesskey",
    "-webkit-alt",
    "-webkit-app-region",
    "-webkit-background-composite",
    "-moz-background-inline-policy",
    "-khtml-binding",
    "-webkit-border-after-color",
    "-webkit-border-after-style",
    "-webkit-border-after",
    "-webkit-border-after-width",
    "-moz-border-end-color",
    "-webkit-border-end-color",
    "-moz-border-end",
    "-moz-border-end-style",
    "-webkit-border-end-style",
    "-webkit-border-end",
    "-moz-border-end-width",
    "-webkit-border-end-width",
    "-webkit-border-fit",
    "-khtml-border-horizontal-spacing",
    "-webkit-border-horizontal-spacing",
    "-moz-border-start-color",
    "-webkit-border-start-color",
    "-moz-border-start",
    "-moz-border-start-style",
    "-webkit-border-start-style",
    "-webkit-border-start",
    "-moz-border-start-width",
    "-webkit-border-start-width",
    "-khtml-border-vertical-spacing",
    "-webkit-border-vertical-spacing",
    "-khtml-box-flex-group-transition",
    "-webkit-color-correction",
    "-apple-color-filter",
    "-webkit-column-axis",
    "-webkit-column-progression",
    "-webkit-composition-fill-color",
    "-webkit-composition-frame-color",
    "-webkit-cursor-visibility",
    "-apple-dashboard-region",
    "-khtml-dashboard-region",
    "-webkit-dashboard-region",
    "-webkit-flex-align",
    "-webkit-flex-item-align",
    "-webkit-flex-line-pack",
    "-webkit-flex-order",
    "-webkit-flex-pack",
    "-khtml-flow-mode",
    "-konq-flow-mode",
    "-khtml-font-size-delta",
    "-webkit-font-size-delta",
    "-webkit-grid-after",
    "-webkit-grid-before",
    "-ms-grid-column-span",
    "-webkit-grid-columns",
    "-webkit-grid-end",
    "-ms-grid-row-span",
    "-webkit-grid-rows",
    "-webkit-grid-start",
    "-webkit-highlight",
    "-khtml-horizontal-border-spacing",
    "-webkit-hyphenate-limit-after",
    "-webkit-hyphenate-limit-before",
    "-wap-input-format",
    "-wap-input-required",
    "-konq-js-clip",
    "-webkit-line-align",
    "-webkit-line-box-contain",
    "-webkit-line-grid-snap",
    "-o-link",
    "-o-link-source",
    "-webkit-locale",
    "-webkit-logical-height",
    "-webkit-logical-width",
    "-webkit-margin-after-collapse",
    "-webkit-margin-after",
    "-webkit-margin-before-collapse",
    "-webkit-margin-before",
    "-khtml-margin-bottom-collapse",
    "-webkit-margin-bottom-collapse",
    "-khtml-margin-collapse",
    "-webkit-margin-collapse",
    "-moz-margin-end",
    "-webkit-margin-end",
    "-khtml-margin-start",
    "-moz-margin-start",
    "-webkit-margin-start",
    "-khtml-margin-top-collapse",
    "-webkit-margin-top-collapse",
    "-wap-marquee-dir",
    "-khtml-marquee-direction",
    "-webkit-marquee-direction",
    "-khtml-marquee-increment",
    "-webkit-marquee-increment",
    "-khtml-marquee",
    "-wap-marquee-loop",
    "-khtml-marquee-repetition",
    "-webkit-marquee-repetition",
    "-khtml-marquee-speed",
    "-wap-marquee-speed",
    "-webkit-marquee-speed",
    "-khtml-marquee-style",
    "-wap-marquee-style",
    "-webkit-marquee-style",
    "-webkit-marquee",
    "-webkit-mask-box-image-outset",
    "-webkit-mask-box-image-repeat",
    "-webkit-mask-box-image-slice",
    "-webkit-mask-box-image-source",
    "-webkit-mask-box-image-width",
    "-webkit-mask-source-type",
    "-khtml-match-nearest-mail-blockquote-color",
    "-webkit-match-nearest-mail-blockquote-color",
    "-webkit-max-logical-height",
    "-webkit-max-logical-width",
    "-webkit-min-logical-height",
    "-webkit-min-logical-width",
    "-khtml-nbsp-mode",
    "-webkit-nbsp-mode",
    "-webkit-padding-after",
    "-webkit-padding-before",
    "-moz-padding-end",
    "-webkit-padding-end",
    "-khtml-padding-start",
    "-moz-padding-start",
    "-webkit-padding-start",
    "-apple-pay-button-style",
    "-apple-pay-button-type",
    "-webkit-perspective-origin-x",
    "-webkit-perspective-origin-y",
    "-webkit-region-break-after",
    "-webkit-region-break-before",
    "-webkit-region-break-inside",
    "-webkit-region-overflow",
    "-khtml-rtl-ordering",
    "-webkit-rtl-ordering",
    "-webkit-svg-shadow",
    "-o-table-baseline",
    "-ms-text-combine-horizontal",
    "-webkit-text-combine",
    "-khtml-text-decorations-in-effect",
    "-webkit-text-decorations-in-effect",
    "-webkit-text-zoom",
    "-apple-trailing-word",
    "-webkit-transform-origin-x",
    "-webkit-transform-origin-y",
    "-webkit-transform-origin-z",
    "-khtml-user-drag",
    "-khtml-user-modify",
    "-khtml-vertical-border-spacing",
    "-webkit-widget-region",
    "-webkit-wrap-margin",
    "-webkit-wrap-padding",
    "-webkit-wrap-shape-inside",
    "-webkit-wrap-shape-outside",
    "-webkit-wrap",
];

/// Returns the logical counterpart of a physical property, or `None` if unmapped.
///
/// `prop` must be an exact lowercase property name. Mappings assume horizontal
/// writing mode and left-to-right direction; they do not consult the actual
/// writing mode or direction. Shorthands are not matched here; use
/// [`physical_shorthand_to_flow_relative_properties`] for those.
pub fn physical_to_flow_relative_property(prop: &str) -> Option<&'static str> {
    match prop {
        "margin-left" => Some("margin-inline-start"),
        "margin-right" => Some("margin-inline-end"),
        "margin-top" => Some("margin-block-start"),
        "margin-bottom" => Some("margin-block-end"),
        "padding-left" => Some("padding-inline-start"),
        "padding-right" => Some("padding-inline-end"),
        "padding-top" => Some("padding-block-start"),
        "padding-bottom" => Some("padding-block-end"),
        "border-left" => Some("border-inline-start"),
        "border-right" => Some("border-inline-end"),
        "border-top" => Some("border-block-start"),
        "border-bottom" => Some("border-block-end"),
        "border-left-width" => Some("border-inline-start-width"),
        "border-right-width" => Some("border-inline-end-width"),
        "border-top-width" => Some("border-block-start-width"),
        "border-bottom-width" => Some("border-block-end-width"),
        "border-left-style" => Some("border-inline-start-style"),
        "border-right-style" => Some("border-inline-end-style"),
        "border-top-style" => Some("border-block-start-style"),
        "border-bottom-style" => Some("border-block-end-style"),
        "border-left-color" => Some("border-inline-start-color"),
        "border-right-color" => Some("border-inline-end-color"),
        "border-top-color" => Some("border-block-start-color"),
        "border-bottom-color" => Some("border-block-end-color"),
        "left" => Some("inset-inline-start"),
        "right" => Some("inset-inline-end"),
        "top" => Some("inset-block-start"),
        "bottom" => Some("inset-block-end"),
        "width" => Some("inline-size"),
        "height" => Some("block-size"),
        "min-width" => Some("min-inline-size"),
        "min-height" => Some("min-block-size"),
        "max-width" => Some("max-inline-size"),
        "max-height" => Some("max-block-size"),
        "scroll-margin-left" => Some("scroll-margin-inline-start"),
        "scroll-margin-right" => Some("scroll-margin-inline-end"),
        "scroll-margin-top" => Some("scroll-margin-block-start"),
        "scroll-margin-bottom" => Some("scroll-margin-block-end"),
        "scroll-padding-left" => Some("scroll-padding-inline-start"),
        "scroll-padding-right" => Some("scroll-padding-inline-end"),
        "scroll-padding-top" => Some("scroll-padding-block-start"),
        "scroll-padding-bottom" => Some("scroll-padding-block-end"),
        "border-top-left-radius" => Some("border-start-start-radius"),
        "border-top-right-radius" => Some("border-start-end-radius"),
        "border-bottom-left-radius" => Some("border-end-start-radius"),
        "border-bottom-right-radius" => Some("border-end-end-radius"),
        "overflow-x" => Some("overflow-inline"),
        "overflow-y" => Some("overflow-block"),
        "overscroll-behavior-x" => Some("overscroll-behavior-inline"),
        "overscroll-behavior-y" => Some("overscroll-behavior-block"),
        "contain-intrinsic-width" => Some("contain-intrinsic-inline-size"),
        "contain-intrinsic-height" => Some("contain-intrinsic-block-size"),
        _ => None,
    }
}

/// Returns logical block and inline counterparts of a physical shorthand.
///
/// `prop` must be an exact lowercase shorthand name. The `is_axes` flag
/// distinguishes two-axis shorthands (`overflow`, `overscroll-behavior`) from
/// four-side shorthands, because those expand to a single block/inline pair
/// rather than one per side. Mappings assume horizontal writing mode and
/// left-to-right direction; unmapped spellings return `None`.
pub fn physical_shorthand_to_flow_relative_by_axis(
    prop: &str,
) -> Option<(&'static str, &'static str, bool)> {
    match prop {
        "border-color" => Some(("border-block-color", "border-inline-color", false)),
        "border-style" => Some(("border-block-style", "border-inline-style", false)),
        "border-width" => Some(("border-block-width", "border-inline-width", false)),
        "inset" => Some(("inset-block", "inset-inline", false)),
        "margin" => Some(("margin-block", "margin-inline", false)),
        "overflow" => Some(("overflow-block", "overflow-inline", true)),
        "overscroll-behavior" => Some((
            "overscroll-behavior-block",
            "overscroll-behavior-inline",
            true,
        )),
        "padding" => Some(("padding-block", "padding-inline", false)),
        "scroll-margin" => Some(("scroll-margin-block", "scroll-margin-inline", false)),
        "scroll-padding" => Some(("scroll-padding-block", "scroll-padding-inline", false)),
        _ => None,
    }
}

/// Flow-relative property names, including logical shorthands such as `inset`.
///
/// Entries are lowercase. Use the table as the destination set for names
/// returned by [`physical_to_flow_relative_property`] and
/// [`physical_shorthand_to_flow_relative_properties`]; it also contains the
/// shorthand spellings those lookups are keyed by.
pub const FLOW_RELATIVE_PROPERTIES: &[&str] = &[
    "margin-inline-start",
    "margin-inline-end",
    "margin-block-start",
    "margin-block-end",
    "padding-inline-start",
    "padding-inline-end",
    "padding-block-start",
    "padding-block-end",
    "border-inline-start",
    "border-inline-end",
    "border-block-start",
    "border-block-end",
    "border-inline-start-width",
    "border-inline-end-width",
    "border-block-start-width",
    "border-block-end-width",
    "border-inline-start-style",
    "border-inline-end-style",
    "border-block-start-style",
    "border-block-end-style",
    "border-inline-start-color",
    "border-inline-end-color",
    "border-block-start-color",
    "border-block-end-color",
    "inset-inline-start",
    "inset-inline-end",
    "inset-block-start",
    "inset-block-end",
    "inline-size",
    "block-size",
    "min-inline-size",
    "min-block-size",
    "max-inline-size",
    "max-block-size",
    "scroll-margin-inline-start",
    "scroll-margin-inline-end",
    "scroll-margin-block-start",
    "scroll-margin-block-end",
    "scroll-padding-inline-start",
    "scroll-padding-inline-end",
    "scroll-padding-block-start",
    "scroll-padding-block-end",
    "border-start-start-radius",
    "border-start-end-radius",
    "border-end-start-radius",
    "border-end-end-radius",
    "overflow-inline",
    "overflow-block",
    "overscroll-behavior-inline",
    "overscroll-behavior-block",
    "contain-intrinsic-inline-size",
    "contain-intrinsic-block-size",
    "margin-inline",
    "margin-block",
    "padding-inline",
    "padding-block",
    "border-inline",
    "border-block",
    "border-inline-width",
    "border-block-width",
    "border-inline-style",
    "border-block-style",
    "border-inline-color",
    "border-block-color",
    "inset",
    "inset-inline",
    "inset-block",
    "scroll-margin-inline",
    "scroll-margin-block",
    "scroll-padding-inline",
    "scroll-padding-block",
];

/// Maps flex-flow direction keywords to their `(start, end)` physical sides.
///
/// `flow` must be an exact lowercase spelling. The mapping assumes horizontal
/// writing mode and left-to-right direction and ignores other writing modes
/// and directions; unmapped spellings return `None`.
pub fn direction_flow_to_sides(flow: &str) -> Option<(&'static str, &'static str)> {
    match flow {
        "row" => Some(("left", "right")),
        "row-reverse" => Some(("right", "left")),
        "column" => Some(("top", "bottom")),
        "column-reverse" => Some(("bottom", "top")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::reference::test_support::{assert_same_set, assert_subset};

    #[test]
    fn shorthand_to_reset_to_initial_has_the_expected_longhand_counts_for_border_and_font() {
        let border = shorthand_to_reset_to_initial_property("border").unwrap();
        assert_eq!(border.len(), 6);
        assert!(border.contains(&"border-image") && border.contains(&"border-image-width"));
        let font = shorthand_to_reset_to_initial_property("font").unwrap();
        assert_eq!(font.len(), 13);
        assert!(font.contains(&"font-kerning") && font.contains(&"font-variation-settings"));
        for input in ["margin", "border-top", "BORDER", ""] {
            assert_eq!(
                shorthand_to_reset_to_initial_property(input),
                None,
                "{input:?}"
            );
        }
    }

    #[test]
    fn physical_shorthand_to_flow_relative_properties_have_the_expected_lengths() {
        let cases: &[(&str, usize, &[&str])] = &[
            ("border", 24, &["border-block", "border-inline-end-color"]),
            (
                "border-color",
                6,
                &["border-block-color", "border-inline-end-color"],
            ),
            (
                "border-radius",
                4,
                &["border-start-start-radius", "border-end-end-radius"],
            ),
            ("border-style", 6, &["border-inline-style"]),
            ("border-width", 6, &["border-block-start-width"]),
            (
                "contain-intrinsic-size",
                2,
                &[
                    "contain-intrinsic-block-size",
                    "contain-intrinsic-inline-size",
                ],
            ),
            ("inset", 6, &["inset-block", "inset-inline-end"]),
            ("margin", 6, &["margin-block", "margin-inline-start"]),
            ("overflow", 2, &["overflow-block", "overflow-inline"]),
            ("overscroll-behavior", 2, &["overscroll-behavior-block"]),
            ("padding", 6, &["padding-inline"]),
            ("scroll-margin", 6, &["scroll-margin-block-end"]),
            ("scroll-padding", 6, &["scroll-padding-inline-start"]),
        ];
        for &(input, len, samples) in cases {
            let props = physical_shorthand_to_flow_relative_properties(input).unwrap();
            assert_eq!(props.len(), len, "{input}");
            assert_subset(input, samples, props);
            assert_subset(input, props, FLOW_RELATIVE_PROPERTIES);
        }
        for input in ["margin-left", "font", "MARGIN", ""] {
            assert_eq!(
                physical_shorthand_to_flow_relative_properties(input),
                None,
                "{input:?}"
            );
        }
    }

    #[test]
    fn longhand_sub_properties_exist_for_every_shorthand_property() {
        let cases: &[(&str, &[&str])] = &[
            (
                "margin",
                &["margin-top", "margin-right", "margin-bottom", "margin-left"],
            ),
            ("flex", &["flex-grow", "flex-shrink", "flex-basis"]),
            ("flex-flow", &["flex-direction", "flex-wrap"]),
            ("place-items", &["align-items", "justify-items"]),
            (
                "scroll-padding-inline",
                &["scroll-padding-inline-start", "scroll-padding-inline-end"],
            ),
        ];
        for &(input, expected) in cases {
            assert_same_set(
                input,
                longhand_sub_properties_of_shorthand(input).unwrap(),
                expected,
            );
        }
        let animation = longhand_sub_properties_of_shorthand("animation").unwrap();
        assert_eq!(animation.len(), 8);
        assert!(animation.contains(&"animation-play-state"));
        for shorthand in SHORTHAND_PROPERTIES {
            assert!(
                longhand_sub_properties_of_shorthand(shorthand).is_some(),
                "{shorthand}"
            );
        }
        for input in ["margin-top", "color", "MARGIN", ""] {
            assert_eq!(
                longhand_sub_properties_of_shorthand(input),
                None,
                "{input:?}"
            );
        }
    }

    #[test]
    fn physical_to_flow_relative_property_lookup() {
        let cases = [
            ("margin-left", Some("margin-inline-start")),
            ("margin-bottom", Some("margin-block-end")),
            ("padding-right", Some("padding-inline-end")),
            ("border-top", Some("border-block-start")),
            ("border-left-width", Some("border-inline-start-width")),
            ("border-bottom-style", Some("border-block-end-style")),
            ("border-right-color", Some("border-inline-end-color")),
            ("left", Some("inset-inline-start")),
            ("top", Some("inset-block-start")),
            ("width", Some("inline-size")),
            ("max-height", Some("max-block-size")),
            ("scroll-margin-top", Some("scroll-margin-block-start")),
            ("scroll-padding-left", Some("scroll-padding-inline-start")),
            ("border-top-left-radius", Some("border-start-start-radius")),
            ("border-bottom-right-radius", Some("border-end-end-radius")),
            ("overflow-x", Some("overflow-inline")),
            ("overscroll-behavior-y", Some("overscroll-behavior-block")),
            (
                "contain-intrinsic-width",
                Some("contain-intrinsic-inline-size"),
            ),
            ("margin", None),
            ("margin-inline-start", None),
            ("Margin-Left", None),
            ("", None),
        ];
        for (input, expected) in cases {
            assert_eq!(
                physical_to_flow_relative_property(input),
                expected,
                "{input:?}"
            );
        }
        for physical in [
            "margin-left",
            "padding-top",
            "border-right-style",
            "min-width",
            "overflow-y",
        ] {
            let flow = physical_to_flow_relative_property(physical).unwrap();
            assert!(FLOW_RELATIVE_PROPERTIES.contains(&flow), "{flow}");
        }
    }

    #[test]
    fn physical_shorthand_to_flow_relative_by_axis_lookup() {
        let cases = [
            (
                "border-color",
                Some(("border-block-color", "border-inline-color", false)),
            ),
            (
                "border-style",
                Some(("border-block-style", "border-inline-style", false)),
            ),
            (
                "border-width",
                Some(("border-block-width", "border-inline-width", false)),
            ),
            ("inset", Some(("inset-block", "inset-inline", false))),
            ("margin", Some(("margin-block", "margin-inline", false))),
            (
                "overflow",
                Some(("overflow-block", "overflow-inline", true)),
            ),
            (
                "overscroll-behavior",
                Some((
                    "overscroll-behavior-block",
                    "overscroll-behavior-inline",
                    true,
                )),
            ),
            ("padding", Some(("padding-block", "padding-inline", false))),
            (
                "scroll-margin",
                Some(("scroll-margin-block", "scroll-margin-inline", false)),
            ),
            (
                "scroll-padding",
                Some(("scroll-padding-block", "scroll-padding-inline", false)),
            ),
            ("border", None),
            ("border-radius", None),
            ("MARGIN", None),
            ("", None),
        ];
        for (input, expected) in cases {
            assert_eq!(
                physical_shorthand_to_flow_relative_by_axis(input),
                expected,
                "{input:?}"
            );
        }
    }

    #[test]
    fn direction_flow_to_sides_lookup() {
        let cases = [
            ("row", Some(("left", "right"))),
            ("row-reverse", Some(("right", "left"))),
            ("column", Some(("top", "bottom"))),
            ("column-reverse", Some(("bottom", "top"))),
            ("wrap", None),
            ("ROW", None),
            ("", None),
        ];
        for (input, expected) in cases {
            assert_eq!(direction_flow_to_sides(input), expected, "{input:?}");
        }
    }

    #[test]
    fn property_tables_contain_the_sampled_upstream_entries() {
        let cases: &[(&str, &[&str], &[&str])] = &[
            (
                "ACCEPT_CUSTOM_IDENTS_PROPERTIES",
                ACCEPT_CUSTOM_IDENTS_PROPERTIES,
                &[
                    "animation-name",
                    "font-family",
                    "counter-increment",
                    "list-style-type",
                ],
            ),
            (
                "ACCEPT_PROPERTY_NAMES_PROPERTIES",
                ACCEPT_PROPERTY_NAMES_PROPERTIES,
                &["transition", "transition-property", "will-change"],
            ),
            (
                "SHORTHAND_PROPERTIES",
                SHORTHAND_PROPERTIES,
                &[
                    "margin",
                    "border",
                    "font",
                    "grid-template",
                    "scroll-padding-inline",
                ],
            ),
            (
                "SINGLE_VALUE_COLOR_PROPERTIES",
                SINGLE_VALUE_COLOR_PROPERTIES,
                &["color", "background-color", "outline-color", "caret-color"],
            ),
            (
                "COLOR_PROPERTIES",
                COLOR_PROPERTIES,
                &["color", "border-color", "scrollbar-color"],
            ),
            (
                "LONGHAND_TIME_PROPERTIES",
                LONGHAND_TIME_PROPERTIES,
                &["transition-duration", "animation-delay"],
            ),
            (
                "PAGE_CONTEXT_PROPERTIES",
                PAGE_CONTEXT_PROPERTIES,
                &["margin", "direction", "font-size"],
            ),
            (
                "MARGIN_CONTEXT_PROPERTIES",
                MARGIN_CONTEXT_PROPERTIES,
                &["content", "vertical-align", "padding"],
            ),
            (
                "PREVIOUSLY_KNOWN_PROPERTIES",
                PREVIOUSLY_KNOWN_PROPERTIES,
                &["accelerator", "app-region"],
            ),
            (
                "PREVIOUSLY_KNOWN_PREFIXED_PROPERTIES",
                PREVIOUSLY_KNOWN_PREFIXED_PROPERTIES,
                &["-webkit-wrap", "-epub-text-combine"],
            ),
            (
                "FLOW_RELATIVE_PROPERTIES",
                FLOW_RELATIVE_PROPERTIES,
                &[
                    "margin-inline-start",
                    "inline-size",
                    "border-start-start-radius",
                    "inset-block",
                ],
            ),
        ];
        for &(name, table, samples) in cases {
            assert_subset(name, samples, table);
        }
    }
}
