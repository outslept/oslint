//! Builds the message for a configured rule name that Stylelint does not know: 1:1 of
//! every linted file, error severity, and up to three similarly named rule suggestions.
//! Attaching the message to a file's result belongs to the result layer.

/// Names at a larger Levenshtein distance than this are never suggested.
const MAX_LEVENSHTEIN_DISTANCE: usize = 6;

/// At most this many names are suggested.
const MAX_SUGGESTIONS_COUNT: usize = 3;

/// Distances `1..=NEAREST_BUCKETS` are the "near" ones: the first non-empty such bucket
/// is suggested on its own. Farther buckets are only joined when none of these has a name.
const NEAREST_BUCKETS: usize = 3;

/// Canonical Stylelint rule names in Stylelint's order. Suggestions use this list so
/// they do not depend on the rules oslint implements.
const STYLELINT_RULE_NAMES: [&str; 153] = [
    "alpha-value-notation",
    "annotation-no-unknown",
    "at-charset-rule-no-invalid",
    "at-rule-allowed-list",
    "at-rule-descriptor-no-unknown",
    "at-rule-descriptor-value-no-unknown",
    "at-rule-disallowed-list",
    "at-rule-empty-line-before",
    "at-rule-no-deprecated",
    "at-rule-no-unknown",
    "at-rule-no-vendor-prefix",
    "at-rule-prelude-no-invalid",
    "at-rule-property-required-list",
    "block-no-empty",
    "block-no-redundant-nested-style-rules",
    "color-function-alias-notation",
    "color-function-notation",
    "color-hex-alpha",
    "color-hex-length",
    "color-named",
    "color-no-hex",
    "color-no-invalid-hex",
    "comment-empty-line-before",
    "comment-no-empty",
    "comment-pattern",
    "comment-whitespace-inside",
    "comment-word-disallowed-list",
    "container-name-pattern",
    "custom-media-pattern",
    "custom-property-empty-line-before",
    "custom-property-no-missing-var-function",
    "custom-property-pattern",
    "declaration-block-no-duplicate-custom-properties",
    "declaration-block-no-duplicate-properties",
    "declaration-block-no-redundant-longhand-properties",
    "declaration-block-no-shorthand-property-overrides",
    "declaration-empty-line-before",
    "declaration-no-important",
    "declaration-property-custom-property-allowed-list",
    "declaration-property-max-values",
    "declaration-property-unit-allowed-list",
    "declaration-property-unit-disallowed-list",
    "declaration-property-value-allowed-list",
    "declaration-property-value-disallowed-list",
    "declaration-property-value-keyword-no-deprecated",
    "declaration-property-value-no-unknown",
    "display-notation",
    "font-family-name-quotes",
    "font-family-no-duplicate-names",
    "font-family-no-missing-generic-family-keyword",
    "font-weight-notation",
    "function-allowed-list",
    "function-calc-no-unspaced-operator",
    "function-disallowed-list",
    "function-linear-gradient-no-nonstandard-direction",
    "function-name-case",
    "function-no-unknown",
    "function-url-no-scheme-relative",
    "function-url-quotes",
    "function-url-scheme-allowed-list",
    "function-url-scheme-disallowed-list",
    "hue-degree-notation",
    "import-notation",
    "keyframe-block-no-duplicate-selectors",
    "keyframe-declaration-no-important",
    "keyframe-selector-notation",
    "keyframes-name-pattern",
    "layer-name-pattern",
    "length-zero-no-unit",
    "lightness-notation",
    "max-nesting-depth",
    "media-feature-name-allowed-list",
    "media-feature-name-disallowed-list",
    "media-feature-name-no-unknown",
    "media-feature-name-no-vendor-prefix",
    "media-feature-name-unit-allowed-list",
    "media-feature-name-value-allowed-list",
    "media-feature-name-value-no-unknown",
    "media-feature-range-notation",
    "media-query-no-invalid",
    "media-type-no-deprecated",
    "named-grid-areas-no-invalid",
    "nesting-selector-no-missing-scoping-root",
    "no-descending-specificity",
    "no-duplicate-at-import-rules",
    "no-duplicate-selectors",
    "no-empty-source",
    "no-invalid-double-slash-comments",
    "no-invalid-position-at-import-rule",
    "no-invalid-position-declaration",
    "no-irregular-whitespace",
    "no-unknown-animations",
    "no-unknown-custom-media",
    "no-unknown-custom-properties",
    "number-max-precision",
    "property-allowed-list",
    "property-disallowed-list",
    "property-layout-mappings",
    "property-no-deprecated",
    "property-no-unknown",
    "property-no-vendor-prefix",
    "relative-selector-nesting-notation",
    "rule-empty-line-before",
    "rule-nesting-at-rule-required-list",
    "rule-selector-property-disallowed-list",
    "selector-anb-no-unmatchable",
    "selector-attribute-name-disallowed-list",
    "selector-attribute-operator-allowed-list",
    "selector-attribute-operator-disallowed-list",
    "selector-attribute-quotes",
    "selector-class-pattern",
    "selector-combinator-allowed-list",
    "selector-combinator-disallowed-list",
    "selector-disallowed-list",
    "selector-id-pattern",
    "selector-max-attribute",
    "selector-max-class",
    "selector-max-combinators",
    "selector-max-compound-selectors",
    "selector-max-id",
    "selector-max-pseudo-class",
    "selector-max-specificity",
    "selector-max-type",
    "selector-max-universal",
    "selector-nested-pattern",
    "selector-no-deprecated",
    "selector-no-invalid",
    "selector-no-qualifying-type",
    "selector-no-unmatchable",
    "selector-no-vendor-prefix",
    "selector-not-notation",
    "selector-pseudo-class-allowed-list",
    "selector-pseudo-class-disallowed-list",
    "selector-pseudo-class-no-unknown",
    "selector-pseudo-element-allowed-list",
    "selector-pseudo-element-colon-notation",
    "selector-pseudo-element-disallowed-list",
    "selector-pseudo-element-no-unknown",
    "selector-type-case",
    "selector-type-no-unknown",
    "shorthand-property-no-redundant-values",
    "string-no-newline",
    "syntax-string-no-invalid",
    "time-min-milliseconds",
    "unit-allowed-list",
    "unit-disallowed-list",
    "unit-layout-mappings",
    "unit-no-unknown",
    "value-keyword-case",
    "value-keyword-layout-mappings",
    "value-no-invalid",
    "value-no-vendor-prefix",
    "value-type-custom-property-required-list",
];

