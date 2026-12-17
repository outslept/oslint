//! Selector tables: type selectors, pseudo-elements, and pseudo-classes with classifying helpers.
//!
//! Tables store lowercase names except SVG element spellings, which preserve
//! their conventional mixed case. Custom element names are matched by grammar,
//! not lookup. Lookups compare exact spellings and do not trim whitespace, fold
//! Unicode case, or decode CSS escapes; case handling is documented per item.

use super::in_set;

/// HTML element names classified as deprecated or obsolete.
///
/// Entries are lowercase and are grouped with [`HTML_TYPE_SELECTORS`] so that
/// obsolete selectors still resolve after validation.
pub const DEPRECATED_HTML_TYPE_SELECTORS: &[&str] = &[
    "acronym",
    "applet",
    "basefont",
    "big",
    "bgsound",
    "blink",
    "center",
    "content",
    "dir",
    "font",
    "frame",
    "frameset",
    "isindex",
    "keygen",
    "listing",
    "marquee",
    "menuitem",
    "multicol",
    "nextid",
    "nobr",
    "noembed",
    "noframes",
    "plaintext",
    "param",
    "popup",
    "rb",
    "rtc",
    "selectmenu",
    "shadow",
    "spacer",
    "strike",
    "tt",
    "xmp",
];

/// HTML element names in the standard category of the selector tables.
///
/// Entries are lowercase and use the same spellings as the HTML standard.
pub const STANDARD_HTML_TYPE_SELECTORS: &[&str] = &[
    "a",
    "abbr",
    "address",
    "area",
    "article",
    "aside",
    "audio",
    "b",
    "base",
    "bdi",
    "bdo",
    "blockquote",
    "body",
    "br",
    "button",
    "canvas",
    "caption",
    "cite",
    "code",
    "col",
    "colgroup",
    "data",
    "datalist",
    "dd",
    "del",
    "details",
    "dfn",
    "dialog",
    "div",
    "dl",
    "dt",
    "em",
    "embed",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hgroup",
    "hr",
    "html",
    "i",
    "iframe",
    "img",
    "input",
    "ins",
    "kbd",
    "label",
    "legend",
    "li",
    "link",
    "main",
    "map",
    "mark",
    "math",
    "menu",
    "meta",
    "meter",
    "nav",
    "noscript",
    "object",
    "ol",
    "optgroup",
    "option",
    "output",
    "p",
    "picture",
    "pre",
    "progress",
    "q",
    "rp",
    "rt",
    "ruby",
    "s",
    "samp",
    "script",
    "search",
    "section",
    "select",
    "selectedcontent",
    "slot",
    "small",
    "source",
    "span",
    "strong",
    "style",
    "sub",
    "summary",
    "sup",
    "svg",
    "table",
    "tbody",
    "td",
    "template",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "time",
    "title",
    "tr",
    "track",
    "u",
    "ul",
    "var",
    "video",
    "wbr",
];

/// HTML element names classified as experimental by the selector tables.
///
/// Entries are lowercase and may change or disappear; the consuming rule
/// decides whether to accept them.
pub const EXPERIMENTAL_HTML_TYPE_SELECTORS: &[&str] = &[
    "fencedframe",
    "listbox",
    "model",
    "portal",
    "selectlist",
    "geolocation",
    "usermedia",
    "install",
];

/// Combined standard, experimental, and deprecated HTML element names.
///
/// Concatenates the three HTML groups in that order; entries are lowercase and
/// duplicates are not expected between the source tables.
pub const HTML_TYPE_SELECTORS: &[&str] = concat_slices!(
    DEPRECATED_HTML_TYPE_SELECTORS,
    STANDARD_HTML_TYPE_SELECTORS,
    EXPERIMENTAL_HTML_TYPE_SELECTORS,
);

/// Deprecated SVG element names in their conventional mixed-case spelling.
///
/// Entries preserve the SVG source spelling rather than the lowercase short
/// form; callers that need a lowercase comparison should normalize the
/// selector beforehand.
pub const DEPRECATED_SVG_TYPE_SELECTORS: &[&str] = &[
    "altGlyph",
    "altGlyphDef",
    "altGlyphItem",
    "animateColor",
    "color-profile",
    "cursor",
    "font",
    "font-face",
    "font-face-format",
    "font-face-name",
    "font-face-src",
    "font-face-uri",
    "glyph",
    "glyphRef",
    "hatchPath",
    "hkern",
    "missing-glyph",
    "tref",
    "vkern",
];

/// Standard SVG element names in their conventional mixed-case spelling.
///
/// Entries preserve the SVG source spelling; see [`MIXED_CASE_SVG_TYPE_SELECTORS`]
/// for the subset that callers distinguish by case.
pub const STANDARD_SVG_TYPE_SELECTORS: &[&str] = &[
    "a",
    "animate",
    "animateMotion",
    "animateTransform",
    "circle",
    "clipPath",
    "defs",
    "desc",
    "ellipse",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feFuncA",
    "feFuncB",
    "feFuncG",
    "feFuncR",
    "feGaussianBlur",
    "feImage",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
    "filter",
    "foreignObject",
    "g",
    "image",
    "line",
    "linearGradient",
    "marker",
    "mask",
    "metadata",
    "mpath",
    "path",
    "pattern",
    "polygon",
    "polyline",
    "radialGradient",
    "rect",
    "script",
    "set",
    "stop",
    "style",
    "svg",
    "switch",
    "symbol",
    "text",
    "textPath",
    "title",
    "tspan",
    "use",
    "view",
];

