//! Value tables: units, color and math functions, and named keyword groups.
//!
//! Tables hold lowercase entries unless a table's documentation says otherwise;
//! mixed-case tables such as [`CAMEL_CASE_KEYWORDS`] preserve their
//! conventional CSS spelling. Lookups compare exact spellings unless their
//! documentation says matching folds ASCII case.

use super::{in_set, in_set_ignore_case};

/// Length-like unit suffixes, including the grid flex unit `fr` but not `%`.
///
/// Entries are lowercase and grouped as font-relative, viewport-percentage,
/// absolute, flexible, and container query units; the grouping carries no
/// behavior. Percent, time, angle, and frequency units live in [`UNITS`].
pub const LENGTH_UNITS: &[&str] = &[
    "cap", "ch", "em", "ex", "ic", "lh", "rcap", "rch", "rem", "rex", "ric", "rlh", "dvb", "dvh",
    "dvi", "dvmax", "dvmin", "dvw", "lvb", "lvh", "lvi", "lvmax", "lvmin", "lvw", "svb", "svh",
    "svi", "svmax", "svmin", "svw", "vb", "vh", "vi", "vw", "vmin", "vmax", "vm", "px", "mm", "cm",
    "in", "pt", "pc", "q", "mozmm", "fr", "cqw", "cqh", "cqi", "cqb", "cqmin", "cqmax",
];

/// Resolution unit suffixes, including `x` as an alias for `dppx`.
pub const RESOLUTION_UNITS: &[&str] = &["dpi", "dpcm", "dppx", "x"];

/// Returns the flow-relative units for a physical viewport or container unit.
///
/// `unit` must be an exact lowercase spelling from the viewport-percentage or
/// container-query subsets of [`LENGTH_UNITS`]. The pair is
/// `(inline, block)` under horizontal writing mode and left-to-right direction;
/// the actual writing mode is not resolved here, so callers that need one axis
/// take the corresponding half of the pair. Unmapped units return `None`.
pub fn physical_to_flow_relative_unit(unit: &str) -> Option<(&'static str, &'static str)> {
    match unit {
        "vw" => Some(("vi", "vb")),
        "vh" => Some(("vb", "vi")),
        "svw" => Some(("svi", "svb")),
        "svh" => Some(("svb", "svi")),
        "lvw" => Some(("lvi", "lvb")),
        "lvh" => Some(("lvb", "lvi")),
        "dvw" => Some(("dvi", "dvb")),
        "dvh" => Some(("dvb", "dvi")),
        "cqw" => Some(("cqi", "cqb")),
        "cqh" => Some(("cqb", "cqi")),
        _ => None,
    }
}

/// Inline- and block-axis unit suffixes returned by [`physical_to_flow_relative_unit`].
pub const FLOW_RELATIVE_UNITS: &[&str] = &[
    "vi", "vb", "svi", "svb", "lvi", "lvb", "dvi", "dvb", "cqi", "cqb",
];

/// Known unit suffixes, including `%` and mixed-case frequency units.
///
/// Concatenates [`LENGTH_UNITS`] and [`RESOLUTION_UNITS`] with the percentage,
/// time, angle, and frequency units that do not belong to either table.
/// Frequency spellings preserve their canonical mixed case; every other entry
/// is lowercase.
pub const UNITS: &[&str] = concat_slices!(
    LENGTH_UNITS,
    RESOLUTION_UNITS,
    &["%", "s", "ms", "deg", "grad", "turn", "rad", "Hz", "kHz",],
);

/// Transform function names with their conventional mixed-case spelling.
pub const CAMEL_CASE_FUNCTIONS: &[&str] = &[
    "translateX",
    "translateY",
    "translateZ",
    "scaleX",
    "scaleY",
    "scaleZ",
    "rotateX",
    "rotateY",
    "rotateZ",
    "skewX",
    "skewY",
];

/// Color function names with hue as the first color component.
pub const HUE_AS_FIRST_COMPONENT_COLOR_FUNCTIONS: &[&str] = &["hsl", "hsla", "hwb"];

/// Color function names with hue as the third color component.
pub const HUE_AS_THIRD_COMPONENT_COLOR_FUNCTIONS: &[&str] = &["lch", "oklch"];

/// Color function names that place hue in any tracked position.
pub const HUE_COLOR_FUNCTIONS: &[&str] = concat_slices!(
    HUE_AS_FIRST_COMPONENT_COLOR_FUNCTIONS,
    HUE_AS_THIRD_COMPONENT_COLOR_FUNCTIONS,
);

/// Color function names where numeric lightness from `0` to `1` is `0%` to `100%`.
pub const LIGHTNESS_ZERO_TO_ONE_COLOR_FUNCTIONS: &[&str] = &["oklab", "oklch"];

/// Color function names where numeric lightness from `0` to `100` is `0%` to `100%`.
pub const LIGHTNESS_ZERO_TO_HUNDRED_COLOR_FUNCTIONS: &[&str] = &["lab", "lch"];

/// Lab and LCH function names with numeric or percentage lightness.
pub const LIGHTNESS_COLOR_FUNCTIONS: &[&str] = concat_slices!(
    LIGHTNESS_ZERO_TO_ONE_COLOR_FUNCTIONS,
    LIGHTNESS_ZERO_TO_HUNDRED_COLOR_FUNCTIONS,
);

/// Color function aliases spelled with a trailing `a`; alpha is not required.
pub const WITH_ALPHA_ALIAS_COLOR_FUNCTIONS: &[&str] = &["hsla", "rgba"];

/// Base HSL and RGB names; these also accept an optional alpha.
pub const WITHOUT_ALPHA_ALIAS_COLOR_FUNCTIONS: &[&str] = &["hsl", "rgb"];

/// Color function names that accept legacy comma-separated notation.
pub const LEGACY_NOTATION_COLOR_FUNCTIONS: &[&str] = concat_slices!(
    WITH_ALPHA_ALIAS_COLOR_FUNCTIONS,
    WITHOUT_ALPHA_ALIAS_COLOR_FUNCTIONS,
);

/// Known color function names, without parentheses.
pub const COLOR_FUNCTIONS: &[&str] = &[
    "color",
    "color-contrast",
    "color-mix",
    "contrast-color",
    "device-cmyk",
    "hsl",
    "hsla",
    "hwb",
    "lab",
    "lch",
    "light-dark",
    "oklab",
    "oklch",
    "rgb",
    "rgba",
];