/// `Unknown rule X.`, followed by ` Did you mean a, b, c?` when a known rule is close.
#[must_use]
pub(crate) fn unknown_rule_message(rule_name: &str) -> String {
    message_among(&STYLELINT_RULE_NAMES, rule_name)
}

fn message_among(known: &[&str], rule_name: &str) -> String {
    let suggestions = extract_suggestions(known, rule_name);
    if suggestions.is_empty() {
        format!("Unknown rule {rule_name}.")
    } else {
        format!(
            "Unknown rule {rule_name}. Did you mean {}?",
            suggestions.join(", ")
        )
    }
}

/// `extractSuggestions`: known names grouped by distance (1 to 6), the nearest group
/// of distance 1 to 3 wins, otherwise the groups of distance 4 to 6 are joined; at most
/// three names either way.
fn extract_suggestions<'a>(known: &[&'a str], rule_name: &str) -> Vec<&'a str> {
    let mut buckets: [Vec<&'a str>; MAX_LEVENSHTEIN_DISTANCE] = Default::default();
    for &existing in known {
        let distance = levenshtein_distance(existing, rule_name);
        // Distance 0 would be a known rule, which Stylelint never asks about.
        if (1..=MAX_LEVENSHTEIN_DISTANCE).contains(&distance) {
            buckets[distance - 1].push(existing);
        }
    }

    let mut far: Vec<&'a str> = Vec::new();
    for (i, bucket) in buckets.into_iter().enumerate() {
        if bucket.is_empty() {
            continue;
        }
        if i < NEAREST_BUCKETS {
            return bucket.into_iter().take(MAX_SUGGESTIONS_COUNT).collect();
        }
        far.extend(bucket);
    }
    far.truncate(MAX_SUGGESTIONS_COUNT);
    far
}

/// The fewest single-character insertions, deletions and substitutions that turn one
/// string into the other.
///
/// Characters are compared as UTF-16 code units so a character outside the Basic
/// Multilingual Plane counts as two.
fn levenshtein_distance(a: &str, b: &str) -> usize {
    let b_units: Vec<u16> = b.encode_utf16().collect();
    // Each entry holds the distance from the current prefix of `a` to a non-empty
    // prefix of `b`. The row is updated in place, one code unit of `a` at a time.
    let mut row: Vec<usize> = (1..=b_units.len()).collect();
    let mut distance = b_units.len();
    for (i, code) in a.encode_utf16().enumerate() {
        let mut diagonal = i;
        let mut left = i + 1;
        for (cell, &unit) in row.iter_mut().zip(&b_units) {
            let above = *cell;
            let substitution_cost = usize::from(code != unit);
            let current = (above + 1).min(left + 1).min(diagonal + substitution_cost);
            *cell = current;
            diagonal = above;
            left = current;
        }
        distance = left;
    }
    distance
}