/// SVG element names classified as experimental, in their lowercase short form.
///
/// Mixed-case spellings for the corresponding elements appear in
/// [`DEPRECATED_SVG_TYPE_SELECTORS`] and [`MIXED_CASE_SVG_TYPE_SELECTORS`].
pub const EXPERIMENTAL_SVG_TYPE_SELECTORS: &[&str] = &["hatch", "hatchpath"];

/// Combined standard, experimental, and deprecated SVG names in mixed case.
///
/// Preserves mixed case from the source tables; callers that need a lowercase
/// comparison should normalize before membership checks.
pub const SVG_TYPE_SELECTORS: &[&str] = concat_slices!(
    DEPRECATED_SVG_TYPE_SELECTORS,
    STANDARD_SVG_TYPE_SELECTORS,
    EXPERIMENTAL_SVG_TYPE_SELECTORS,
);

/// SVG element names with their conventional mixed-case spellings.
///
/// Use this table when a rule must distinguish the camel-cased SVG element
/// names from a lowercase rendering of the same spelling; other consumers can
/// rely on [`SVG_TYPE_SELECTORS`] alone.
pub const MIXED_CASE_SVG_TYPE_SELECTORS: &[&str] = &[
    "altGlyph",
    "altGlyphDef",
    "altGlyphItem",
    "animateColor",
    "glyphRef",
    "hatchPath",
    "animateMotion",
    "animateTransform",
    "clipPath",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feFuncA",
    "feFuncB",
    "feFuncG",
    "feFuncR",
    "feGaussianBlur",
    "feImage",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
    "foreignObject",
    "linearGradient",
    "radialGradient",
    "textPath",
];

/// MathML element names, both presentation and content elements.
///
/// Entries are lowercase and include the content MathML operator names that
/// appear in selectors as element names.
pub const MATHML_TYPE_SELECTORS: &[&str] = &[
    "abs",
    "and",
    "annotation",
    "annotation-xml",
    "apply",
    "approx",
    "arccos",
    "arccosh",
    "arccot",
    "arccoth",
    "arccsc",
    "arccsch",
    "arcsec",
    "arcsech",
    "arcsin",
    "arcsinh",
    "arctan",
    "arctanh",
    "arg",
    "bind",
    "bvar",
    "card",
    "cartesianproduct",
    "cbytes",
    "ceiling",
    "cerror",
    "ci",
    "cn",
    "codomain",
    "complexes",
    "compose",
    "condition",
    "conjugate",
    "cos",
    "cosh",
    "cot",
    "coth",
    "cs",
    "csc",
    "csch",
    "csymbol",
    "curl",
    "declare",
    "degree",
    "determinant",
    "diff",
    "divergence",
    "divide",
    "domain",
    "domainofapplication",
    "emptyset",
    "encoding",
    "eq",
    "equivalent",
    "eulergamma",
    "exists",
    "exp",
    "exponentiale",
    "factorial",
    "factorof",
    "false",
    "floor",
    "fn",
    "forall",
    "function",
    "gcd",
    "geq",
    "grad",
    "gt",
    "ident",
    "image",
    "imaginary",
    "imaginaryi",
    "implies",
    "in",
    "infinity",
    "int",
    "integers",
    "intersect",
    "interval",
    "inverse",
    "lambda",
    "laplacian",
    "lcm",
    "leq",
    "limit",
    "list",
    "ln",
    "log",
    "logbase",
    "lowlimit",
    "lt",
    "maction",
    "malign",
    "maligngroup",
    "malignmark",
    "malignscope",
    "math",
    "matrix",
    "matrixrow",
    "max",
    "mean",
    "median",
    "menclose",
    "merror",
    "mfenced",
    "mfrac",
    "mfraction",
    "mglyph",
    "mi",
    "min",
    "minus",
    "mlabeledtr",
    "mlongdiv",
    "mmultiscripts",
    "mn",
    "mo",
    "mode",
    "moment",
    "momentabout",
    "mover",
    "mpadded",
    "mphantom",
    "mprescripts",
    "mroot",
    "mrow",
    "ms",
    "mscarries",
    "mscarry",
    "msgroup",
    "msline",
    "mspace",
    "msqrt",
    "msrow",
    "mstack",
    "mstyle",
    "msub",
    "msubsup",
    "msup",
    "mtable",
    "mtd",
    "mtext",
    "mtr",
    "munder",
    "munderover",
    "naturalnumbers",
    "neq",
    "none",
    "not",
    "notanumber",
    "notin",
    "notprsubset",
    "notsubset",
    "or",
    "otherwise",
    "outerproduct",
    "partialdiff",
    "pi",
    "piece",
    "piecewise",
    "plus",
    "power",
    "primes",
    "product",
    "prsubset",
    "quotient",
    "rationals",
    "real",
    "reals",
    "reln",
    "rem",
    "root",
    "scalarproduct",
    "sdev",
    "sec",
    "sech",
    "select",
    "selector",
    "semantics",
    "sep",
    "set",
    "setdiff",
    "share",
    "sin",
    "sinh",
    "subset",
    "sum",
    "tan",
    "tanh",
    "tendsto",
    "times",
    "transpose",
    "true",
    "union",
    "uplimit",
    "var",
    "variance",
    "vector",
    "vectorproduct",
    "xor",
];