/// Math function names that take a single argument, which may be an expression.
pub const SINGLE_ARGUMENT_MATH_FUNCTIONS: &[&str] = &[
    "abs", "acos", "asin", "atan", "calc", "cos", "exp", "sign", "sin", "sqrt", "tan",
];

/// CSS math function names recognized by [`is_math_function`].
pub const MATH_FUNCTIONS: &[&str] = concat_slices!(
    SINGLE_ARGUMENT_MATH_FUNCTIONS,
    &[
        "atan2",
        "calc-size",
        "clamp",
        "hypot",
        "log",
        "max",
        "min",
        "mod",
        "pow",
        "random",
        "rem",
        "round",
    ],
);

/// Returns whether the name is a math function, ignoring ASCII case.
///
/// `name` must be a bare function name without the trailing `(`; `calc(` does
/// not match. `var` and `env` are not in [`MATH_FUNCTIONS`] and return `false`.
pub fn is_math_function(name: &str) -> bool {
    in_set_ignore_case(MATH_FUNCTIONS, name)
}

/// CSS-wide keywords shared by the property keyword tables.
pub const BASIC_KEYWORDS: &[&str] = &["initial", "inherit", "revert", "revert-layer", "unset"];

/// Alias for [`BASIC_KEYWORDS`].
pub const CSS_WIDE_KEYWORDS: &[&str] = BASIC_KEYWORDS;

/// Returns whether `s` is a CSS-wide keyword, ignoring ASCII case.
pub fn is_css_wide_keyword(s: &str) -> bool {
    in_set_ignore_case(BASIC_KEYWORDS, s)
}

/// `display` keywords for the box's role in its parent's layout.
pub const DISPLAY_OUTSIDE_KEYWORDS: &[&str] = &["block", "inline", "run-in"];

/// `display` keywords for the layout of the box's contents.
pub const DISPLAY_INSIDE_KEYWORDS: &[&str] =
    &["flow", "flow-root", "table", "flex", "grid", "ruby"];

/// Single `display` keywords that combine an outside and an inside display type.
pub const DISPLAY_LEGACY_KEYWORDS: &[&str] =
    &["inline-block", "inline-table", "inline-flex", "inline-grid"];

/// The `display` keyword that generates a list-item marker.
pub const DISPLAY_LIST_ITEM_KEYWORD: &[&str] = &["list-item"];

/// `grid-row` keywords, excluding custom grid-line names.
pub const GRID_ROW_KEYWORDS: &[&str] = concat_slices!(BASIC_KEYWORDS, &["auto", "span"]);

/// `grid-column` accepts the same keywords as [`GRID_ROW_KEYWORDS`].
pub const GRID_COLUMN_KEYWORDS: &[&str] = GRID_ROW_KEYWORDS;

/// `grid-area` accepts the same keywords as [`GRID_ROW_KEYWORDS`].
pub const GRID_AREA_KEYWORDS: &[&str] = GRID_ROW_KEYWORDS;

/// CSS value keywords in their conventional mixed-case spellings.
pub const CAMEL_CASE_KEYWORDS: &[&str] = &[
    "optimizeSpeed",
    "optimizeQuality",
    "optimizeLegibility",
    "geometricPrecision",
    "currentColor",
    "crispEdges",
    "visiblePainted",
    "visibleFill",
    "visibleStroke",
    "sRGB",
    "linearRGB",
];

/// Named keyframe offsets: `from` (`0%`) and `to` (`100%`).
pub const KEYFRAME_SELECTOR_KEYWORDS: &[&str] = &["from", "to"];

/// Returns the flow-relative keyword for a physical keyword on a property.
///
/// `property` and `keyword` must be exact lowercase spellings. The mapping
/// assumes horizontal writing mode and left-to-right direction; it does not
/// resolve the actual writing mode. Unmapped pairs, including unknown
/// properties, return `None`.
pub fn physical_to_flow_relative_value_keyword(
    property: &str,
    keyword: &str,
) -> Option<&'static str> {
    match property {
        "clear" | "float" => match keyword {
            "left" => Some("inline-start"),
            "right" => Some("inline-end"),
            _ => None,
        },
        "offset-anchor" | "offset-position" => match keyword {
            "top" => Some("block-start"),
            "bottom" => Some("block-end"),
            "left" => Some("inline-start"),
            "right" => Some("inline-end"),
            _ => None,
        },
        "resize" => match keyword {
            "horizontal" => Some("inline"),
            "vertical" => Some("block"),
            _ => None,
        },
        "text-align" | "text-align-last" => match keyword {
            "left" => Some("start"),
            "right" => Some("end"),
            _ => None,
        },
        _ => None,
    }
}

/// Returns the flow-relative keywords tracked for a property, or `None` when unmapped.
///
/// `property` must be an exact lowercase name. The table is the destination
/// set for [`physical_to_flow_relative_value_keyword`]: every value that
/// function returns for `property` appears here.
pub fn flow_relative_value_keywords_for_property(
    property: &str,
) -> Option<&'static [&'static str]> {
    match property {
        "clear" | "float" => Some(&["inline-start", "inline-end"]),
        "offset-anchor" | "offset-position" => {
            Some(&["block-start", "block-end", "inline-start", "inline-end"])
        }
        "resize" => Some(&["inline", "block"]),
        "text-align" | "text-align-last" => Some(&["start", "end"]),
        _ => None,
    }
}

/// Exact percentage spellings equivalent to the named keyframe offsets.
pub const PERCENTAGE_KEYFRAME_WITH_NAMED_EQUIVALENT: &[&str] = &["0%", "100%"];

/// System font keywords for the `font` shorthand, plus CSS-wide keywords.
pub const SYSTEM_FONT_KEYWORDS: &[&str] = concat_slices!(
    BASIC_KEYWORDS,
    &[
        "caption",
        "icon",
        "menu",
        "message-box",
        "small-caption",
        "status-bar",
    ],
);

/// Generic `font-family` keywords and CSS-wide keywords, not named families.
pub const FONT_FAMILY_KEYWORDS: &[&str] = concat_slices!(
    BASIC_KEYWORDS,
    &[
        "cursive",
        "emoji",
        "fangsong",
        "fantasy",
        "math",
        "monospace",
        "sans-serif",
        "serif",
        "system-ui",
        "ui-monospace",
        "ui-rounded",
        "ui-sans-serif",
        "ui-serif",
    ],
);

