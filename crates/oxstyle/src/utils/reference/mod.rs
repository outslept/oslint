//! CSS reference tables and lookups consumed by lint rules.
//!
//! Tables store literal spellings rather than complete CSS grammars or
//! browser-support data. Lookups compare strings without trimming whitespace
//! or decoding CSS escapes; case handling is documented per lookup.
//!
//! Tables are split by topic into private submodules. Everything is re-exported
//! here so callers use one stable path, `crate::utils::reference::NAME`.

#![expect(
    dead_code,
    reason = "reference tables mirror Stylelint data; some entries are shared by upcoming rules"
)]

/// Concatenates slices of string slices into a single static slice.
///
/// Expands to a fixed-size array whose length is the sum of the inputs and
/// returns a reference to it, so the result is usable in `const` context.
/// A `const fn` cannot concatenate slices, hence the macro. Every argument must
/// be a `&[&str]` with a `const` length.
macro_rules! concat_slices {
    ($($slice:expr),+ $(,)?) => {{
        const LEN: usize = $( $slice.len() + )+ 0;
        const ARR: [&str; LEN] = {
            let mut out = [""; LEN];
            let mut out_idx = 0;
            $(
                let slice: &[&str] = $slice;
                let mut i = 0;
                while i < slice.len() {
                    out[out_idx] = slice[i];
                    out_idx += 1;
                    i += 1;
                }
            )+
            out
        };
        &ARR
    }};
}

/// Returns whether `value` occurs in `set`, comparing with `==`.
///
/// The scan is linear in `set.len()` and does not trim whitespace, decode CSS
/// escapes, or ignore case. Prefer [`in_set_ignore_case`] when ASCII case
/// folding is required.
#[inline]
pub fn in_set(set: &[&str], value: &str) -> bool {
    set.contains(&value)
}

/// Returns whether `value` occurs in `set`, ignoring ASCII case.
///
/// Compares with `eq_ignore_ascii_case`; only ASCII letters are folded, so
/// non-ASCII case distinctions remain significant. Entries and `value` are not
/// trimmed, and no CSS escapes are decoded. The scan is linear in `set.len()`,
/// with a string comparison per entry.
#[inline]
pub fn in_set_ignore_case(set: &[&str], value: &str) -> bool {
    set.iter().any(|item| item.eq_ignore_ascii_case(value))
}

mod at_rules;
mod autoprefixer;
mod properties;
mod selectors;
mod values;

pub use at_rules::*;
pub use autoprefixer::*;
pub use properties::*;
pub use selectors::*;
pub use values::*;

#[cfg(test)]
mod test_support {
    //! Assertion helpers shared by the reference-file tests.
    //!
    //! These helpers do not check for duplicates unless a test does so
    //! separately; see [`assert_same_set`].

    /// Asserts `f(input) == expected` for every case.
    ///
    /// `f` must be a function pointer, so it cannot capture state. The panic
    /// message includes the failing input.
    pub(super) fn assert_bool(f: fn(&str) -> bool, cases: &[(&str, bool)]) {
        for &(input, expected) in cases {
            assert_eq!(f(input), expected, "input: {input:?}");
        }
    }

    /// Asserts every item of `sub` is present in `sup`.
    ///
    /// Comparison uses `contains`, so duplicates in `sub` are checked
    /// independently. `name` is included in the panic message for context.
    pub(super) fn assert_subset(name: &str, sub: &[&str], sup: &[&str]) {
        for s in sub {
            assert!(sup.contains(s), "{name}: {s:?} missing");
        }
    }