/// Hyphen-containing SVG and MathML names reserved from custom elements.
///
/// [`is_custom_element`] rejects entries in this table even though they fit
/// the custom element grammar, because the standard reserves the prefix for
/// those markup vocabularies.
pub const HYPHEN_CONTAINING_TYPE_SELECTORS: &[&str] = &[
    "annotation-xml",
    "color-profile",
    "font-face",
    "font-face-format",
    "font-face-name",
    "font-face-src",
    "font-face-uri",
    "missing-glyph",
];

/// Returns whether the tag name is a custom element name.
///
/// `selector` is matched as a bare tag name without a namespace prefix or
/// leading combinator. Follows the Stylelint `isCustomElement`: the name must
/// start with an ASCII lowercase letter, contain a hyphen, equal its own
/// lowercase form, and not be listed in [`HYPHEN_CONTAINING_TYPE_SELECTORS`].
/// Other characters are not restricted, so `x-foo!` qualifies while a name
/// with an uppercase letter in any script does not. It does not consult
/// registration or the document tree.
pub fn is_custom_element(selector: &str) -> bool {
    let bytes = selector.as_bytes();
    // Cheapest rejects first: the lowercase comparison allocates, so it runs
    // only for candidates that already have the right shape.
    if !bytes.first().is_some_and(u8::is_ascii_lowercase) || !bytes.contains(&b'-') {
        return false;
    }
    selector.to_lowercase() == selector && !in_set(HYPHEN_CONTAINING_TYPE_SELECTORS, selector)
}

/// Legacy pseudo-element names that also work with a single colon.
pub const LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS: &[&str] =
    &["before", "after", "first-line", "first-letter"];

/// The `::part()` pseudo-element name used to select exposed shadow parts.
pub const SHADOW_TREE_PSEUDO_ELEMENTS: &[&str] = &["part"];

/// Pseudo-elements backed by an actual element, including `::part()`.
///
/// Concatenates [`SHADOW_TREE_PSEUDO_ELEMENTS`] with the remaining
/// element-backed names; entries are lowercase.
pub const ELEMENT_BACKED_PSEUDO_ELEMENTS: &[&str] = concat_slices!(
    SHADOW_TREE_PSEUDO_ELEMENTS,
    &["details-content", "file-selector-button"],
);

/// Pseudo-element names that may follow another pseudo-element.
pub const SUB_PSEUDO_ELEMENTS: &[&str] = &["marker", "scroll-marker"];

/// Pseudo-elements representing an element, including `::slotted()`.
///
/// Concatenates [`ELEMENT_BACKED_PSEUDO_ELEMENTS`] with `slotted`, which
/// accepts a selector argument but still represents the slotted element.
pub const ELEMENT_REPRESENTING_PSEUDO_ELEMENTS: &[&str] =
    concat_slices!(ELEMENT_BACKED_PSEUDO_ELEMENTS, &["slotted"]);

/// WebKit scrollbar and resizer pseudo-elements, without leading colons.
pub const WEBKIT_SCROLLBAR_PSEUDO_ELEMENTS: &[&str] = &[
    "-webkit-resizer",
    "-webkit-scrollbar",
    "-webkit-scrollbar-button",
    "-webkit-scrollbar-corner",
    "-webkit-scrollbar-thumb",
    "-webkit-scrollbar-track",
    "-webkit-scrollbar-track-piece",
];