/// `-apple-` system font identifiers.
pub const APPLE_SYSTEM_FONTS: &[&str] = &[
    "-apple-system",
    "-apple-system-headline",
    "-apple-system-body",
    "-apple-system-subheadline",
    "-apple-system-footnote",
    "-apple-system-caption1",
    "-apple-system-caption2",
    "-apple-system-short-headline",
    "-apple-system-short-body",
    "-apple-system-short-subheadline",
    "-apple-system-short-footnote",
    "-apple-system-short-caption1",
    "-apple-system-tall-body",
    "-apple-system-title0",
    "-apple-system-title1",
    "-apple-system-title2",
    "-apple-system-title3",
    "-apple-system-title4",
];

/// `-moz-` system font identifiers.
pub const MOZILLA_SYSTEM_FONTS: &[&str] = &[
    "-moz-button",
    "-moz-desktop",
    "-moz-dialog",
    "-moz-document",
    "-moz-field",
    "-moz-fixed",
    "-moz-info",
    "-moz-list",
    "-moz-pull-down-menu",
    "-moz-window",
    "-moz-workspace",
];

/// `-webkit-` system font identifiers.
pub const WEBKIT_SYSTEM_FONTS: &[&str] = &[
    "-webkit-body",
    "-webkit-control",
    "-webkit-mini-control",
    "-webkit-pictograph",
    "-webkit-small-control",
    "-webkit-standard",
];

/// Combined Apple, Mozilla, and WebKit system font identifiers.
pub const PREFIXED_SYSTEM_FONTS: &[&str] = concat_slices!(
    APPLE_SYSTEM_FONTS,
    MOZILLA_SYSTEM_FONTS,
    WEBKIT_SYSTEM_FONTS,
);

/// `font-weight` keywords relative to the inherited weight.
pub const FONT_WEIGHT_RELATIVE_KEYWORDS: &[&str] = &["bolder", "lighter"];

/// Named `font-weight` values with fixed numeric equivalents.
pub const FONT_WEIGHT_ABSOLUTE_KEYWORDS: &[&str] = &["normal", "bold"];

/// Relative and absolute named weights, excluding CSS-wide keywords.
pub const FONT_WEIGHT_NON_NUMERIC_KEYWORDS: &[&str] =
    concat_slices!(FONT_WEIGHT_RELATIVE_KEYWORDS, FONT_WEIGHT_ABSOLUTE_KEYWORDS,);

/// Conventional numeric weight spellings from `100` to `900` in steps of `100`.
pub const FONT_WEIGHT_NUMERIC_KEYWORDS: &[&str] = &[
    "100", "200", "300", "400", "500", "600", "700", "800", "900",
];

/// Numeric weights equivalent to `normal` (`400`) and `bold` (`700`).
pub const FONT_WEIGHT_NUMERIC_KEYWORDS_WITH_NAMED_EQUIVALENT: &[&str] = &["400", "700"];

/// Named and conventional numeric weight spellings, plus CSS-wide keywords.
pub const FONT_WEIGHT_KEYWORDS: &[&str] = concat_slices!(
    BASIC_KEYWORDS,
    FONT_WEIGHT_NON_NUMERIC_KEYWORDS,
    FONT_WEIGHT_NUMERIC_KEYWORDS,
);

/// `font-style` keywords, including CSS-wide keywords but not oblique angles.
pub const FONT_STYLE_KEYWORDS: &[&str] =
    concat_slices!(BASIC_KEYWORDS, &["normal", "italic", "oblique"]);

/// Tracked `font-variant` spellings for the CSS2 shorthand and CSS-wide values.
pub const FONT_VARIANT_CSS2_KEYWORDS: &[&str] =
    concat_slices!(BASIC_KEYWORDS, &["normal", "none", "small-caps"]);

/// Named `font-stretch` values other than `normal`, plus CSS-wide keywords.
pub const FONT_STRETCH_KEYWORDS: &[&str] = concat_slices!(
    BASIC_KEYWORDS,
    &[
        "condensed",
        "expanded",
        "extra-condensed",
        "extra-expanded",
        "semi-condensed",
        "semi-expanded",
        "ultra-condensed",
        "ultra-expanded",
    ],
);

/// `font-size` keywords, including CSS-wide and legacy prefixed spellings.
pub const FONT_SIZE_KEYWORDS: &[&str] = concat_slices!(
    BASIC_KEYWORDS,
    &[
        "xx-small",
        "x-small",
        "small",
        "medium",
        "large",
        "x-large",
        "xx-large",
        "xxx-large",
        "larger",
        "smaller",
        "math",
        "-konq-xxx-large",
        "-webkit-xxx-large",
    ],
);

/// `normal` and CSS-wide keywords for `line-height`.
pub const LINE_HEIGHT_KEYWORDS: &[&str] = concat_slices!(BASIC_KEYWORDS, &["normal"]);

/// Tracked `font` component spellings, excluding system fonts and reset-only keywords.
///
/// Spelled out rather than concatenated because the source tables ([`FONT_STYLE_KEYWORDS`],
/// [`FONT_WEIGHT_KEYWORDS`], [`FONT_VARIANT_CSS2_KEYWORDS`], and others) all
/// share [`BASIC_KEYWORDS`] and `normal`, which `concat_slices!` would emit as
/// duplicates.
pub const FONT_SHORTHAND_KEYWORDS: &[&str] = &[
    "initial",
    "inherit",
    "revert",
    "revert-layer",
    "unset",
    "normal",
    "italic",
    "oblique",
    "none",
    "small-caps",
    "bolder",
    "lighter",
    "bold",
    "100",
    "200",
    "300",
    "400",
    "500",
    "600",
    "700",
    "800",
    "900",
    "condensed",
    "expanded",
    "extra-condensed",
    "extra-expanded",
    "semi-condensed",
    "semi-expanded",
    "ultra-condensed",
    "ultra-expanded",
    "xx-small",
    "x-small",
    "small",
    "medium",
    "large",
    "x-large",
    "xx-large",
    "xxx-large",
    "larger",
    "smaller",
    "math",
    "-konq-xxx-large",
    "-webkit-xxx-large",
    "cursive",
    "emoji",
    "fangsong",
    "fantasy",
    "monospace",
    "sans-serif",
    "serif",
    "system-ui",
    "ui-monospace",
    "ui-rounded",
    "ui-sans-serif",
    "ui-serif",
];