#[cfg(test)]
mod tests {
    mod message {
        use std::collections::HashSet;

        use super::super::{STYLELINT_RULE_NAMES, message_among, unknown_rule_message};

        #[test]
        fn a_misspelled_rule_name_suggests_the_rule_one_edit_away() {
            // The first two match the documented message examples.
            assert_eq!(
                unknown_rule_message("color-namd"),
                "Unknown rule color-namd. Did you mean color-named?"
            );
            assert_eq!(
                unknown_rule_message("function-allowed-lst"),
                "Unknown rule function-allowed-lst. Did you mean function-allowed-list?"
            );
            assert_eq!(
                unknown_rule_message("selector-max-typ"),
                "Unknown rule selector-max-typ. Did you mean selector-max-type?"
            );
        }

        #[test]
        fn a_name_far_from_every_rule_gets_no_suggestion() {
            let name = "z".repeat(40);
            assert_eq!(unknown_rule_message(&name), format!("Unknown rule {name}."));
        }

        #[test]
        fn the_nearest_bucket_wins_and_is_cut_to_three_names() {
            let known = ["abcde", "abca", "abcb", "abcc", "abcd"];
            assert_eq!(
                message_among(&known, "abc"),
                "Unknown rule abc. Did you mean abca, abcb, abcc?"
            );
        }

        #[test]
        fn buckets_beyond_the_third_are_joined_by_distance_and_cut_to_three_names() {
            // Distances to "xxxxxx": abcdef 6, ghijkl 6, xabcde 5, xxabcd 4, abcdefghijk 11.
            let known = ["abcdef", "ghijkl", "xabcde", "xxabcd", "abcdefghijk"];
            assert_eq!(
                message_among(&known, "xxxxxx"),
                "Unknown rule xxxxxx. Did you mean xxabcd, xabcde, abcdef?"
            );
        }

        #[test]
        fn a_bucket_within_three_edits_hides_the_farther_ones() {
            // Distances to "xxxxxx": xabcde 5, xxxabc 3.
            let known = ["xabcde", "xxxabc"];
            assert_eq!(
                message_among(&known, "xxxxxx"),
                "Unknown rule xxxxxx. Did you mean xxxabc?"
            );
        }

        #[test]
        fn names_more_than_six_edits_away_are_not_suggested() {
            assert_eq!(
                message_among(&["abcdefghijk"], "xxxxxx"),
                "Unknown rule xxxxxx."
            );
        }

        #[test]
        fn stylelint_rule_names_are_unique() {
            let unique: HashSet<&str> = STYLELINT_RULE_NAMES.iter().copied().collect();
            assert_eq!(unique.len(), STYLELINT_RULE_NAMES.len());
        }
    }

    mod distance {
        use super::super::levenshtein_distance;

        #[test]
        fn levenshtein_distance_of_simple_strings() {
            assert_eq!(levenshtein_distance("", ""), 0);
            assert_eq!(levenshtein_distance("", "foo"), 3);
            assert_eq!(levenshtein_distance("foo", ""), 3);
            assert_eq!(levenshtein_distance("foo", "foo"), 0);
            assert_eq!(levenshtein_distance("foo", "fo"), 1);
            assert_eq!(levenshtein_distance("fo", "foo"), 1);
            assert_eq!(levenshtein_distance("foo", "fob"), 1);
            assert_eq!(levenshtein_distance("ab", "ba"), 2);
            assert_eq!(levenshtein_distance("kitten", "sitting"), 3);
            assert_eq!(levenshtein_distance("sitting", "kitten"), 3);
            assert_eq!(levenshtein_distance("color-namd", "color-named"), 1);
        }

        #[test]
        fn levenshtein_distance_compares_utf16_code_units() {
            // U+1F600 and U+1F601 are written as escapes: GRINNING FACE and
            // GRINNING FACE WITH SMILING EYES, two UTF-16 code units each.
            assert_eq!(levenshtein_distance("\u{1F600}", ""), 2);
            assert_eq!(levenshtein_distance("\u{1F600}", "\u{1F601}"), 1);
        }
    }
}