/// Vendor-specific pseudo-element names, without leading colons.
///
/// Concatenates [`WEBKIT_SCROLLBAR_PSEUDO_ELEMENTS`] with the Mozilla,
/// Microsoft, and remaining Apple entries; every entry includes the leading
/// hyphen of its vendor prefix.
pub const VENDOR_SPECIFIC_PSEUDO_ELEMENTS: &[&str] = concat_slices!(
    WEBKIT_SCROLLBAR_PSEUDO_ELEMENTS,
    &[
        "-moz-focus-inner",
        "-moz-focus-outer",
        "-moz-list-bullet",
        "-moz-meter-bar",
        "-moz-placeholder",
        "-moz-progress-bar",
        "-moz-range-progress",
        "-moz-range-thumb",
        "-moz-range-track",
        "-ms-browse",
        "-ms-check",
        "-ms-clear",
        "-ms-expand",
        "-ms-fill",
        "-ms-fill-lower",
        "-ms-fill-upper",
        "-ms-reveal",
        "-ms-thumb",
        "-ms-ticks-after",
        "-ms-ticks-before",
        "-ms-tooltip",
        "-ms-track",
        "-ms-value",
        "-webkit-calendar-picker-indicator",
        "-webkit-clear-button",
        "-webkit-color-swatch",
        "-webkit-color-swatch-wrapper",
        "-webkit-date-and-time-value",
        "-webkit-datetime-edit",
        "-webkit-datetime-edit-ampm-field",
        "-webkit-datetime-edit-day-field",
        "-webkit-datetime-edit-fields-wrapper",
        "-webkit-datetime-edit-hour-field",
        "-webkit-datetime-edit-millisecond-field",
        "-webkit-datetime-edit-minute-field",
        "-webkit-datetime-edit-month-field",
        "-webkit-datetime-edit-second-field",
        "-webkit-datetime-edit-text",
        "-webkit-datetime-edit-week-field",
        "-webkit-datetime-edit-year-field",
        "-webkit-details-marker",
        "-webkit-distributed",
        "-webkit-file-upload-button",
        "-webkit-input-placeholder",
        "-webkit-keygen-select",
        "-webkit-meter-bar",
        "-webkit-meter-even-less-good-value",
        "-webkit-meter-horizontal-bar",
        "-webkit-meter-horizontal-even-less-good-value",
        "-webkit-meter-horizontal-optimum-value",
        "-webkit-meter-horizontal-suboptimal-value",
        "-webkit-meter-inner-element",
        "-webkit-meter-optimum-value",
        "-webkit-meter-suboptimum-value",
        "-webkit-meter-vertical-bar",
        "-webkit-meter-vertical-even-less-good-value",
        "-webkit-meter-vertical-optimum-value",
        "-webkit-meter-vertical-suboptimal-value",
        "-webkit-progress-bar",
        "-webkit-progress-inner-element",
        "-webkit-progress-value",
        "-webkit-search-cancel-button",
        "-webkit-search-decoration",
        "-webkit-search-results-button",
        "-webkit-search-results-decoration",
        "-webkit-slider-runnable-track",
        "-webkit-slider-thumb",
        "-webkit-textfield-decoration-container",
        "-webkit-validation-bubble",
        "-webkit-validation-bubble-arrow",
        "-webkit-validation-bubble-arrow-clipper",
        "-webkit-validation-bubble-heading",
        "-webkit-validation-bubble-message",
        "-webkit-validation-bubble-text-block",
    ],
);

/// Deprecated shadow DOM pseudo-element names, without leading colons.
pub const DEPRECATED_PSEUDO_ELEMENTS: &[&str] = &["content", "shadow"];

/// Known pseudo-element names, without leading colons or arguments.
///
/// Includes vendor-specific and deprecated entries so that a rule can accept
/// any historical spelling. Callers that must distinguish those cases should
/// consult [`VENDOR_SPECIFIC_PSEUDO_ELEMENTS`] or
/// [`DEPRECATED_PSEUDO_ELEMENTS`] instead; this table merges them with the
/// standard and shadow-tree names.
pub const PSEUDO_ELEMENTS: &[&str] = &[
    "before",
    "after",
    "first-line",
    "first-letter",
    "-webkit-resizer",
    "-webkit-scrollbar",
    "-webkit-scrollbar-button",
    "-webkit-scrollbar-corner",
    "-webkit-scrollbar-thumb",
    "-webkit-scrollbar-track",
    "-webkit-scrollbar-track-piece",
    "-moz-focus-inner",
    "-moz-focus-outer",
    "-moz-list-bullet",
    "-moz-meter-bar",
    "-moz-placeholder",
    "-moz-progress-bar",
    "-moz-range-progress",
    "-moz-range-thumb",
    "-moz-range-track",
    "-ms-browse",
    "-ms-check",
    "-ms-clear",
    "-ms-expand",
    "-ms-fill",
    "-ms-fill-lower",
    "-ms-fill-upper",
    "-ms-reveal",
    "-ms-thumb",
    "-ms-ticks-after",
    "-ms-ticks-before",
    "-ms-tooltip",
    "-ms-track",
    "-ms-value",
    "-webkit-calendar-picker-indicator",
    "-webkit-clear-button",
    "-webkit-color-swatch",
    "-webkit-color-swatch-wrapper",
    "-webkit-date-and-time-value",
    "-webkit-datetime-edit",
    "-webkit-datetime-edit-ampm-field",
    "-webkit-datetime-edit-day-field",
    "-webkit-datetime-edit-fields-wrapper",
    "-webkit-datetime-edit-hour-field",
    "-webkit-datetime-edit-millisecond-field",
    "-webkit-datetime-edit-minute-field",
    "-webkit-datetime-edit-month-field",
    "-webkit-datetime-edit-second-field",
    "-webkit-datetime-edit-text",
    "-webkit-datetime-edit-week-field",
    "-webkit-datetime-edit-year-field",
    "-webkit-details-marker",
    "-webkit-distributed",
    "-webkit-file-upload-button",
    "-webkit-input-placeholder",
    "-webkit-keygen-select",
    "-webkit-meter-bar",
    "-webkit-meter-even-less-good-value",
    "-webkit-meter-horizontal-bar",
    "-webkit-meter-horizontal-even-less-good-value",
    "-webkit-meter-horizontal-optimum-value",
    "-webkit-meter-horizontal-suboptimal-value",
    "-webkit-meter-inner-element",
    "-webkit-meter-optimum-value",
    "-webkit-meter-suboptimum-value",
    "-webkit-meter-vertical-bar",
    "-webkit-meter-vertical-even-less-good-value",
    "-webkit-meter-vertical-optimum-value",
    "-webkit-meter-vertical-suboptimal-value",
    "-webkit-progress-bar",
    "-webkit-progress-inner-element",
    "-webkit-progress-value",
    "-webkit-search-cancel-button",
    "-webkit-search-decoration",
    "-webkit-search-results-button",
    "-webkit-search-results-decoration",
    "-webkit-slider-runnable-track",
    "-webkit-slider-thumb",
    "-webkit-textfield-decoration-container",
    "-webkit-validation-bubble",
    "-webkit-validation-bubble-arrow",
    "-webkit-validation-bubble-arrow-clipper",
    "-webkit-validation-bubble-heading",
    "-webkit-validation-bubble-message",
    "-webkit-validation-bubble-text-block",
    "part",
    "details-content",
    "file-selector-button",
    "marker",
    "scroll-marker",
    "slotted",
    "content",
    "shadow",
    "backdrop",
    "checkmark",
    "clear-icon",
    "color-swatch",
    "cue",
    "field-component",
    "field-separator",
    "field-text",
    "grammar-error",
    "highlight",
    "picker",
    "picker-icon",
    "placeholder",
    "scroll-button",
    "scroll-marker-group",
    "search-text",
    "selection",
    "slider-fill",
    "slider-thumb",
    "slider-track",
    "spelling-error",
    "step-control",
    "step-down",
    "step-up",
    "target-text",
    "view-transition",
    "view-transition-group",
    "view-transition-image-pair",
    "view-transition-new",
    "view-transition-old",
];