/// Returns whether the word is a valid `font-size` value.
///
/// Matches an exact [`FONT_SIZE_KEYWORDS`] spelling, or a numeric dimension
/// with `%` or an ASCII case-insensitive [`LENGTH_UNITS`] suffix. Does not
/// check the numeric range, evaluate expressions such as `calc()`, or accept
/// unitless nonzero numbers. Keyword matching is case-sensitive.
pub fn is_valid_font_size(word: &str) -> bool {
    if word.is_empty() {
        return false;
    }
    if in_set(FONT_SIZE_KEYWORDS, word) {
        return true;
    }
    let Some((_, unit)) = crate::utils::syntax::get_dimension(word) else {
        return false;
    };
    unit == "%" || in_set_ignore_case(LENGTH_UNITS, &unit)
}

/// Returns whether the word is a generic font family keyword, ignoring case.
///
/// `word` must be a bare keyword without quotes; named font families such as
/// `Arial` are not in [`FONT_FAMILY_KEYWORDS`] and return `false`. CSS-wide
/// keywords such as `inherit` do match, because they are part of the table.
pub fn is_family_name_keyword(word: &str) -> bool {
    in_set_ignore_case(FONT_FAMILY_KEYWORDS, word)
}

/// Reserved `animation-name` values, excluding author-defined names.
pub const ANIMATION_NAME_KEYWORDS: &[&str] = concat_slices!(BASIC_KEYWORDS, &["none"]);

/// `animation-timing-function` keywords and bare function names, plus CSS-wide keywords.
pub const ANIMATION_TIMING_FUNCTION_KEYWORDS: &[&str] = concat_slices!(
    BASIC_KEYWORDS,
    &[
        "cubic-bezier",
        "ease",
        "ease-in",
        "ease-in-out",
        "ease-out",
        "linear",
        "step-end",
        "step-start",
        "steps",
    ],
);

/// The nonnumeric iteration count `infinite`, excluding CSS-wide keywords.
pub const ANIMATION_ITERATION_COUNT_KEYWORDS: &[&str] = &["infinite"];

/// `animation-direction` keywords, including CSS-wide keywords.
pub const ANIMATION_DIRECTION_KEYWORDS: &[&str] = concat_slices!(
    BASIC_KEYWORDS,
    &["alternate", "alternate-reverse", "normal", "reverse"],
);

/// `animation-fill-mode` keywords, excluding CSS-wide keywords.
pub const ANIMATION_FILL_MODE_KEYWORDS: &[&str] = &["none", "forwards", "backwards", "both"];

/// `animation-play-state` keywords, including CSS-wide keywords.
pub const ANIMATION_PLAY_STATE_KEYWORDS: &[&str] =
    concat_slices!(BASIC_KEYWORDS, &["running", "paused"]);

/// Tracked `animation` keywords and bare easing function names, excluding custom names.
///
/// Spelled out rather than concatenated because the component tables share
/// [`BASIC_KEYWORDS`] and `normal`, which `concat_slices!` would emit as
/// duplicates.
pub const ANIMATION_SHORTHAND_KEYWORDS: &[&str] = &[
    "initial",
    "inherit",
    "revert",
    "revert-layer",
    "unset",
    "none",
    "cubic-bezier",
    "ease",
    "ease-in",
    "ease-in-out",
    "ease-out",
    "linear",
    "step-end",
    "step-start",
    "steps",
    "infinite",
    "alternate",
    "alternate-reverse",
    "normal",
    "reverse",
    "forwards",
    "backwards",
    "both",
    "running",
    "paused",
];

/// `none` and CSS-wide keywords for `counter-increment`, excluding counter names.
pub const COUNTER_INCREMENT_KEYWORDS: &[&str] = concat_slices!(BASIC_KEYWORDS, &["none"]);

/// `counter-reset` reserves the same keywords as [`COUNTER_INCREMENT_KEYWORDS`].
pub const COUNTER_RESET_KEYWORDS: &[&str] = COUNTER_INCREMENT_KEYWORDS;

// Seeds the public list-style tables below. Kept private so callers cannot
// depend on a table whose ordering is not part of any documented contract.
const PREDEFINED_COUNTER_STYLE_NAMES: &[&str] = &[
    "afar",
    "amharic",
    "amharic-abegede",
    "arabic-indic",
    "armenian",
    "asterisks",
    "bengali",
    "binary",
    "cambodian",
    "circle",
    "cjk-decimal",
    "cjk-earthly-branch",
    "cjk-heavenly-stem",
    "cjk-ideographic",
    "decimal",
    "decimal-leading-zero",
    "devanagari",
    "disc",
    "disclosure-closed",
    "disclosure-open",
    "ethiopic-abegede",
    "ethiopic-abegede-am-et",
    "ethiopic-abegede-gez",
    "ethiopic-abegede-ti-er",
    "ethiopic-abegede-ti-et",
    "ethiopic-halehame",
    "ethiopic-halehame-aa-er",
    "ethiopic-halehame-aa-et",
    "ethiopic-halehame-am",
    "ethiopic-halehame-am-et",
    "ethiopic-halehame-gez",
    "ethiopic-halehame-om-et",
    "ethiopic-halehame-sid-et",
    "ethiopic-halehame-so-et",
    "ethiopic-halehame-ti-er",
    "ethiopic-halehame-ti-et",
    "ethiopic-halehame-tig",
    "ethiopic-numeric",
    "footnotes",
    "georgian",
    "gujarati",
    "gurmukhi",
    "hangul",
    "hangul-consonant",
    "hebrew",
    "hiragana",
    "hiragana-iroha",
    "japanese-formal",
    "japanese-informal",
    "kannada",
    "katakana",
    "katakana-iroha",
    "khmer",
    "korean-hangul-formal",
    "korean-hanja-formal",
    "korean-hanja-informal",
    "lao",
    "lower-alpha",
    "lower-armenian",
    "lower-greek",
    "lower-hexadecimal",
    "lower-latin",
    "lower-norwegian",
    "lower-roman",
    "malayalam",
    "mongolian",
    "myanmar",
    "none",
    "octal",
    "oriya",
    "oromo",
    "persian",
    "sidama",
    "simp-chinese-formal",
    "simp-chinese-informal",
    "somali",
    "square",
    "tamil",
    "telugu",
    "thai",
    "tibetan",
    "tigre",
    "tigrinya-er",
    "tigrinya-er-abegede",
    "tigrinya-et",
    "tigrinya-et-abegede",
    "trad-chinese-formal",
    "trad-chinese-informal",
    "upper-alpha",
    "upper-armenian",
    "upper-greek",
    "upper-hexadecimal",
    "upper-latin",
    "upper-norwegian",
    "upper-roman",
    "urdu",
];