    /// Asserts `a` and `b` contain the same items in any order.
    ///
    /// Precondition: both slices must be free of duplicates; otherwise the
    /// length check and mutual subset checks can accept different multisets.
    /// The reference tables are tested for duplicates separately.
    pub(super) fn assert_same_set(name: &str, a: &[&str], b: &[&str]) {
        assert_eq!(a.len(), b.len(), "{name}: length mismatch");
        assert_subset(name, a, b);
        assert_subset(name, b, a);
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{assert_same_set, assert_subset};
    use super::*;

    /// Builds `(name, table)` pairs for the drift checks.
    ///
    /// One table per line keeps additions and reorderings easy to review.
    macro_rules! tables {
        ($($name:ident),* $(,)?) => {
            &[$((stringify!($name), $name)),*]
        };
    }

    /// Every public string table in this module, used by coverage and drift checks.
    const TABLES: &[(&str, &[&str])] = tables! {
        LENGTH_UNITS,
        RESOLUTION_UNITS,
        FLOW_RELATIVE_UNITS,
        UNITS,
        DEPRECATED_AT_KEYWORDS,
        NESTING_SUPPORTED_AT_KEYWORDS,
        DECLARATION_CONTAINING_AT_KEYWORDS,
        PAGE_MARGIN_AT_KEYWORDS,
        FONT_FEATURE_VALUE_TYPES,
        AT_KEYWORDS,
        CAMEL_CASE_FUNCTIONS,
        HUE_AS_FIRST_COMPONENT_COLOR_FUNCTIONS,
        HUE_AS_THIRD_COMPONENT_COLOR_FUNCTIONS,
        HUE_COLOR_FUNCTIONS,
        LIGHTNESS_ZERO_TO_ONE_COLOR_FUNCTIONS,
        LIGHTNESS_ZERO_TO_HUNDRED_COLOR_FUNCTIONS,
        LIGHTNESS_COLOR_FUNCTIONS,
        WITH_ALPHA_ALIAS_COLOR_FUNCTIONS,
        WITHOUT_ALPHA_ALIAS_COLOR_FUNCTIONS,
        LEGACY_NOTATION_COLOR_FUNCTIONS,
        COLOR_FUNCTIONS,
        SINGLE_ARGUMENT_MATH_FUNCTIONS,
        MATH_FUNCTIONS,
        DEPRECATED_MEDIA_TYPES_NAMES,
        PREFIXES,
        DEPRECATED_MEDIA_FEATURE_NAMES,
        RANGE_TYPE_MEDIA_FEATURE_NAMES,
        RANGE_TYPE_MEDIA_FEATURE_NAMES_WITH_MIN_MAX_PREFIX,
        DISCRETE_TYPE_MEDIA_FEATURE_NAMES,
        MEDIA_FEATURE_NAMES,
        BASIC_KEYWORDS,
        CSS_WIDE_KEYWORDS,
        DISPLAY_OUTSIDE_KEYWORDS,
        DISPLAY_INSIDE_KEYWORDS,
        DISPLAY_LEGACY_KEYWORDS,
        DISPLAY_LIST_ITEM_KEYWORD,
        SYSTEM_FONT_KEYWORDS,
        FONT_FAMILY_KEYWORDS,
        APPLE_SYSTEM_FONTS,
        MOZILLA_SYSTEM_FONTS,
        WEBKIT_SYSTEM_FONTS,
        PREFIXED_SYSTEM_FONTS,
        FONT_WEIGHT_RELATIVE_KEYWORDS,
        FONT_WEIGHT_ABSOLUTE_KEYWORDS,
        FONT_WEIGHT_NON_NUMERIC_KEYWORDS,
        FONT_WEIGHT_NUMERIC_KEYWORDS,
        FONT_WEIGHT_NUMERIC_KEYWORDS_WITH_NAMED_EQUIVALENT,
        FONT_WEIGHT_KEYWORDS,
        FONT_STYLE_KEYWORDS,
        FONT_VARIANT_CSS2_KEYWORDS,
        FONT_STRETCH_KEYWORDS,
        FONT_SIZE_KEYWORDS,
        LINE_HEIGHT_KEYWORDS,
        FONT_SHORTHAND_KEYWORDS,
        ANIMATION_NAME_KEYWORDS,
        ANIMATION_TIMING_FUNCTION_KEYWORDS,
        ANIMATION_ITERATION_COUNT_KEYWORDS,
        ANIMATION_DIRECTION_KEYWORDS,
        ANIMATION_FILL_MODE_KEYWORDS,
        ANIMATION_PLAY_STATE_KEYWORDS,
        ANIMATION_SHORTHAND_KEYWORDS,
        GRID_ROW_KEYWORDS,
        GRID_COLUMN_KEYWORDS,
        GRID_AREA_KEYWORDS,
        COUNTER_INCREMENT_KEYWORDS,
        COUNTER_RESET_KEYWORDS,
        LIST_STYLE_TYPE_KEYWORDS,
        LIST_STYLE_POSITION_KEYWORDS,
        LIST_STYLE_IMAGE_KEYWORDS,
        LIST_STYLE_SHORTHAND_KEYWORDS,
        CAMEL_CASE_KEYWORDS,
        KEYFRAME_SELECTOR_KEYWORDS,
        PREFIXED_SYSTEM_COLOR_KEYWORDS,
        DEPRECATED_SYSTEM_COLOR_KEYWORDS,
        SYSTEM_COLORS_KEYWORDS,
        NAMED_COLORS_KEYWORDS,
        ACCEPT_CUSTOM_IDENTS_PROPERTIES,
        ACCEPT_PROPERTY_NAMES_PROPERTIES,
        SHORTHAND_PROPERTIES,
        SINGLE_VALUE_COLOR_PROPERTIES,
        MULTI_VALUE_COLOR_PROPERTIES,
        COLOR_PROPERTIES,
        LONGHAND_TIME_PROPERTIES,
        SHORTHAND_TIME_PROPERTIES,
        PAGE_CONTEXT_PROPERTIES,
        MARGIN_CONTEXT_PROPERTIES,
        PREVIOUSLY_KNOWN_PROPERTIES,
        PREVIOUSLY_KNOWN_PREFIXED_PROPERTIES,
        FLOW_RELATIVE_PROPERTIES,
        DEPRECATED_HTML_TYPE_SELECTORS,
        STANDARD_HTML_TYPE_SELECTORS,
        EXPERIMENTAL_HTML_TYPE_SELECTORS,
        HTML_TYPE_SELECTORS,
        DEPRECATED_SVG_TYPE_SELECTORS,
        STANDARD_SVG_TYPE_SELECTORS,
        EXPERIMENTAL_SVG_TYPE_SELECTORS,
        SVG_TYPE_SELECTORS,
        MIXED_CASE_SVG_TYPE_SELECTORS,
        MATHML_TYPE_SELECTORS,
        HYPHEN_CONTAINING_TYPE_SELECTORS,
        LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS,
        SHADOW_TREE_PSEUDO_ELEMENTS,
        ELEMENT_BACKED_PSEUDO_ELEMENTS,
        SUB_PSEUDO_ELEMENTS,
        ELEMENT_REPRESENTING_PSEUDO_ELEMENTS,
        WEBKIT_SCROLLBAR_PSEUDO_ELEMENTS,
        VENDOR_SPECIFIC_PSEUDO_ELEMENTS,
        DEPRECATED_PSEUDO_ELEMENTS,
        PSEUDO_ELEMENTS,
        PERCENTAGE_KEYFRAME_WITH_NAMED_EQUIVALENT,
        AN_PLUS_B_NOTATION_PSEUDO_CLASSES,
        AN_PLUS_B_OF_S_NOTATION_PSEUDO_CLASSES,
        TREE_STRUCTURAL_PSEUDO_CLASSES,
        AT_RULE_PAGE_PSEUDO_CLASSES,
        LINGUISTIC_PSEUDO_CLASSES,
        DIR_IDENTIFIERS,
        FORGIVING_PSEUDO_CLASSES,
        LOGICAL_COMBINATIONS_PSEUDO_CLASSES,
        DEPRECATED_PSEUDO_CLASSES,
        VENDOR_SPECIFIC_PSEUDO_CLASSES,
        WEBKIT_SCROLLBAR_PSEUDO_CLASSES,
        RESOURCE_STATE_PSEUDO_CLASSES,
        PSEUDO_CLASSES,
        DISABLEABLE_ELEMENTS,
        CHECKABLE_ELEMENTS,
        REQUIRABLE_ELEMENTS,
        VALIDATABLE_ELEMENTS,
        RANGEABLE_ELEMENTS,
        PLACEHOLDER_SHOWABLE_ELEMENTS,
        DEFAULTABLE_ELEMENTS,
        AUTOFILLABLE_ELEMENTS,
        LINK_ELEMENTS,
        COLOR_PROFILE_DESCRIPTORS,
        COUNTER_STYLE_DESCRIPTORS,
        FONT_FACE_DESCRIPTORS,
        FONT_FEATURE_VALUES_DESCRIPTORS,
        FONT_PALETTE_VALUES_DESCRIPTORS,
        PAGE_DESCRIPTORS,
        POSITION_TRY_DESCRIPTORS,
        PROPERTY_DESCRIPTORS,
        VIEW_TRANSITION_DESCRIPTORS,
        VIEWPORT_DESCRIPTORS,
        AUTOPREFIXABLE_AT_RULES,
        AUTOPREFIXABLE_SELECTORS,
        AUTOPREFIXABLE_PROPERTIES,
        AUTOPREFIXABLE_PROPERTY_VALUES,
    };

    const MIXED_CASE_TABLES: &[&str] = &[
        "UNITS",
        "CAMEL_CASE_FUNCTIONS",
        "CAMEL_CASE_KEYWORDS",
        "DEPRECATED_SVG_TYPE_SELECTORS",
        "STANDARD_SVG_TYPE_SELECTORS",
        "SVG_TYPE_SELECTORS",
        "MIXED_CASE_SVG_TYPE_SELECTORS",
    ];

    /// Returns the concatenated production source of the reference submodules.
    ///
    /// Text after the first `#[cfg(test)]` in each file is discarded so test
    /// code cannot influence the table parsing. The `include_str!` paths are
    /// relative to this file.
    fn production_source() -> String {
        const FILES: &[&str] = &[
            include_str!("mod.rs"),
            include_str!("at_rules.rs"),
            include_str!("autoprefixer.rs"),
            include_str!("properties.rs"),
            include_str!("selectors.rs"),
            include_str!("values.rs"),
        ];
        FILES
            .iter()
            .map(|file| file.split("#[cfg(test)]").next().unwrap())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn every_public_table_constant_is_listed_in_tables() {
        // The production files of this module are the single source of truth.
        let production = production_source();
        let missing: Vec<&str> = production
            .lines()
            .filter_map(|l| l.strip_prefix("pub const "))
            .filter(|l| l.contains(": &[&str]"))
            .filter_map(|l| l.split(':').next())
            .filter(|name| !TABLES.iter().any(|(t, _)| t == name))
            .collect();
        assert!(
            missing.is_empty(),
            "tables missing from TABLES: {missing:?}"
        );
    }

    #[test]
    fn no_table_contains_duplicate_entries() {
        for &(name, table) in TABLES {
            let mut seen = std::collections::HashSet::new();
            for entry in table {
                assert!(seen.insert(*entry), "{name}: duplicate {entry:?}");
            }
        }
    }

    #[test]
    fn no_table_contains_empty_or_whitespace_padded_entries() {
        for &(name, table) in TABLES {
            assert!(!table.is_empty(), "{name}: empty table");
            for entry in table {
                assert!(!entry.is_empty(), "{name}: empty entry");
                assert_eq!(entry.trim(), *entry, "{name}: padded {entry:?}");
            }
        }
    }

    #[test]
    fn table_entries_are_lowercase_except_in_the_mixed_case_tables() {
        for &(name, table) in TABLES {
            let has_upper = table
                .iter()
                .any(|e| e.bytes().any(|b| b.is_ascii_uppercase()));
            assert_eq!(has_upper, MIXED_CASE_TABLES.contains(&name), "{name}");
        }
    }

    #[test]
    fn composed_tables_equal_the_union_of_their_parts() {
        // Deduplicate because upstream unions are sets, while `concat_slices!`
        // concatenates and may repeat entries across tables.
        let cat = |parts: &[&[&'static str]]| -> Vec<&'static str> {
            let mut out: Vec<&str> = Vec::new();
            for part in parts {
                for s in *part {
                    if !out.contains(s) {
                        out.push(s);
                    }
                }
            }
            out
        };
        let mixed: Vec<&str> = SVG_TYPE_SELECTORS
            .iter()
            .copied()
            .filter(|s| *s != s.to_lowercase())
            .collect();
        let flow_units: Vec<&str> = UNITS
            .iter()
            .filter_map(|u| physical_to_flow_relative_unit(u))
            .flat_map(|(a, b)| [a, b])
            .collect();
        let cases: &[(&str, &[&str], Vec<&str>)] = &[
            (
                "CSS_WIDE_KEYWORDS",
                CSS_WIDE_KEYWORDS,
                cat(&[BASIC_KEYWORDS]),
            ),
            (
                "GRID_COLUMN_KEYWORDS",
                GRID_COLUMN_KEYWORDS,
                cat(&[GRID_ROW_KEYWORDS]),
            ),
            (
                "GRID_AREA_KEYWORDS",
                GRID_AREA_KEYWORDS,
                cat(&[GRID_ROW_KEYWORDS]),
            ),
            (
                "COUNTER_RESET_KEYWORDS",
                COUNTER_RESET_KEYWORDS,
                cat(&[COUNTER_INCREMENT_KEYWORDS]),
            ),
            (
                "HUE_COLOR_FUNCTIONS",
                HUE_COLOR_FUNCTIONS,
                cat(&[
                    HUE_AS_FIRST_COMPONENT_COLOR_FUNCTIONS,
                    HUE_AS_THIRD_COMPONENT_COLOR_FUNCTIONS,
                ]),
            ),
            (
                "LIGHTNESS_COLOR_FUNCTIONS",
                LIGHTNESS_COLOR_FUNCTIONS,
                cat(&[
                    LIGHTNESS_ZERO_TO_ONE_COLOR_FUNCTIONS,
                    LIGHTNESS_ZERO_TO_HUNDRED_COLOR_FUNCTIONS,
                ]),
            ),
            (
                "LEGACY_NOTATION_COLOR_FUNCTIONS",
                LEGACY_NOTATION_COLOR_FUNCTIONS,
                cat(&[
                    WITH_ALPHA_ALIAS_COLOR_FUNCTIONS,
                    WITHOUT_ALPHA_ALIAS_COLOR_FUNCTIONS,
                ]),
            ),
            (
                "MEDIA_FEATURE_NAMES",
                MEDIA_FEATURE_NAMES,
                cat(&[
                    DEPRECATED_MEDIA_FEATURE_NAMES,
                    RANGE_TYPE_MEDIA_FEATURE_NAMES,
                    RANGE_TYPE_MEDIA_FEATURE_NAMES_WITH_MIN_MAX_PREFIX,
                    DISCRETE_TYPE_MEDIA_FEATURE_NAMES,
                ]),
            ),
            (
                "PREFIXED_SYSTEM_FONTS",
                PREFIXED_SYSTEM_FONTS,
                cat(&[
                    APPLE_SYSTEM_FONTS,
                    MOZILLA_SYSTEM_FONTS,
                    WEBKIT_SYSTEM_FONTS,
                ]),
            ),
            (
                "FONT_WEIGHT_NON_NUMERIC_KEYWORDS",
                FONT_WEIGHT_NON_NUMERIC_KEYWORDS,
                cat(&[FONT_WEIGHT_RELATIVE_KEYWORDS, FONT_WEIGHT_ABSOLUTE_KEYWORDS]),
            ),
            (
                "FONT_WEIGHT_KEYWORDS",
                FONT_WEIGHT_KEYWORDS,
                cat(&[
                    BASIC_KEYWORDS,
                    FONT_WEIGHT_NON_NUMERIC_KEYWORDS,
                    FONT_WEIGHT_NUMERIC_KEYWORDS,
                ]),
            ),
            (
                "FONT_SHORTHAND_KEYWORDS",
                FONT_SHORTHAND_KEYWORDS,
                cat(&[
                    BASIC_KEYWORDS,
                    FONT_STYLE_KEYWORDS,
                    FONT_VARIANT_CSS2_KEYWORDS,
                    FONT_WEIGHT_KEYWORDS,
                    FONT_STRETCH_KEYWORDS,
                    FONT_SIZE_KEYWORDS,
                    LINE_HEIGHT_KEYWORDS,
                    FONT_FAMILY_KEYWORDS,
                ]),
            ),
            (
                "ANIMATION_SHORTHAND_KEYWORDS",
                ANIMATION_SHORTHAND_KEYWORDS,
                cat(&[
                    BASIC_KEYWORDS,
                    ANIMATION_NAME_KEYWORDS,
                    ANIMATION_TIMING_FUNCTION_KEYWORDS,
                    ANIMATION_ITERATION_COUNT_KEYWORDS,
                    ANIMATION_DIRECTION_KEYWORDS,
                    ANIMATION_FILL_MODE_KEYWORDS,
                    ANIMATION_PLAY_STATE_KEYWORDS,
                ]),
            ),
            (
                "LIST_STYLE_SHORTHAND_KEYWORDS",
                LIST_STYLE_SHORTHAND_KEYWORDS,
                cat(&[
                    BASIC_KEYWORDS,
                    LIST_STYLE_TYPE_KEYWORDS,
                    LIST_STYLE_POSITION_KEYWORDS,
                    LIST_STYLE_IMAGE_KEYWORDS,
                ]),
            ),
            (
                "COLOR_PROPERTIES",
                COLOR_PROPERTIES,
                cat(&[SINGLE_VALUE_COLOR_PROPERTIES, MULTI_VALUE_COLOR_PROPERTIES]),
            ),
            (
                "HTML_TYPE_SELECTORS",
                HTML_TYPE_SELECTORS,
                cat(&[
                    DEPRECATED_HTML_TYPE_SELECTORS,
                    STANDARD_HTML_TYPE_SELECTORS,
                    EXPERIMENTAL_HTML_TYPE_SELECTORS,
                ]),
            ),
            (
                "SVG_TYPE_SELECTORS",
                SVG_TYPE_SELECTORS,
                cat(&[
                    DEPRECATED_SVG_TYPE_SELECTORS,
                    STANDARD_SVG_TYPE_SELECTORS,
                    EXPERIMENTAL_SVG_TYPE_SELECTORS,
                ]),
            ),
            (
                "MIXED_CASE_SVG_TYPE_SELECTORS",
                MIXED_CASE_SVG_TYPE_SELECTORS,
                mixed,
            ),
            (
                "FLOW_RELATIVE_UNITS",
                FLOW_RELATIVE_UNITS,
                cat(&[&flow_units]),
            ),
        ];
        for (name, actual, expected) in cases {
            assert_same_set(name, actual, expected);
        }
        let subsets: &[(&str, &[&str], &[&str])] = &[
            (
                "BASIC_KEYWORDS in FONT_FAMILY_KEYWORDS",
                BASIC_KEYWORDS,
                FONT_FAMILY_KEYWORDS,
            ),
            (
                "BASIC_KEYWORDS in SYSTEM_FONT_KEYWORDS",
                BASIC_KEYWORDS,
                SYSTEM_FONT_KEYWORDS,
            ),
            (
                "BASIC_KEYWORDS in FONT_SIZE_KEYWORDS",
                BASIC_KEYWORDS,
                FONT_SIZE_KEYWORDS,
            ),
            (
                "DEPRECATED_AT_KEYWORDS in AT_KEYWORDS",
                DEPRECATED_AT_KEYWORDS,
                AT_KEYWORDS,
            ),
            (
                "NESTING_SUPPORTED_AT_KEYWORDS in AT_KEYWORDS",
                NESTING_SUPPORTED_AT_KEYWORDS,
                AT_KEYWORDS,
            ),
            (
                "PAGE_MARGIN_AT_KEYWORDS in AT_KEYWORDS",
                PAGE_MARGIN_AT_KEYWORDS,
                AT_KEYWORDS,
            ),
            (
                "FONT_FEATURE_VALUE_TYPES in AT_KEYWORDS",
                FONT_FEATURE_VALUE_TYPES,
                AT_KEYWORDS,
            ),
            ("LENGTH_UNITS in UNITS", LENGTH_UNITS, UNITS),
            ("RESOLUTION_UNITS in UNITS", RESOLUTION_UNITS, UNITS),
            (
                "SINGLE_ARGUMENT_MATH_FUNCTIONS in MATH_FUNCTIONS",
                SINGLE_ARGUMENT_MATH_FUNCTIONS,
                MATH_FUNCTIONS,
            ),
            (
                "DEPRECATED_SYSTEM_COLOR_KEYWORDS in SYSTEM_COLORS_KEYWORDS",
                DEPRECATED_SYSTEM_COLOR_KEYWORDS,
                SYSTEM_COLORS_KEYWORDS,
            ),
            (
                "PREFIXED_SYSTEM_COLOR_KEYWORDS in SYSTEM_COLORS_KEYWORDS",
                PREFIXED_SYSTEM_COLOR_KEYWORDS,
                SYSTEM_COLORS_KEYWORDS,
            ),
            (
                "AN_PLUS_B_OF_S in TREE_STRUCTURAL",
                AN_PLUS_B_OF_S_NOTATION_PSEUDO_CLASSES,
                TREE_STRUCTURAL_PSEUDO_CLASSES,
            ),
            (
                "AN_PLUS_B in PSEUDO_CLASSES",
                AN_PLUS_B_NOTATION_PSEUDO_CLASSES,
                PSEUDO_CLASSES,
            ),
            (
                "LOGICAL_COMBINATIONS in PSEUDO_CLASSES",
                LOGICAL_COMBINATIONS_PSEUDO_CLASSES,
                PSEUDO_CLASSES,
            ),
            (
                "FORGIVING in LOGICAL_COMBINATIONS",
                FORGIVING_PSEUDO_CLASSES,
                LOGICAL_COMBINATIONS_PSEUDO_CLASSES,
            ),
            (
                "LINGUISTIC in PSEUDO_CLASSES",
                LINGUISTIC_PSEUDO_CLASSES,
                PSEUDO_CLASSES,
            ),
            (
                "LEVEL_ONE_AND_TWO in PSEUDO_ELEMENTS",
                LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS,
                PSEUDO_ELEMENTS,
            ),
            (
                "ELEMENT_REPRESENTING in PSEUDO_ELEMENTS",
                ELEMENT_REPRESENTING_PSEUDO_ELEMENTS,
                PSEUDO_ELEMENTS,
            ),
            (
                "VENDOR_SPECIFIC in PSEUDO_ELEMENTS",
                VENDOR_SPECIFIC_PSEUDO_ELEMENTS,
                PSEUDO_ELEMENTS,
            ),
            (
                "SHADOW_TREE in ELEMENT_BACKED",
                SHADOW_TREE_PSEUDO_ELEMENTS,
                ELEMENT_BACKED_PSEUDO_ELEMENTS,
            ),
            (
                "ELEMENT_BACKED in ELEMENT_REPRESENTING",
                ELEMENT_BACKED_PSEUDO_ELEMENTS,
                ELEMENT_REPRESENTING_PSEUDO_ELEMENTS,
            ),
        ];
        for &(name, sub, sup) in subsets {
            assert_subset(name, sub, sup);
        }
    }

    #[test]
    fn in_set_matches_exact_case_only() {
        let set = &["foo", "Bar"];
        let cases = [
            ("foo", true),
            ("Bar", true),
            ("FOO", false),
            ("bar", false),
            ("", false),
            ("baz", false),
        ];
        for (input, expected) in cases {
            assert_eq!(in_set(set, input), expected, "{input:?}");
        }
        assert!(!in_set(&[], "foo"));
    }

    #[test]
    fn in_set_ignore_case_matches_ascii_case_insensitively() {
        let set = &["foo", "Bar"];
        let cases = [
            ("foo", true),
            ("FOO", true),
            ("bar", true),
            ("bAR", true),
            ("", false),
            ("fo", false),
        ];
        for (input, expected) in cases {
            assert_eq!(in_set_ignore_case(set, input), expected, "{input:?}");
        }
        assert!(!in_set_ignore_case(&[], "foo"));
    }

    /// FNV-1a fingerprint of `table`, with a newline after each entry.
    ///
    /// Used to compare ordered table contents in the reference tests. Not
    /// cryptographic; a collision is theoretically possible but not a concern
    /// for drift detection.
    fn fingerprint(table: &[&str]) -> u64 {
        // FNV-1a 64-bit parameters.
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for entry in table {
            for byte in entry.bytes().chain(std::iter::once(b'\n')) {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
        }
        hash
    }

    /// Joins a lookup result with commas for comparison.
    ///
    /// Returns `None` unchanged. An empty slice becomes an empty string, which
    /// the expected output distinguishes from a missing key by omitting the
    /// `map` line entirely.
    fn joined(values: Option<&[&str]>) -> Option<String> {
        values.map(|values| values.join(","))
    }

    /// Returns the expected representation of a map lookup, or `None` if absent.
    ///
    /// `map` must be one of the map names recognized by the reference generator.
    /// `key` is passed to the corresponding lookup function; `expected` is used
    /// only to reconstruct the `physical>flow` pairs of the nested map.
    ///
    /// # Panics
    ///
    /// Panics if `map` is not listed here, which means a new map was added to
    /// the expected data without a corresponding lookup in this test.
    fn snapshot_map_value(map: &str, key: &str, expected: &str) -> Option<String> {
        match map {
            "flowRelativeValueKeywordsByProperty" => {
                joined(flow_relative_value_keywords_for_property(key))
            }
            "physicalToFlowRelativeValueKeywordsByProperty" => expected
                .split(',')
                .map(|pair| {
                    let (physical, _) = pair.split_once('>')?;
                    let flow = physical_to_flow_relative_value_keyword(key, physical)?;
                    Some(format!("{physical}>{flow}"))
                })
                .collect::<Option<Vec<_>>>()
                .map(|pairs| pairs.join(",")),
            "mediaFeatureNameAllowedValueKeywords" => {
                joined(media_feature_name_allowed_value_keywords(key))
            }
            "mediaFeatureNameAllowedValueTypes" => {
                joined(media_feature_name_allowed_value_types(key))
            }
            "longhandSubPropertiesOfShorthandProperties" => {
                joined(longhand_sub_properties_of_shorthand(key))
            }
            "physicalShorthandToFlowRelativeProperties" => {
                joined(physical_shorthand_to_flow_relative_properties(key))
            }
            "shorthandToResetToInitialProperty" => {
                joined(shorthand_to_reset_to_initial_property(key))
            }
            "applicableElementsByPseudoClass" => joined(applicable_elements_by_pseudo_class(key)),
            "physicalToFlowRelativeProperties" => {
                physical_to_flow_relative_property(key).map(str::to_owned)
            }
            "physicalShorthandToFlowRelativePropertiesByAxis" => {
                physical_shorthand_to_flow_relative_by_axis(key)
                    .map(|(block, inline, axes)| format!("{block},{inline},{axes}"))
            }
            "physicalToFlowRelativeUnits" => {
                physical_to_flow_relative_unit(key).map(|(h, v)| format!("{h},{v}"))
            }
            other => panic!("the snapshot has a map without a lookup in this test: {other}"),
        }
    }

    /// Tables not checked under their own name.
    const UNPINNED_TABLES: &[&str] = &[
        // An alias of `BASIC_KEYWORDS`, which is checked under its own name.
        "CSS_WIDE_KEYWORDS",
        // The keys of `longhandSubPropertiesOfShorthandProperties`, a Map, so
        // the expected data has no Set record for them.
        "SHORTHAND_PROPERTIES",
        // These descriptor tables are a hand-made copy and are not compared
        // with Stylelint's lexer data yet.
        "COLOR_PROFILE_DESCRIPTORS",
        "COUNTER_STYLE_DESCRIPTORS",
        "FONT_FACE_DESCRIPTORS",
        "FONT_FEATURE_VALUES_DESCRIPTORS",
        "FONT_PALETTE_VALUES_DESCRIPTORS",
        "PAGE_DESCRIPTORS",
        "POSITION_TRY_DESCRIPTORS",
        "PROPERTY_DESCRIPTORS",
        "VIEW_TRANSITION_DESCRIPTORS",
        "VIEWPORT_DESCRIPTORS",
    ];

    use std::collections::BTreeSet;

    /// Stylelint map export names and the lookup function standing in for each.
    ///
    /// The expected data stores map entries keyed by the Stylelint name; the test
    /// below reads the `match` arms of the corresponding function to check keys.
    const LOOKUPS: &[(&str, &str)] = &[
        (
            "applicableElementsByPseudoClass",
            "applicable_elements_by_pseudo_class",
        ),
        (
            "flowRelativeValueKeywordsByProperty",
            "flow_relative_value_keywords_for_property",
        ),
        (
            "longhandSubPropertiesOfShorthandProperties",
            "longhand_sub_properties_of_shorthand",
        ),
        (
            "mediaFeatureNameAllowedValueKeywords",
            "media_feature_name_allowed_value_keywords",
        ),
        (
            "mediaFeatureNameAllowedValueTypes",
            "media_feature_name_allowed_value_types",
        ),
        (
            "physicalShorthandToFlowRelativeProperties",
            "physical_shorthand_to_flow_relative_properties",
        ),
        (
            "physicalShorthandToFlowRelativePropertiesByAxis",
            "physical_shorthand_to_flow_relative_by_axis",
        ),
        (
            "physicalToFlowRelativeProperties",
            "physical_to_flow_relative_property",
        ),
        (
            "physicalToFlowRelativeUnits",
            "physical_to_flow_relative_unit",
        ),
        (
            "physicalToFlowRelativeValueKeywordsByProperty",
            "physical_to_flow_relative_value_keyword",
        ),
        (
            "shorthandToResetToInitialProperty",
            "shorthand_to_reset_to_initial_property",
        ),
    ];

    /// Map whose lookup takes a property key and an inner keyword key.
    ///
    /// Its arms are checked at both levels by the reference table tests.
    const NESTED_MAP: &str = "physicalToFlowRelativeValueKeywordsByProperty";

    /// One `match` arm: the string literals of its pattern and the body text.
    struct Arm {
        keys: Vec<String>,
        body: String,
    }

    /// Splits `text` (the inside of a `match` block) into non-wildcard arms.
    ///
    /// Accepts only patterns made of string literals, `|`, and the wildcard
    /// `_`. Anything else panics, so a new spelling cannot silently cause arms
    /// to be skipped. The wildcard arm is omitted because it has no keys.
    ///
    /// # Panics
    ///
    /// Panics on unsupported pattern bytes, an unterminated string, or a
    /// pattern without `=>`.
    fn match_arms(text: &str) -> Vec<Arm> {
        let bytes = text.as_bytes();
        let mut arms = Vec::new();
        let mut at = 0;
        loop {
            let mut keys = Vec::new();
            while at < bytes.len() && !text[at..].starts_with("=>") {
                match bytes[at] {
                    b'"' => {
                        let end = at + 1 + text[at + 1..].find('"').expect("unterminated string");
                        keys.push(text[at + 1..end].to_owned());
                        at = end + 1;
                    }
                    b'|' | b'_' | b',' | b' ' | b'\t' | b'\r' | b'\n' => at += 1,
                    other => panic!("unsupported pattern byte {:?} at {at}", other as char),
                }
            }
            if at >= bytes.len() {
                assert!(keys.is_empty(), "a pattern without `=>`: {keys:?}");
                return arms;
            }
            at += 2;
            while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
                at += 1;
            }
            let start = at;
            let block = bytes.get(at) == Some(&b'{');
            let mut depth = 0_usize;
            let mut end = bytes.len();
            while at < bytes.len() {
                match bytes[at] {
                    b'"' => at += 1 + text[at + 1..].find('"').expect("unterminated string"),
                    b'(' | b'[' | b'{' => depth += 1,
                    b')' | b']' | b'}' => {
                        depth = depth.saturating_sub(1);
                        if block && depth == 0 {
                            end = at + 1;
                            at += 1;
                            break;
                        }
                    }
                    b',' if depth == 0 => {
                        end = at;
                        at += 1;
                        break;
                    }
                    _ => {}
                }
                at += 1;
            }
            if !keys.is_empty() {
                arms.push(Arm {
                    keys,
                    body: text[start..end].to_owned(),
                });
            }
        }
    }

    /// Returns the text between the first `{` of `text` and its matching `}`.
    ///
    /// # Panics
    ///
    /// Panics if no `{` is found or the braces are unbalanced.
    fn braced(text: &str) -> &str {
        let open = text.find('{').expect("no opening brace");
        let mut depth = 0_usize;
        let mut in_string = false;
        for (offset, ch) in text[open..].char_indices() {
            match ch {
                '"' => in_string = !in_string,
                '{' if !in_string => depth += 1,
                '}' if !in_string => {
                    depth -= 1;
                    if depth == 0 {
                        return &text[open + 1..open + offset];
                    }
                }
                _ => {}
            }
        }
        panic!("unbalanced braces");
    }

    /// Returns the text inside the first `match` of `pub fn <function>` in `code`.
    ///
    /// # Panics
    ///
    /// Panics if the function or its `match` is not found. Panics are
    /// intentional: the test should fail when the production source no longer
    /// matches the expected shape.
    fn lookup_arms<'a>(code: &'a str, function: &str) -> &'a str {
        let head = format!("pub fn {function}(");
        let start = code
            .find(&head)
            .unwrap_or_else(|| panic!("no lookup function {function}"));
        let rest = &code[start..];
        let keyword = rest
            .find("match ")
            .unwrap_or_else(|| panic!("{function}: no match"));
        braced(&rest[keyword..])
    }

    /// Formats keys that differ between `expected` and `found`.
    ///
    /// Returns `None` when both sets are equal. `what` identifies the map or
    /// function in the message.
    fn key_differences<'a>(
        what: &str,
        expected: &BTreeSet<&'a str>,
        found: &BTreeSet<&'a str>,
    ) -> Option<String> {
        let missing: Vec<&&str> = expected.difference(found).collect();
        let extra: Vec<&&str> = found.difference(expected).collect();
        (!missing.is_empty() || !extra.is_empty()).then(|| {
            format!(
                "{what}: keys of Stylelint missing here: {missing:?}; keys Stylelint does not have: {extra:?}"
            )
        })
    }
}