/// Pseudo-class names that take `An+B` without an `of` selector list.
pub const AN_PLUS_B_NOTATION_PSEUDO_CLASSES: &[&str] = &[
    "nth-column",
    "nth-last-column",
    "nth-last-of-type",
    "nth-of-type",
];

/// Pseudo-class names that take `An+B` with an optional `of` selector list.
pub const AN_PLUS_B_OF_S_NOTATION_PSEUDO_CLASSES: &[&str] = &["nth-child", "nth-last-child"];

/// Pseudo-class names that match based on document tree structure.
///
/// Concatenates [`AN_PLUS_B_OF_S_NOTATION_PSEUDO_CLASSES`] with the remaining
/// structural names. The narrower `An+B`-without-`of` table is not folded in
/// here because those pseudo-classes never match the `of S` grammar.
pub const TREE_STRUCTURAL_PSEUDO_CLASSES: &[&str] = concat_slices!(
    AN_PLUS_B_OF_S_NOTATION_PSEUDO_CLASSES,
    &[
        "empty",
        "first-child",
        "first-of-type",
        "last-child",
        "last-of-type",
        "nth-last-of-type",
        "nth-of-type",
        "only-child",
        "only-of-type",
        "root",
    ],
);

/// Pseudo-class names recognized in `@page` selectors, without `:`.
pub const AT_RULE_PAGE_PSEUDO_CLASSES: &[&str] =
    &["first", "right", "left", "blank", "recto", "verso", "nth"];

/// Pseudo-class names for directionality and language matching.
pub const LINGUISTIC_PSEUDO_CLASSES: &[&str] = &["dir", "lang"];

/// Direction identifiers accepted by `:dir()`.
pub const DIR_IDENTIFIERS: &[&str] = &["ltr", "rtl"];

/// Pseudo-class names that take forgiving selector lists.
pub const FORGIVING_PSEUDO_CLASSES: &[&str] = &["is", "where"];

/// Logical-combination pseudo-class names, including the legacy `matches` spelling.
pub const LOGICAL_COMBINATIONS_PSEUDO_CLASSES: &[&str] = &["has", "is", "matches", "not", "where"];

/// Deprecated pseudo-class names, without leading colons.
pub const DEPRECATED_PSEUDO_CLASSES: &[&str] = &[
    "-moz-any",
    "-webkit-any",
    "contains",
    "drop",
    "focus-ring",
    "fullscreen-ancestor",
    "matches",
    "popup-open",
    "top-layer",
    "user-error",
];