/// `list-style-type` keywords and tracked predefined counter style names.
pub const LIST_STYLE_TYPE_KEYWORDS: &[&str] =
    concat_slices!(BASIC_KEYWORDS, PREDEFINED_COUNTER_STYLE_NAMES);

/// `list-style-position` keywords, including CSS-wide keywords.
pub const LIST_STYLE_POSITION_KEYWORDS: &[&str] =
    concat_slices!(BASIC_KEYWORDS, &["inside", "outside"]);

/// `none` and CSS-wide keywords for `list-style-image`.
pub const LIST_STYLE_IMAGE_KEYWORDS: &[&str] = concat_slices!(BASIC_KEYWORDS, &["none"]);

/// Tracked `list-style` keywords and predefined counter style names, excluding URLs.
///
/// Spelled out rather than concatenated because combining
/// [`LIST_STYLE_TYPE_KEYWORDS`] and [`LIST_STYLE_POSITION_KEYWORDS`] would
/// duplicate the CSS-wide keywords they share; image functions and URLs are
/// not tracked here.
pub const LIST_STYLE_SHORTHAND_KEYWORDS: &[&str] = &[
    "initial",
    "inherit",
    "revert",
    "revert-layer",
    "unset",
    "afar",
    "amharic",
    "amharic-abegede",
    "arabic-indic",
    "armenian",
    "asterisks",
    "bengali",
    "binary",
    "cambodian",
    "circle",
    "cjk-decimal",
    "cjk-earthly-branch",
    "cjk-heavenly-stem",
    "cjk-ideographic",
    "decimal",
    "decimal-leading-zero",
    "devanagari",
    "disc",
    "disclosure-closed",
    "disclosure-open",
    "ethiopic-abegede",
    "ethiopic-abegede-am-et",
    "ethiopic-abegede-gez",
    "ethiopic-abegede-ti-er",
    "ethiopic-abegede-ti-et",
    "ethiopic-halehame",
    "ethiopic-halehame-aa-er",
    "ethiopic-halehame-aa-et",
    "ethiopic-halehame-am",
    "ethiopic-halehame-am-et",
    "ethiopic-halehame-gez",
    "ethiopic-halehame-om-et",
    "ethiopic-halehame-sid-et",
    "ethiopic-halehame-so-et",
    "ethiopic-halehame-ti-er",
    "ethiopic-halehame-ti-et",
    "ethiopic-halehame-tig",
    "ethiopic-numeric",
    "footnotes",
    "georgian",
    "gujarati",
    "gurmukhi",
    "hangul",
    "hangul-consonant",
    "hebrew",
    "hiragana",
    "hiragana-iroha",
    "japanese-formal",
    "japanese-informal",
    "kannada",
    "katakana",
    "katakana-iroha",
    "khmer",
    "korean-hangul-formal",
    "korean-hanja-formal",
    "korean-hanja-informal",
    "lao",
    "lower-alpha",
    "lower-armenian",
    "lower-greek",
    "lower-hexadecimal",
    "lower-latin",
    "lower-norwegian",
    "lower-roman",
    "malayalam",
    "mongolian",
    "myanmar",
    "none",
    "octal",
    "oriya",
    "oromo",
    "persian",
    "sidama",
    "simp-chinese-formal",
    "simp-chinese-informal",
    "somali",
    "square",
    "tamil",
    "telugu",
    "thai",
    "tibetan",
    "tigre",
    "tigrinya-er",
    "tigrinya-er-abegede",
    "tigrinya-et",
    "tigrinya-et-abegede",
    "trad-chinese-formal",
    "trad-chinese-informal",
    "upper-alpha",
    "upper-armenian",
    "upper-greek",
    "upper-hexadecimal",
    "upper-latin",
    "upper-norwegian",
    "upper-roman",
    "urdu",
    "inside",
    "outside",
];

/// Screens a `counter-increment` token for a possible custom identifier.
///
/// Returns `false` for reserved keywords matched ASCII case-insensitively
/// against [`COUNTER_INCREMENT_KEYWORDS`], and for tokens whose first
/// byte after whitespace and one optional sign is an ASCII digit. The check does not
/// otherwise validate identifier syntax; a caller must still parse the token
/// as an identifier before treating it as a counter name.
pub fn is_counter_increment_custom_ident_value(value: &str) -> bool {
    !in_set_ignore_case(COUNTER_INCREMENT_KEYWORDS, value) && !has_integer_prefix(value)
}

/// Screens a `counter-reset` token the same way as
/// [`is_counter_increment_custom_ident_value`].
///
/// Uses [`COUNTER_RESET_KEYWORDS`], which currently equals
/// [`COUNTER_INCREMENT_KEYWORDS`], so the keyword check and the numeric-prefix
/// check are identical to that function's.
pub fn is_counter_reset_custom_ident_value(value: &str) -> bool {
    !in_set_ignore_case(COUNTER_RESET_KEYWORDS, value) && !has_integer_prefix(value)
}

/// Mirrors the prefix test of `Number.parseInt(value, 10)`: skips leading
/// ECMAScript whitespace, then at most one `+` or `-` sign, and requires an
/// ASCII digit.
///
/// Digit strings long enough for `parseInt` to overflow to `Infinity` are not
/// modelled.
fn has_integer_prefix(value: &str) -> bool {
    let rest = value.trim_start_matches(crate::utils::is_js_whitespace);
    let rest = rest.strip_prefix(['+', '-']).unwrap_or(rest);
    rest.as_bytes().first().is_some_and(u8::is_ascii_digit)
}