/// Vendor-specific pseudo-class names, without leading colons.
pub const VENDOR_SPECIFIC_PSEUDO_CLASSES: &[&str] = &[
    "-khtml-drag",
    "-moz-any",
    "-moz-any-link",
    "-moz-bound-element",
    "-moz-broken",
    "-moz-dir",
    "-moz-drag-over",
    "-moz-empty-except-children-with-localname",
    "-moz-first-node",
    "-moz-focusring",
    "-moz-full-screen",
    "-moz-full-screen-ancestor",
    "-moz-is-html",
    "-moz-last-node",
    "-moz-loading",
    "-moz-meter-optimum",
    "-moz-meter-sub-optimum",
    "-moz-meter-sub-sub-optimum",
    "-moz-only-whitespace",
    "-moz-placeholder",
    "-moz-read-only",
    "-moz-read-write",
    "-moz-submit-invalid",
    "-moz-suppressed",
    "-moz-table-border-nonzero",
    "-moz-ui-invalid",
    "-moz-ui-valid",
    "-moz-user-disabled",
    "-moz-window-inactive",
    "-ms-fullscreen",
    "-ms-input-placeholder",
    "-webkit-drag",
    "-webkit-any",
    "-webkit-any-link",
    "-webkit-autofill",
    "-webkit-full-screen",
    "-webkit-full-screen-ancestor",
];

/// State pseudo-class names used with WebKit scrollbar pseudo-elements.
pub const WEBKIT_SCROLLBAR_PSEUDO_CLASSES: &[&str] = &[
    "horizontal",
    "vertical",
    "decrement",
    "increment",
    "start",
    "end",
    "double-button",
    "single-button",
    "no-button",
    "corner-present",
    "window-inactive",
];

/// Pseudo-class names for media resource states such as playback or buffering.
pub const RESOURCE_STATE_PSEUDO_CLASSES: &[&str] = &[
    "buffering",
    "muted",
    "paused",
    "playing",
    "seeking",
    "stalled",
    "volume-locked",
];

/// Known pseudo-class names, without leading colons or arguments.
///
/// Concatenates the notation groups, the logical-combination and linguistic
/// tables, structural names, resource-state names, and vendor-specific entries
/// with the standard and remaining deprecated names. `-moz-any`,
/// `-webkit-any`, and `matches` are not duplicated here because they already
/// appear through [`VENDOR_SPECIFIC_PSEUDO_CLASSES`] or
/// [`LOGICAL_COMBINATIONS_PSEUDO_CLASSES`]; the comment on the inline group
/// below records that.
pub const PSEUDO_CLASSES: &[&str] = concat_slices!(
    AN_PLUS_B_NOTATION_PSEUDO_CLASSES,
    LINGUISTIC_PSEUDO_CLASSES,
    LOGICAL_COMBINATIONS_PSEUDO_CLASSES,
    AN_PLUS_B_OF_S_NOTATION_PSEUDO_CLASSES,
    &[
        "empty",
        "first-child",
        "first-of-type",
        "last-child",
        "last-of-type",
        "only-child",
        "only-of-type",
        "root",
    ],
    RESOURCE_STATE_PSEUDO_CLASSES,
    VENDOR_SPECIFIC_PSEUDO_CLASSES,
    &[
        // Deprecated names, excluding the ones already present above.
        "contains",
        "drop",
        "focus-ring",
        "fullscreen-ancestor",
        "popup-open",
        "top-layer",
        "user-error",
        // Standard names.
        "active-view-transition-type",
        "active-view-transition",
        "active",
        "any-link",
        "autofill",
        "blank",
        "checked",
        "current",
        "default",
        "defined",
        "disabled",
        "enabled",
        "even-less-good-value",
        "focus-visible",
        "focus-within",
        "focus",
        "fullscreen",
        "future",
        "has-slotted",
        "heading",
        "high-value",
        "host-context",
        "host",
        "hover",
        "in-range",
        "indeterminate",
        "invalid",
        "link",
        "low-value",
        "modal",
        "open",
        "optimal-value",
        "optional",
        "out-of-range",
        "past",
        "picture-in-picture",
        "placeholder-shown",
        "popover-open",
        "read-only",
        "read-write",
        "required",
        "scope",
        "state",
        "suboptimal-value",
        "target",
        "unchecked",
        "unresolved",
        "user-invalid",
        "user-valid",
        "valid",
        "visited",
        "window-inactive",
    ],
);

/// HTML elements tracked for `:disabled` and `:enabled`.
pub const DISABLEABLE_ELEMENTS: &[&str] = &[
    "button", "fieldset", "input", "optgroup", "option", "select", "textarea",
];

/// HTML elements tracked for `:checked`.
pub const CHECKABLE_ELEMENTS: &[&str] = &["input", "option"];

/// HTML elements tracked for `:required` and `:optional`.
pub const REQUIRABLE_ELEMENTS: &[&str] = &["input", "select", "textarea"];

/// HTML elements tracked for validity and user-validity pseudo-classes.
pub const VALIDATABLE_ELEMENTS: &[&str] =
    &["button", "fieldset", "form", "input", "select", "textarea"];

/// HTML elements tracked for `:in-range` and `:out-of-range`.
pub const RANGEABLE_ELEMENTS: &[&str] = &["input"];

/// HTML elements tracked for `:placeholder-shown`.
pub const PLACEHOLDER_SHOWABLE_ELEMENTS: &[&str] = &["input", "textarea"];

/// HTML elements tracked for `:default`.
pub const DEFAULTABLE_ELEMENTS: &[&str] = &["button", "input", "option"];

/// HTML elements tracked for `:autofill`.
pub const AUTOFILLABLE_ELEMENTS: &[&str] = &["input", "select", "textarea"];