/// Vendor-prefixed system color names.
pub const PREFIXED_SYSTEM_COLOR_KEYWORDS: &[&str] = &[
    "-moz-buttondefault",
    "-moz-buttonhoverface",
    "-moz-buttonhovertext",
    "-moz-cellhighlight",
    "-moz-cellhighlighttext",
    "-moz-combobox",
    "-moz-comboboxtext",
    "-moz-dialog",
    "-moz-dialogtext",
    "-moz-dragtargetzone",
    "-moz-eventreerow",
    "-moz-field",
    "-moz-fieldtext",
    "-moz-html-cellhighlight",
    "-moz-html-cellhighlighttext",
    "-moz-mac-accentdarkestshadow",
    "-moz-mac-accentdarkshadow",
    "-moz-mac-accentface",
    "-moz-mac-accentlightesthighlight",
    "-moz-mac-accentlightshadow",
    "-moz-mac-accentregularhighlight",
    "-moz-mac-accentregularshadow",
    "-moz-mac-chrome-active",
    "-moz-mac-chrome-inactive",
    "-moz-mac-focusring",
    "-moz-mac-menuselect",
    "-moz-mac-menushadow",
    "-moz-mac-menutextselect",
    "-moz-menubarhovertext",
    "-moz-menubartext",
    "-moz-menuhover",
    "-moz-menuhovertext",
    "-moz-nativehyperlinktext",
    "-moz-oddtreerow",
    "-moz-win-accentcolor",
    "-moz-win-accentcolortext",
    "-moz-win-communicationstext",
    "-moz-win-mediatext",
    "-ms-hotlight",
];

/// Deprecated unprefixed system color names.
pub const DEPRECATED_SYSTEM_COLOR_KEYWORDS: &[&str] = &[
    "activeborder",
    "activecaption",
    "appworkspace",
    "background",
    "buttonhighlight",
    "buttonshadow",
    "captiontext",
    "inactiveborder",
    "inactivecaption",
    "inactivecaptiontext",
    "infobackground",
    "infotext",
    "menu",
    "menutext",
    "scrollbar",
    "threeddarkshadow",
    "threedface",
    "threedhighlight",
    "threedlightshadow",
    "threedshadow",
    "window",
    "windowframe",
    "windowtext",
];

/// Standard, deprecated, and vendor-prefixed system color names.
pub const SYSTEM_COLORS_KEYWORDS: &[&str] = concat_slices!(
    PREFIXED_SYSTEM_COLOR_KEYWORDS,
    DEPRECATED_SYSTEM_COLOR_KEYWORDS,
    &[
        "accentcolor",
        "accentcolortext",
        "activetext",
        "buttonborder",
        "buttonface",
        "buttontext",
        "canvas",
        "canvastext",
        "field",
        "fieldtext",
        "graytext",
        "highlight",
        "highlighttext",
        "linktext",
        "mark",
        "marktext",
        "selecteditem",
        "selecteditemtext",
        "visitedtext",
    ],
);