/// HTML elements tracked for `:any-link`, `:link`, and `:visited`.
pub const LINK_ELEMENTS: &[&str] = &["a", "area"];

/// Returns tracked HTML element names for a pseudo-class, or `None` when unmapped.
///
/// `pseudo_class` must be an exact lowercase name without a leading `:`. The
/// lookup identifies which elements can match; it does not inspect element
/// attributes or state (an `input` type, an `a` element's `href`). Pseudo-
/// classes that apply to every element are not in this table and return
/// `None`.
pub fn applicable_elements_by_pseudo_class(pseudo_class: &str) -> Option<&'static [&'static str]> {
    match pseudo_class {
        "any-link" | "link" | "visited" => Some(LINK_ELEMENTS),
        "autofill" => Some(AUTOFILLABLE_ELEMENTS),
        "checked" => Some(CHECKABLE_ELEMENTS),
        "default" => Some(DEFAULTABLE_ELEMENTS),
        "disabled" | "enabled" => Some(DISABLEABLE_ELEMENTS),
        "in-range" | "out-of-range" => Some(RANGEABLE_ELEMENTS),
        "invalid" | "user-invalid" | "user-valid" | "valid" => Some(VALIDATABLE_ELEMENTS),
        "optional" | "required" => Some(REQUIRABLE_ELEMENTS),
        "placeholder-shown" => Some(PLACEHOLDER_SHOWABLE_ELEMENTS),
        _ => None,
    }
}

/// Returns whether the pseudo-class takes a selector list argument.
///
/// `name` may begin with any number of colons; those are stripped and the name
/// is folded to ASCII lowercase before the lookup. The check consults
/// [`LOGICAL_COMBINATIONS_PSEUDO_CLASSES`] and
/// [`AN_PLUS_B_OF_S_NOTATION_PSEUDO_CLASSES`]; the vendor aliases `-moz-any`
/// and `-webkit-any` also take selector lists but are tracked only in
/// [`VENDOR_SPECIFIC_PSEUDO_CLASSES`].
pub fn is_context_functional_pseudo_class(name: &str) -> bool {
    is_context_functional_normalized(&crate::utils::text::normalize_pseudo_name(name))
}

fn is_context_functional_normalized(norm: &str) -> bool {
    in_set(LOGICAL_COMBINATIONS_PSEUDO_CLASSES, norm)
        || in_set(AN_PLUS_B_OF_S_NOTATION_PSEUDO_CLASSES, norm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::reference::test_support::{assert_bool, assert_subset};

    #[test]
    fn applicable_elements_by_pseudo_class_lookup() {
        let cases: &[(&str, Option<&[&str]>)] = &[
            ("any-link", Some(LINK_ELEMENTS)),
            ("link", Some(&["a", "area"])),
            ("visited", Some(LINK_ELEMENTS)),
            ("autofill", Some(&["input", "select", "textarea"])),
            ("checked", Some(&["input", "option"])),
            ("default", Some(&["button", "input", "option"])),
            ("disabled", Some(DISABLEABLE_ELEMENTS)),
            ("enabled", Some(DISABLEABLE_ELEMENTS)),
            ("in-range", Some(&["input"])),
            ("out-of-range", Some(RANGEABLE_ELEMENTS)),
            ("invalid", Some(VALIDATABLE_ELEMENTS)),
            ("user-invalid", Some(VALIDATABLE_ELEMENTS)),
            ("user-valid", Some(VALIDATABLE_ELEMENTS)),
            (
                "valid",
                Some(&["button", "fieldset", "form", "input", "select", "textarea"]),
            ),
            ("optional", Some(REQUIRABLE_ELEMENTS)),
            ("required", Some(&["input", "select", "textarea"])),
            ("placeholder-shown", Some(&["input", "textarea"])),
            ("hover", None),
            ("Checked", None),
            (":checked", None),
            ("", None),
        ];
        for &(input, expected) in cases {
            assert_eq!(
                applicable_elements_by_pseudo_class(input),
                expected,
                "{input:?}"
            );
        }
    }

    #[test]
    fn is_custom_element_rejects_reserved_names_uppercase_and_non_type_selectors() {
        assert_bool(
            is_custom_element,
            &[
                ("x-foo", true),
                ("X-foo", false),
                ("x-Foo", false),
                ("X-FOO", false),
                (".foo", false),
                (".foo-bar", false),
                ("#foo", false),
                ("#foo-bar", false),
                (":foo", false),
                (":foo-bar", false),
                ("::foo", false),
                ("::foo-bar", false),
                ("div", false),
                ("dIv", false),
                ("DiV", false),
                ("DIV", false),
                ("foo", false),
                ("acronym", false),
                ("font-face", false),
                ("clipPath", false),
                ("abs", false),
                ("annotation-xml", false),
                ("applet", false),
            ],
        );
        assert_bool(
            is_custom_element,
            &[
                ("my-element", true),
                ("a-", true),
                ("missing-glyph", false),
                ("1-foo", false),
                ("-foo", false),
                ("", false),
            ],
        );
    }

    #[test]
    fn is_custom_element_accepts_non_ascii_letters_and_emoji_after_the_hyphen() {
        assert_bool(
            is_custom_element,
            &[
                ("math-α", true),
                ("emotion-😍", true),
                // A non-ASCII initial letter is rejected by the cheap byte check.
                ("é-foo", false),
            ],
        );
    }

    #[test]
    fn is_custom_element_accepts_any_character_that_lowercases_to_itself() {
        assert_bool(
            is_custom_element,
            &[
                ("x-foo!", true),
                ("x-foo bar", true),
                ("x-foo.bar", true),
                ("x-foo:bar", true),
                ("x_foo-bar", true),
                ("x-", true),
                ("x-foo\u{a0}", true),
            ],
        );
    }

    #[test]
    fn is_custom_element_rejects_names_with_an_uppercase_letter_in_any_script() {
        assert_bool(
            is_custom_element,
            &[
                ("x-\u{c4}", false),
                ("x-\u{391}", false),
                ("x-\u{130}", false),
                ("x-\u{3a3}", false),
                ("x-\u{1c5}", false),
                ("x-\u{2160}", false),
                ("-x-foo", false),
            ],
        );
    }

    #[test]
    fn is_context_functional_pseudo_class_accepts_logical_and_nth_child_names_ignoring_colons_and_case()
     {
        assert_bool(
            is_context_functional_pseudo_class,
            &[
                (":hover", false),
                (":has", true),
                (":is", true),
                (":matches", true),
                (":not", true),
                (":where", true),
                (":nth-child", true),
                (":nth-last-child", true),
            ],
        );
        assert_bool(
            is_context_functional_pseudo_class,
            &[
                ("is", true),
                (":NOT", true),
                ("::where", true),
                (":nth-of-type", false),
                (":host", false),
                ("", false),
            ],
        );
    }

    #[test]
    fn selector_tables_contain_the_sampled_upstream_entries() {
        let cases: &[(&str, &[&str], &[&str])] = &[
            (
                "HTML_TYPE_SELECTORS",
                HTML_TYPE_SELECTORS,
                &["div", "a", "acronym", "marquee", "template", "search"],
            ),
            (
                "SVG_TYPE_SELECTORS",
                SVG_TYPE_SELECTORS,
                &["svg", "clipPath", "feGaussianBlur", "altGlyph", "hatch"],
            ),
            (
                "MIXED_CASE_SVG_TYPE_SELECTORS",
                MIXED_CASE_SVG_TYPE_SELECTORS,
                &["clipPath", "linearGradient", "textPath"],
            ),
            (
                "MATHML_TYPE_SELECTORS",
                MATHML_TYPE_SELECTORS,
                &["math", "mrow", "abs", "annotation-xml"],
            ),
            (
                "HYPHEN_CONTAINING_TYPE_SELECTORS",
                HYPHEN_CONTAINING_TYPE_SELECTORS,
                &["annotation-xml", "font-face", "missing-glyph"],
            ),
            (
                "LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS",
                LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS,
                &["before", "after", "first-line", "first-letter"],
            ),
            (
                "PSEUDO_ELEMENTS",
                PSEUDO_ELEMENTS,
                &[
                    "before",
                    "placeholder",
                    "selection",
                    "part",
                    "slotted",
                    "-webkit-scrollbar",
                    "view-transition",
                ],
            ),
            (
                "WEBKIT_SCROLLBAR_PSEUDO_ELEMENTS",
                WEBKIT_SCROLLBAR_PSEUDO_ELEMENTS,
                &[
                    "-webkit-scrollbar",
                    "-webkit-scrollbar-thumb",
                    "-webkit-resizer",
                ],
            ),
            (
                "AN_PLUS_B_NOTATION_PSEUDO_CLASSES",
                AN_PLUS_B_NOTATION_PSEUDO_CLASSES,
                &[
                    "nth-column",
                    "nth-last-column",
                    "nth-last-of-type",
                    "nth-of-type",
                ],
            ),
            (
                "TREE_STRUCTURAL_PSEUDO_CLASSES",
                TREE_STRUCTURAL_PSEUDO_CLASSES,
                &["root", "empty", "first-child", "only-of-type", "nth-child"],
            ),
            (
                "AT_RULE_PAGE_PSEUDO_CLASSES",
                AT_RULE_PAGE_PSEUDO_CLASSES,
                &["first", "right", "left", "blank"],
            ),
            (
                "PSEUDO_CLASSES",
                PSEUDO_CLASSES,
                &[
                    "hover",
                    "focus-visible",
                    "has",
                    "is",
                    "where",
                    "not",
                    "nth-child",
                    "host",
                    "popover-open",
                ],
            ),
            (
                "DEPRECATED_PSEUDO_CLASSES",
                DEPRECATED_PSEUDO_CLASSES,
                &["matches"],
            ),
            (
                "WEBKIT_SCROLLBAR_PSEUDO_CLASSES",
                WEBKIT_SCROLLBAR_PSEUDO_CLASSES,
                &["horizontal", "vertical", "decrement", "window-inactive"],
            ),
        ];
        for &(name, table, samples) in cases {
            assert_subset(name, samples, table);
        }
    }
}