/// Named colors with fixed color values, excluding `transparent` and `currentColor`.
pub const NAMED_COLORS_KEYWORDS: &[&str] = &[
    "aliceblue",
    "antiquewhite",
    "aqua",
    "aquamarine",
    "azure",
    "beige",
    "bisque",
    "black",
    "blanchedalmond",
    "blue",
    "blueviolet",
    "brown",
    "burlywood",
    "cadetblue",
    "chartreuse",
    "chocolate",
    "coral",
    "cornflowerblue",
    "cornsilk",
    "crimson",
    "cyan",
    "darkblue",
    "darkcyan",
    "darkgoldenrod",
    "darkgray",
    "darkgreen",
    "darkgrey",
    "darkkhaki",
    "darkmagenta",
    "darkolivegreen",
    "darkorange",
    "darkorchid",
    "darkred",
    "darksalmon",
    "darkseagreen",
    "darkslateblue",
    "darkslategray",
    "darkslategrey",
    "darkturquoise",
    "darkviolet",
    "deeppink",
    "deepskyblue",
    "dimgray",
    "dimgrey",
    "dodgerblue",
    "firebrick",
    "floralwhite",
    "forestgreen",
    "fuchsia",
    "gainsboro",
    "ghostwhite",
    "gold",
    "goldenrod",
    "gray",
    "green",
    "greenyellow",
    "grey",
    "honeydew",
    "hotpink",
    "indianred",
    "indigo",
    "ivory",
    "khaki",
    "lavender",
    "lavenderblush",
    "lawngreen",
    "lemonchiffon",
    "lightblue",
    "lightcoral",
    "lightcyan",
    "lightgoldenrodyellow",
    "lightgray",
    "lightgreen",
    "lightgrey",
    "lightpink",
    "lightsalmon",
    "lightseagreen",
    "lightskyblue",
    "lightslategray",
    "lightslategrey",
    "lightsteelblue",
    "lightyellow",
    "lime",
    "limegreen",
    "linen",
    "magenta",
    "maroon",
    "mediumaquamarine",
    "mediumblue",
    "mediumorchid",
    "mediumpurple",
    "mediumseagreen",
    "mediumslateblue",
    "mediumspringgreen",
    "mediumturquoise",
    "mediumvioletred",
    "midnightblue",
    "mintcream",
    "mistyrose",
    "moccasin",
    "navajowhite",
    "navy",
    "oldlace",
    "olive",
    "olivedrab",
    "orange",
    "orangered",
    "orchid",
    "palegoldenrod",
    "palegreen",
    "paleturquoise",
    "palevioletred",
    "papayawhip",
    "peachpuff",
    "peru",
    "pink",
    "plum",
    "powderblue",
    "purple",
    "rebeccapurple",
    "red",
    "rosybrown",
    "royalblue",
    "saddlebrown",
    "salmon",
    "sandybrown",
    "seagreen",
    "seashell",
    "sienna",
    "silver",
    "skyblue",
    "slateblue",
    "slategray",
    "slategrey",
    "snow",
    "springgreen",
    "steelblue",
    "tan",
    "teal",
    "thistle",
    "tomato",
    "turquoise",
    "violet",
    "wheat",
    "white",
    "whitesmoke",
    "yellow",
    "yellowgreen",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::reference::test_support::{assert_bool, assert_subset};

    #[test]
    fn physical_to_flow_relative_unit_maps_only_physical_units_case_sensitively() {
        let cases = [
            ("vw", Some(("vi", "vb"))),
            ("vh", Some(("vb", "vi"))),
            ("svw", Some(("svi", "svb"))),
            ("svh", Some(("svb", "svi"))),
            ("lvw", Some(("lvi", "lvb"))),
            ("lvh", Some(("lvb", "lvi"))),
            ("dvw", Some(("dvi", "dvb"))),
            ("dvh", Some(("dvb", "dvi"))),
            ("cqw", Some(("cqi", "cqb"))),
            ("cqh", Some(("cqb", "cqi"))),
            ("vi", None),
            ("px", None),
            ("vmin", None),
            ("VW", None),
            ("", None),
        ];
        for (input, expected) in cases {
            assert_eq!(physical_to_flow_relative_unit(input), expected, "{input:?}");
        }
    }

    #[test]
    fn is_math_function_accepts_math_function_names_ignoring_case() {
        assert_bool(
            is_math_function,
            &[
                ("calc", true),
                ("cALc", true),
                ("calc-size", true),
                ("var", false),
            ],
        );
        assert_bool(
            is_math_function,
            &[
                ("CLAMP", true),
                ("min", true),
                ("round", true),
                ("env", false),
                ("", false),
                ("calc(", false),
            ],
        );
    }

    #[test]
    fn is_css_wide_keyword_ignores_case() {
        assert_bool(
            is_css_wide_keyword,
            &[
                ("initial", true),
                ("inherit", true),
                ("revert", true),
                ("revert-layer", true),
                ("unset", true),
                ("INHERIT", true),
                ("Unset", true),
                ("auto", false),
                ("none", false),
                ("default", false),
                ("", false),
            ],
        );
    }

    #[test]
    fn physical_to_flow_relative_value_keyword_maps_per_property_and_is_case_sensitive() {
        let cases = [
            ("float", "left", Some("inline-start")),
            ("float", "right", Some("inline-end")),
            ("clear", "left", Some("inline-start")),
            ("clear", "right", Some("inline-end")),
            ("clear", "both", None),
            ("offset-anchor", "top", Some("block-start")),
            ("offset-position", "bottom", Some("block-end")),
            ("offset-position", "left", Some("inline-start")),
            ("offset-anchor", "right", Some("inline-end")),
            ("resize", "horizontal", Some("inline")),
            ("resize", "vertical", Some("block")),
            ("resize", "both", None),
            ("text-align", "left", Some("start")),
            ("text-align-last", "right", Some("end")),
            ("text-align", "center", None),
            ("float", "top", None),
            ("margin", "left", None),
            ("FLOAT", "left", None),
            ("float", "LEFT", None),
        ];
        for (prop, kw, expected) in cases {
            assert_eq!(
                physical_to_flow_relative_value_keyword(prop, kw),
                expected,
                "{prop}: {kw}"
            );
        }
    }

    #[test]
    fn flow_relative_value_keywords_for_property_agree_with_the_single_keyword_lookup() {
        let cases: &[(&str, Option<&[&str]>)] = &[
            ("clear", Some(&["inline-start", "inline-end"])),
            ("float", Some(&["inline-start", "inline-end"])),
            (
                "offset-anchor",
                Some(&["block-start", "block-end", "inline-start", "inline-end"]),
            ),
            (
                "offset-position",
                Some(&["block-start", "block-end", "inline-start", "inline-end"]),
            ),
            ("resize", Some(&["inline", "block"])),
            ("text-align", Some(&["start", "end"])),
            ("text-align-last", Some(&["start", "end"])),
            ("margin", None),
            ("Float", None),
            ("", None),
        ];
        for &(input, expected) in cases {
            assert_eq!(
                flow_relative_value_keywords_for_property(input),
                expected,
                "{input:?}"
            );
        }
        for (prop, kw) in [
            ("float", "left"),
            ("offset-anchor", "top"),
            ("resize", "vertical"),
            ("text-align", "right"),
        ] {
            let mapped = physical_to_flow_relative_value_keyword(prop, kw).unwrap();
            assert!(
                flow_relative_value_keywords_for_property(prop)
                    .unwrap()
                    .contains(&mapped)
            );
        }
    }

    #[test]
    fn is_counter_increment_custom_ident_value_accepts_names_and_rejects_keywords_and_integers() {
        assert_bool(
            is_counter_increment_custom_ident_value,
            &[
                ("counter", true),
                ("cOuNtEr", true),
                ("COUNTER", true),
                ("counter-name", true),
                ("counter1", true),
                ("counter2", true),
                ("none", false),
                ("inherit", false),
                ("initial", false),
                ("unset", false),
                ("-1", false),
                ("1", false),
            ],
        );
        assert_bool(
            is_counter_increment_custom_ident_value,
            &[("NONE", false), ("revert-layer", false), ("+2", false)],
        );
    }

    #[test]
    fn is_counter_reset_custom_ident_value_accepts_names_and_rejects_keywords_and_integers() {
        assert_bool(
            is_counter_reset_custom_ident_value,
            &[
                ("counter", true),
                ("cOuNtEr", true),
                ("COUNTER", true),
                ("counter-name", true),
                ("counter1", true),
                ("counter2", true),
                ("none", false),
                ("inherit", false),
                ("initial", false),
                ("unset", false),
                ("-1", false),
                ("1", false),
            ],
        );
        assert_bool(
            is_counter_reset_custom_ident_value,
            &[("Inherit", false), ("revert", false), ("0", false)],
        );
    }

    #[test]
    fn counter_custom_ident_values_follow_number_parse_int_prefix_rules() {
        for f in [
            is_counter_increment_custom_ident_value,
            is_counter_reset_custom_ident_value,
        ] {
            assert_bool(
                f,
                &[
                    // Not an integer prefix: only one sign is skipped and the
                    // digit must follow it directly.
                    ("+-1", true),
                    ("-+1", true),
                    ("--1", true),
                    ("- 1", true),
                    ("-", true),
                    ("+", true),
                    ("", true),
                    (".5", true),
                    ("  counter", true),
                    ("\u{661}", true),
                    // Not ECMAScript whitespace, so nothing is skipped.
                    ("\u{1c}1", true),
                    ("\u{1f}1", true),
                    ("\u{85}1", true),
                    ("\u{180e}1", true),
                    ("\u{200b}1", true),
                    // ECMAScript whitespace is skipped before the digits.
                    (" 1", false),
                    ("\t1", false),
                    ("\n1", false),
                    ("\u{a0}1", false),
                    ("\u{feff}1", false),
                    ("\u{3000}1", false),
                    ("\u{2028}1", false),
                    ("\u{1680}1", false),
                    ("\u{2000}1", false),
                    ("\u{200a}1", false),
                    ("\u{202f}1", false),
                    ("\u{205f}1", false),
                    // An integer prefix is enough.
                    ("0x10", false),
                    ("1e3", false),
                    ("0", false),
                    ("-0", false),
                    ("+2", false),
                    ("-1", false),
                ],
            );
        }
    }

    #[test]
    fn counter_custom_ident_values_reject_a_leading_digit_followed_by_text() {
        for f in [
            is_counter_increment_custom_ident_value,
            is_counter_reset_custom_ident_value,
        ] {
            assert_bool(f, &[("1foo", false), ("1.5", false)]);
        }
    }

    #[test]
    fn is_valid_font_size_accepts_keywords_percentages_and_length_units() {
        assert_bool(
            is_valid_font_size,
            &[
                ("10px", true),
                ("20%", true),
                ("20", false),
                ("small", true),
                ("smaller", true),
                ("smallest", false),
                ("math", true),
                ("", false),
            ],
        );
        assert_bool(
            is_valid_font_size,
            &[
                ("1.5em", true),
                ("2REM", true),
                ("10cqi", true),
                ("10deg", false),
                ("10s", false),
                ("inherit", true),
                ("px", false),
            ],
        );
    }

    #[test]
    fn is_valid_font_size_keywords_are_case_sensitive() {
        assert_bool(is_valid_font_size, &[("SMALL", false), ("Medium", false)]);
    }

    #[test]
    fn is_family_name_keyword_matches_generic_and_css_wide_keywords_ignoring_case() {
        assert_bool(
            is_family_name_keyword,
            &[
                ("serif", true),
                ("SANS-SERIF", true),
                ("monospace", true),
                ("\"serif\"", false),
                ("Arial", false),
            ],
        );
        assert_bool(
            is_family_name_keyword,
            &[
                ("system-ui", true),
                ("ui-monospace", true),
                ("inherit", true),
                ("Cursive", true),
                ("helvetica", false),
                ("", false),
            ],
        );
    }

    #[test]
    fn value_tables_contain_the_sampled_upstream_entries() {
        let cases: &[(&str, &[&str], &[&str])] = &[
            (
                "LENGTH_UNITS",
                LENGTH_UNITS,
                &["px", "rem", "cqmin", "dvh", "mozmm", "fr", "q"],
            ),
            (
                "RESOLUTION_UNITS",
                RESOLUTION_UNITS,
                &["dpi", "dpcm", "dppx", "x"],
            ),
            (
                "FLOW_RELATIVE_UNITS",
                FLOW_RELATIVE_UNITS,
                &["vi", "vb", "cqi", "cqb"],
            ),
            (
                "UNITS",
                UNITS,
                &["%", "s", "ms", "deg", "turn", "Hz", "kHz", "dppx"],
            ),
            (
                "CAMEL_CASE_FUNCTIONS",
                CAMEL_CASE_FUNCTIONS,
                &["translateX", "scaleY", "rotateZ", "skewX"],
            ),
            (
                "COLOR_FUNCTIONS",
                COLOR_FUNCTIONS,
                &["rgb", "hsla", "oklch", "color-mix", "light-dark", "color"],
            ),
            (
                "MATH_FUNCTIONS",
                MATH_FUNCTIONS,
                &["calc", "calc-size", "clamp", "atan2", "round", "random"],
            ),
            (
                "SINGLE_ARGUMENT_MATH_FUNCTIONS",
                SINGLE_ARGUMENT_MATH_FUNCTIONS,
                &["abs", "sqrt", "sign"],
            ),
            (
                "BASIC_KEYWORDS",
                BASIC_KEYWORDS,
                &["initial", "inherit", "revert", "revert-layer", "unset"],
            ),
            (
                "SYSTEM_FONT_KEYWORDS",
                SYSTEM_FONT_KEYWORDS,
                &[
                    "caption",
                    "icon",
                    "menu",
                    "message-box",
                    "small-caption",
                    "status-bar",
                ],
            ),
            (
                "FONT_FAMILY_KEYWORDS",
                FONT_FAMILY_KEYWORDS,
                &[
                    "serif",
                    "sans-serif",
                    "monospace",
                    "system-ui",
                    "math",
                    "inherit",
                ],
            ),
            (
                "PREFIXED_SYSTEM_FONTS",
                PREFIXED_SYSTEM_FONTS,
                &["-apple-system", "-moz-button", "-webkit-body"],
            ),
            (
                "FONT_WEIGHT_KEYWORDS",
                FONT_WEIGHT_KEYWORDS,
                &["normal", "bold", "bolder", "100", "900"],
            ),
            (
                "FONT_SIZE_KEYWORDS",
                FONT_SIZE_KEYWORDS,
                &[
                    "xx-small",
                    "xxx-large",
                    "smaller",
                    "math",
                    "-webkit-xxx-large",
                ],
            ),
            (
                "FONT_SHORTHAND_KEYWORDS",
                FONT_SHORTHAND_KEYWORDS,
                &["italic", "small-caps", "condensed", "large", "normal"],
            ),
            (
                "ANIMATION_SHORTHAND_KEYWORDS",
                ANIMATION_SHORTHAND_KEYWORDS,
                &[
                    "ease-in-out",
                    "infinite",
                    "alternate",
                    "forwards",
                    "paused",
                    "step-start",
                ],
            ),
            ("GRID_ROW_KEYWORDS", GRID_ROW_KEYWORDS, &["auto", "span"]),
            (
                "COUNTER_INCREMENT_KEYWORDS",
                COUNTER_INCREMENT_KEYWORDS,
                &["none", "unset"],
            ),
            (
                "LIST_STYLE_TYPE_KEYWORDS",
                LIST_STYLE_TYPE_KEYWORDS,
                &["disc", "decimal", "lower-roman", "upper-alpha", "georgian"],
            ),
            (
                "LIST_STYLE_SHORTHAND_KEYWORDS",
                LIST_STYLE_SHORTHAND_KEYWORDS,
                &["inside", "outside", "none", "square"],
            ),
            (
                "CAMEL_CASE_KEYWORDS",
                CAMEL_CASE_KEYWORDS,
                &["currentColor", "optimizeSpeed", "geometricPrecision"],
            ),
            (
                "KEYFRAME_SELECTOR_KEYWORDS",
                KEYFRAME_SELECTOR_KEYWORDS,
                &["from", "to"],
            ),
            (
                "SYSTEM_COLORS_KEYWORDS",
                SYSTEM_COLORS_KEYWORDS,
                &[
                    "canvas",
                    "canvastext",
                    "buttonface",
                    "activeborder",
                    "-moz-buttondefault",
                ],
            ),
            (
                "NAMED_COLORS_KEYWORDS",
                NAMED_COLORS_KEYWORDS,
                &["aliceblue", "rebeccapurple", "yellowgreen"],
            ),
        ];
        for &(name, table, samples) in cases {
            assert_subset(name, samples, table);
        }
    }
}
