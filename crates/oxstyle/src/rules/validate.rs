//! Config-time checks of rule options.
//!
//! Rules listed in [`SPECS`] are checked strictly (primary shape, secondary keys and
//! values). Every other known rule gets the checks that hold for all of them: `false` is
//! never a valid primary option, and unrecognised secondary keys are reported as warnings.

use serde_json::Value;

use super::{RuleSetting, is_known_rule};
use crate::diagnostic::Issue;

#[derive(Clone, Copy)]
enum Primary {
    Unsigned,
    True,
    /// A string or an array of strings (plain names or `/regex/flags`), e.g. `at-rule-allowed-list`.
    Matchers,
    /// One of a fixed set of strings, e.g. `"number" | "percentage"`.
    OneOf(&'static [&'static str]),
    /// An object whose values are a string or an array of strings, e.g.
    /// `at-rule-property-required-list`.
    MapOfLists,
    /// A single string (a plain pattern or `/regex/flags`), e.g. `comment-pattern`
    Text,
    /// The `order/order` primary option.
    OrderOrder,
    /// The `order/properties-order` primary option.
    OrderProperties,
}

impl Primary {
    fn accepts(self, value: &Value) -> bool {
        match self {
            Self::Unsigned => value.as_u64().is_some(),
            Self::True => *value == Value::Bool(true),
            Self::Matchers => is_string_or_list(value),
            Self::OneOf(options) => value.as_str().is_some_and(|value| options.contains(&value)),
            Self::MapOfLists => value
                .as_object()
                .is_some_and(|map| map.values().all(is_string_or_list)),
            Self::Text => value.is_string(),
            Self::OrderOrder => crate::rules::order::is_valid_order_primary(value),
            Self::OrderProperties => crate::rules::order::is_valid_properties_order_primary(value),
        }
    }
}

struct Spec {
    name: &'static str,
    primary: Primary,
    secondary: &'static [&'static str],
}

/// Rules whose options are checked strictly. Must stay sorted by `name`.
static SPECS: &[Spec] = &[
    Spec {
        name: "alpha-value-notation",
        primary: Primary::OneOf(&["number", "percentage"]),
        secondary: &["exceptProperties"],
    },
    Spec {
        name: "annotation-no-unknown",
        primary: Primary::True,
        secondary: &["ignoreAnnotations"],
    },
    Spec {
        name: "at-charset-rule-no-invalid",
        primary: Primary::True,
        secondary: &[],
    },
    Spec {
        name: "at-rule-allowed-list",
        primary: Primary::Matchers,
        secondary: &[],
    },
    Spec {
        name: "at-rule-descriptor-no-unknown",
        primary: Primary::True,
        secondary: &[],
    },
    Spec {
        name: "at-rule-descriptor-value-no-unknown",
        primary: Primary::True,
        secondary: &[],
    },
    Spec {
        name: "at-rule-disallowed-list",
        primary: Primary::Matchers,
        secondary: &[],
    },
    Spec {
        name: "at-rule-empty-line-before",
        primary: Primary::OneOf(&["always", "never"]),
        secondary: &["except", "ignore", "ignoreAtRules"],
    },
    Spec {
        name: "at-rule-no-deprecated",
        primary: Primary::True,
        secondary: &["ignoreAtRules"],
    },
    Spec {
        name: "at-rule-no-unknown",
        primary: Primary::True,
        secondary: &["ignoreAtRules"],
    },
    Spec {
        name: "at-rule-no-vendor-prefix",
        primary: Primary::True,
        secondary: &["ignoreAtRules"],
    },
    Spec {
        name: "at-rule-prelude-no-invalid",
        primary: Primary::True,
        secondary: &["ignoreAtRules"],
    },
    Spec {
        name: "at-rule-property-required-list",
        primary: Primary::MapOfLists,
        secondary: &[],
    },
    Spec {
        name: "block-no-empty",
        primary: Primary::True,
        secondary: &["ignore"],
    },
    Spec {
        name: "block-no-redundant-nested-style-rules",
        primary: Primary::True,
        secondary: &[],
    },
    Spec {
        name: "color-function-alias-notation",
        primary: Primary::OneOf(&["with-alpha", "without-alpha"]),
        secondary: &[],
    },
    Spec {
        name: "color-function-notation",
        primary: Primary::OneOf(&["modern", "legacy"]),
        secondary: &["ignore"],
    },
    Spec {
        name: "color-hex-alpha",
        primary: Primary::OneOf(&["always", "never"]),
        secondary: &[],
    },
    Spec {
        name: "color-hex-length",
        primary: Primary::OneOf(&["short", "long"]),
        secondary: &[],
    },
    Spec {
        name: "color-named",
        primary: Primary::OneOf(&["never", "always-where-possible"]),
        secondary: &["ignore", "ignoreFunctions", "ignoreProperties"],
    },
    Spec {
        name: "color-no-hex",
        primary: Primary::True,
        secondary: &["ignoreFunctions"],
    },
    Spec {
        name: "color-no-invalid-hex",
        primary: Primary::True,
        secondary: &[],
    },
    Spec {
        name: "comment-empty-line-before",
        primary: Primary::OneOf(&["always", "never"]),
        secondary: &["except", "ignore", "ignoreComments"],
    },
    Spec {
        name: "comment-no-empty",
        primary: Primary::True,
        secondary: &[],
    },
    Spec {
        name: "comment-pattern",
        primary: Primary::Text,
        secondary: &[],
    },
    Spec {
        name: "comment-whitespace-inside",
        primary: Primary::OneOf(&["always", "never"]),
        secondary: &[],
    },
    Spec {
        name: "comment-word-disallowed-list",
        primary: Primary::Matchers,
        secondary: &[],
    },
    Spec {
        name: "length-zero-no-unit",
        primary: Primary::True,
        secondary: &["ignore", "ignoreFunctions", "ignorePreludeOfAtRules"],
    },
    Spec {
        name: "max-nesting-depth",
        primary: Primary::Unsigned,
        secondary: &[
            "ignore",
            "ignoreAtRules",
            "ignoreRules",
            "ignorePseudoClasses",
        ],
    },
    Spec {
        name: "number-max-precision",
        primary: Primary::Unsigned,
        secondary: &["ignoreProperties", "ignoreUnits", "insideFunctions"],
    },
    Spec {
        name: "order/custom-properties-alphabetical-order",
        primary: Primary::True,
        secondary: &[],
    },
    Spec {
        name: "order/order",
        primary: Primary::OrderOrder,
        secondary: &["unspecified"],
    },
    Spec {
        name: "order/properties-alphabetical-order",
        primary: Primary::True,
        secondary: &[],
    },
    Spec {
        name: "order/properties-order",
        primary: Primary::OrderProperties,
        secondary: &[
            "unspecified",
            "emptyLineBeforeUnspecified",
            "emptyLineMinimumPropertyThreshold",
        ],
    },
    Spec {
        name: "property-no-unknown",
        primary: Primary::True,
        secondary: &[
            "ignoreProperties",
            "checkPrefixed",
            "ignoreSelectors",
            "ignoreAtRules",
        ],
    },
    Spec {
        name: "selector-max-type",
        primary: Primary::Unsigned,
        secondary: &["ignore", "ignoreTypes"],
    },
    Spec {
        name: "unit-no-unknown",
        primary: Primary::True,
        secondary: &["ignoreUnits", "ignoreFunctions"],
    },
];

const UNIVERSAL_KEYS: &[&str] = &["severity", "message", "url", "reportDisables", "disableFix"];

/// Secondary option names used by rules without a [`Spec`]. An unlisted name is only a
/// warning, so an incomplete list cannot make a valid stylelint config fail to load.
fn is_known_secondary_key(key: &str) -> bool {
    matches!(
        key,
        "ignore"
            | "except"
            | "ignoreAtRules"
            | "ignoreRules"
            | "ignoreFunctions"
            | "ignoreProperties"
            | "ignoreUnits"
            | "ignoreValues"
            | "ignoreKeywords"
            | "ignorePseudoClasses"
            | "ignoreMediaFeatureNames"
            | "ignoreMediaFeatureNameValues"
            | "ignoreSelectors"
            | "ignoreTypes"
            | "ignoreAttributes"
            | "ignoreNamespaces"
            | "ignorePseudoElements"
            | "ignoreShorthands"
            | "ignoreLonghands"
            | "ignoreAnnotations"
            | "ignoreMediaTypes"
            | "ignoreFontFamilyNames"
            | "ignoreFontFamilies"
            | "ignoreComments"
            | "ignorePreludeOfAtRules"
            | "ignoreAfterCombinators"
            | "ignoreCustomProperties"
            | "ignoreContextFunctionalPseudoClasses"
            | "exceptProperties"
            | "splitList"
            | "disallowInList"
            | "checkPrefixed"
            | "camelCaseSvgKeywords"
            | "insideFunctions"
            | "resolveNestedSelectors"
            | "propertiesSyntax"
            | "typesSyntax"
    )
}

/// The text Stylelint reports for a rule configured with the primary option `false`.
///
/// `false` is never a way to switch a rule off: that is what `null` is for. This holds
/// for every rule, so the check does not depend on a rule's [`Spec`].
fn false_primary_message(name: &str) -> String {
    format!(
        "Invalid option value \"false\" for rule \"{name}\". \
         Are you trying to disable this rule? If so use \"null\" instead"
    )
}

/// `setting` is `None` when the rule is switched off; the name is still checked.
pub(crate) fn validate_setting(name: &str, setting: Option<&RuleSetting>, issues: &mut Vec<Issue>) {
    if !is_known_rule(name) {
        issues.push(Issue::error(
            format!("rules.{name}"),
            format!("Unknown rule {name}"),
        ));
        return;
    }
    let Some(setting) = setting else { return };
    let spec = SPECS
        .binary_search_by_key(&name, |spec| spec.name)
        .ok()
        .map(|index| &SPECS[index]);

    // `false` is reported once, with the dedicated text, instead of as a shape mismatch.
    if let Some(primary) = &setting.primary {
        if *primary == Value::Bool(false) {
            issues.push(Issue::error(
                format!("rules.{name}"),
                false_primary_message(name),
            ));
        } else if let Some(spec) = spec
            && !spec.primary.accepts(primary)
        {
            let message = if name.starts_with("order/") {
                let pretty = serde_json::to_string(primary).unwrap_or_default();
                format!("Invalid option \"{pretty}\" for rule \"{name}\"")
            } else {
                format!("Invalid primary option for rule {name}")
            };
            issues.push(Issue::error(format!("rules.{name}"), message));
        }
    }

    let Some(secondary) = &setting.secondary else {
        return;
    };
    for (key, value) in secondary {
        if UNIVERSAL_KEYS.contains(&key.as_str()) {
            continue;
        }
        let path = || format!("rules.{name}.{key}");
        match spec {
            Some(spec) if !spec.secondary.contains(&key.as_str()) => issues.push(Issue::error(
                path(),
                format!("Invalid secondary option {key:?} for rule {name}"),
            )),
            Some(_) if !valid_secondary_value(name, key, value) => issues.push(Issue::error(
                path(),
                format!("Invalid value for secondary option {key:?} of rule {name}"),
            )),
            None if !is_known_secondary_key(key) => issues.push(Issue::warning(
                path(),
                format!("Unknown secondary option {key:?} for rule {name}"),
            )),
            _ => {}
        }
    }
}

/// A string, or an array holding only strings (an empty array is valid).
fn is_string_or_list(value: &Value) -> bool {
    match value {
        Value::String(_) => true,
        Value::Array(values) => values.iter().all(Value::is_string),
        _ => false,
    }
}

fn valid_secondary_value(name: &str, key: &str, value: &Value) -> bool {
    match (name, key) {
        ("property-no-unknown", "checkPrefixed") => value.is_boolean(),
        ("number-max-precision", "insideFunctions") => value
            .as_object()
            .is_some_and(|values| values.values().all(|value| value.as_u64().is_some())),
        ("selector-max-type", "ignore") => string_list_has_only(
            value,
            &[
                "descendant",
                "child",
                "compounded",
                "next-sibling",
                "custom-elements",
            ],
        ),
        ("max-nesting-depth", "ignore") => {
            string_list_has_only(value, &["blockless-at-rules", "pseudo-classes"])
        }
        ("color-function-notation", "ignore") => string_list_has_only(value, &["with-var-inside"]),
        ("color-named", "ignore") => string_list_has_only(value, &["inside-function"]),
        ("comment-empty-line-before", "except") => string_list_has_only(value, &["first-nested"]),
        ("comment-empty-line-before", "ignore") => {
            string_list_has_only(value, &["stylelint-commands", "after-comment"])
        }
        ("block-no-empty", "ignore") => string_list_has_only(value, &["comments"]),
        ("order/order", "unspecified") => string_list_has_only(value, &["top", "bottom", "ignore"]),
        ("order/properties-order", "unspecified") => {
            string_list_has_only(value, &["top", "bottom", "ignore", "bottomAlphabetical"])
        }
        ("order/properties-order", "emptyLineBeforeUnspecified") => {
            string_list_has_only(value, &["always", "never", "threshold"])
        }
        ("order/properties-order", "emptyLineMinimumPropertyThreshold") => value.as_f64().is_some(),
        _ => is_string_or_list(value),
    }
}

fn string_list_has_only(value: &Value, allowed: &[&str]) -> bool {
    match value {
        Value::String(value) => allowed.contains(&value.as_str()),
        Value::Array(values) => values
            .iter()
            .all(|value| value.as_str().is_some_and(|value| allowed.contains(&value))),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::Level;
    use serde_json::json;

    /// Rules whose only option is the primary `true`.
    const TRUE_ONLY_RULES: &[&str] = &[
        "block-no-redundant-nested-style-rules",
        "at-charset-rule-no-invalid",
        "at-rule-descriptor-no-unknown",
        "at-rule-descriptor-value-no-unknown",
        "color-no-invalid-hex",
        "comment-no-empty",
    ];

    /// Rules whose primary is `true` and whose only secondary option is `ignoreAtRules`.
    const IGNORE_AT_RULES_RULES: &[&str] = &[
        "at-rule-no-deprecated",
        "at-rule-no-unknown",
        "at-rule-no-vendor-prefix",
        "at-rule-prelude-no-invalid",
    ];

    fn setting(primary: Value, secondary: Value) -> RuleSetting {
        RuleSetting::new(primary, secondary.as_object().cloned(), None)
    }

    fn run(name: &str, setting: &RuleSetting) -> Vec<Issue> {
        let mut issues = Vec::new();
        validate_setting(name, Some(setting), &mut issues);
        issues
    }

    #[test]
    fn specs_are_sorted() {
        assert!(SPECS.windows(2).all(|pair| pair[0].name < pair[1].name));
    }

    #[test]
    fn unknown_rule_is_an_error() {
        let issues = run("color-hex-lenght", &setting(json!(true), Value::Null));
        assert_eq!(issues.len(), 1);
        assert!(issues[0].message.contains("Unknown rule color-hex-lenght"));
        assert!(issues[0].is_error());
    }

    #[test]
    fn invalid_primary_for_specced_rule() {
        let issues = run("number-max-precision", &setting(json!("many"), Value::Null));
        assert!(
            issues
                .iter()
                .any(|i| i.message.contains("number-max-precision"))
        );
    }

    #[test]
    fn order_rules_validate_primary_options_like_stylelint_order() {
        let issues = run(
            "order/order",
            &setting(json!(["custom-property"]), Value::Null),
        );
        assert_eq!(issues.len(), 1);
        assert_eq!(
            issues[0].message,
            "Invalid option \"[\"custom-property\"]\" for rule \"order/order\""
        );

        let invalid_group = json!([{"noEmptyLineBetween": "true", "properties": []}]);
        let issues = run(
            "order/properties-order",
            &setting(invalid_group.clone(), Value::Null),
        );
        assert_eq!(issues.len(), 1);
        assert_eq!(
            issues[0].message,
            format!(
                "Invalid option \"{}\" for rule \"order/properties-order\"",
                serde_json::to_string(&invalid_group).unwrap()
            )
        );

        let valid_order = json!([
            "custom-properties",
            {"type": "at-rule", "name": "include", "parameter": "/media/", "hasBlock": true},
            {"type": "rule", "selector": "/^&/", "name": "Nested"},
            "declarations"
        ]);
        assert!(run("order/order", &setting(valid_order, Value::Null)).is_empty());
        let valid_properties = json!([
            "height",
            {"emptyLineBefore": "always", "groupName": "font", "properties": ["font-size"]}
        ]);
        assert!(
            run(
                "order/properties-order",
                &setting(valid_properties, Value::Null)
            )
            .is_empty()
        );
    }

    #[test]
    fn unknown_secondary_is_an_error_for_specced_rules() {
        let issues = run(
            "property-no-unknown",
            &setting(json!(true), json!({"typo": true})),
        );
        assert_eq!(issues.len(), 1);
        assert!(issues[0].is_error());
        assert!(issues[0].path.ends_with("typo"));
    }

    #[test]
    fn unknown_secondary_is_only_a_warning_elsewhere() {
        let issues = run(
            "selector-class-pattern",
            &setting(json!("^a$"), json!({"nonsense": 1})),
        );
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].level, Level::Warning);
    }

    #[test]
    fn nested_selector_option_is_accepted() {
        let issues = run(
            "selector-class-pattern",
            &setting(json!("^a$"), json!({"resolveNestedSelectors": true})),
        );
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn universal_options_are_not_checked_here() {
        let issues = run(
            "block-no-empty",
            &setting(
                json!(true),
                json!({"severity": "warning", "reportDisables": true}),
            ),
        );
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn false_primary_is_an_error_for_every_rule() {
        // `block-no-empty` has a spec; `selector-class-pattern` does not. Both must
        // report `false` exactly once, with the text that points at `null`.
        for name in ["block-no-empty", "selector-class-pattern"] {
            let issues = run(name, &setting(json!(false), Value::Null));
            assert_eq!(issues.len(), 1, "{name}: {issues:?}");
            assert!(issues[0].is_error(), "{name}");
            assert_eq!(issues[0].path, format!("rules.{name}"));
            assert_eq!(
                issues[0].message,
                format!(
                    "Invalid option value \"false\" for rule \"{name}\". \
                     Are you trying to disable this rule? If so use \"null\" instead"
                )
            );
        }
    }

    #[test]
    fn false_primary_does_not_hide_secondary_problems() {
        let issues = run(
            "block-no-empty",
            &setting(json!(false), json!({"typo": true})),
        );
        assert_eq!(issues.len(), 2, "{issues:?}");
        assert!(issues.iter().all(Issue::is_error));
    }

    #[test]
    fn a_rule_that_is_off_is_not_checked_for_false() {
        let mut issues = Vec::new();
        validate_setting("block-no-empty", None, &mut issues);
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn special_primary_options_are_recognized() {
        let issues = run(
            "color-function-alias-notation",
            &setting(json!("with-alpha"), Value::Null),
        );
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn alpha_value_notation_primary_is_number_or_percentage() {
        for primary in ["number", "percentage"] {
            let issues = run(
                "alpha-value-notation",
                &setting(json!(primary), Value::Null),
            );
            assert!(issues.is_empty(), "{primary}: {issues:?}");
        }
        for primary in [json!("invalid"), json!("Number"), json!(true), json!(1)] {
            let issues = run(
                "alpha-value-notation",
                &setting(primary.clone(), Value::Null),
            );
            assert_eq!(issues.len(), 1, "{primary}: {issues:?}");
            assert!(issues[0].is_error());
            assert!(issues[0].message.contains("alpha-value-notation"));
        }
    }

    #[test]
    fn alpha_value_notation_except_properties_takes_strings() {
        for value in [json!("opacity"), json!(["opacity", "/^fill-/"])] {
            let secondary = json!({ "exceptProperties": value });
            let issues = run("alpha-value-notation", &setting(json!("number"), secondary));
            assert!(issues.is_empty(), "{issues:?}");
        }
        for value in [json!(1), json!([1]), json!({"a": 1}), json!(true)] {
            let secondary = json!({ "exceptProperties": value });
            let issues = run("alpha-value-notation", &setting(json!("number"), secondary));
            assert_eq!(issues.len(), 1, "{value}: {issues:?}");
            assert!(issues[0].is_error());
            assert!(issues[0].path.ends_with("exceptProperties"));
        }
    }

    #[test]
    fn alpha_value_notation_rejects_unknown_secondary_options() {
        let secondary = json!({ "ignoreAnnotations": ["x"] });
        let issues = run("alpha-value-notation", &setting(json!("number"), secondary));
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].is_error());
        assert!(issues[0].path.ends_with("ignoreAnnotations"));
    }

    #[test]
    fn annotation_no_unknown_primary_is_true() {
        let issues = run("annotation-no-unknown", &setting(json!(true), Value::Null));
        assert!(issues.is_empty(), "{issues:?}");
        for primary in [json!("on"), json!(1), json!(false), json!(["x"])] {
            let issues = run(
                "annotation-no-unknown",
                &setting(primary.clone(), Value::Null),
            );
            assert_eq!(issues.len(), 1, "{primary}: {issues:?}");
            assert!(issues[0].is_error());
        }
    }

    #[test]
    fn annotation_no_unknown_ignore_annotations_takes_strings() {
        for value in [json!("--bar"), json!(["/^--foo-/", "--bar"])] {
            let secondary = json!({ "ignoreAnnotations": value });
            let issues = run("annotation-no-unknown", &setting(json!(true), secondary));
            assert!(issues.is_empty(), "{issues:?}");
        }
        for value in [json!(1), json!([1]), json!(true), json!({"a": "b"})] {
            let secondary = json!({ "ignoreAnnotations": value });
            let issues = run("annotation-no-unknown", &setting(json!(true), secondary));
            assert_eq!(issues.len(), 1, "{value}: {issues:?}");
            assert!(issues[0].path.ends_with("ignoreAnnotations"));
        }
    }

    #[test]
    fn annotation_no_unknown_rejects_unknown_secondary_options() {
        let secondary = json!({ "exceptProperties": ["x"] });
        let issues = run("annotation-no-unknown", &setting(json!(true), secondary));
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].path.ends_with("exceptProperties"));
    }

    #[test]
    fn true_only_rules_accept_only_true() {
        for &name in TRUE_ONLY_RULES {
            let issues = run(name, &setting(json!(true), Value::Null));
            assert!(issues.is_empty(), "{name}: {issues:?}");
            for primary in [json!("on"), json!(1), json!(false), json!(["x"]), json!({})] {
                let issues = run(name, &setting(primary.clone(), Value::Null));
                assert_eq!(issues.len(), 1, "{name} {primary}: {issues:?}");
                assert!(issues[0].is_error());
                assert!(issues[0].message.contains(name));
            }
        }
    }

    #[test]
    fn true_only_rules_have_no_secondary_options() {
        for &name in TRUE_ONLY_RULES {
            let issues = run(name, &setting(json!(true), json!({"ignore": ["x"]})));
            assert_eq!(issues.len(), 1, "{name}: {issues:?}");
            assert!(issues[0].is_error());
            assert!(issues[0].path.ends_with("ignore"));
        }
    }

    #[test]
    fn at_rule_allowed_list_primary_is_a_string_or_a_list_of_strings() {
        for primary in [
            json!("media"),
            json!("/^-webkit-/i"),
            json!(["extend", "/^(-webkit-|-moz-)?keyframes$/i"]),
            json!([]),
        ] {
            let issues = run(
                "at-rule-allowed-list",
                &setting(primary.clone(), Value::Null),
            );
            assert!(issues.is_empty(), "{primary}: {issues:?}");
        }
        for primary in [
            json!(true),
            json!(5),
            json!({"a": 1}),
            json!(["a", 1]),
            json!([["a"]]),
        ] {
            let issues = run(
                "at-rule-allowed-list",
                &setting(primary.clone(), Value::Null),
            );
            assert_eq!(issues.len(), 1, "{primary}: {issues:?}");
            assert!(issues[0].is_error());
        }
    }

    #[test]
    fn at_rule_allowed_list_has_no_secondary_options() {
        let issues = run(
            "at-rule-allowed-list",
            &setting(json!(["media"]), json!({"except": ["x"]})),
        );
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].path.ends_with("except"));
    }

    #[test]
    fn at_rule_disallowed_list_shares_the_primary_shape_of_the_allowed_list() {
        for primary in [json!("media"), json!(["extend", "/^-moz-/i"]), json!([])] {
            let issues = run(
                "at-rule-disallowed-list",
                &setting(primary.clone(), Value::Null),
            );
            assert!(issues.is_empty(), "{primary}: {issues:?}");
        }
        for primary in [json!(true), json!(5), json!({"a": 1}), json!(["a", 1])] {
            let issues = run(
                "at-rule-disallowed-list",
                &setting(primary.clone(), Value::Null),
            );
            assert_eq!(issues.len(), 1, "{primary}: {issues:?}");
            assert!(issues[0].is_error());
        }
        let issues = run(
            "at-rule-disallowed-list",
            &setting(json!(["media"]), json!({"ignore": ["x"]})),
        );
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].path.ends_with("ignore"));
    }

    #[test]
    fn ignore_at_rules_rules_take_true_and_string_matchers() {
        for &name in IGNORE_AT_RULES_RULES {
            let issues = run(name, &setting(json!(true), Value::Null));
            assert!(issues.is_empty(), "{name}: {issues:?}");
            for value in [json!("view"), json!(["a", "/^b-/i"]), json!([])] {
                let secondary = json!({ "ignoreAtRules": value });
                let issues = run(name, &setting(json!(true), secondary));
                assert!(issues.is_empty(), "{name} {value}: {issues:?}");
            }
            for value in [json!(1), json!([1]), json!(true), json!({"a": "b"})] {
                let secondary = json!({ "ignoreAtRules": value });
                let issues = run(name, &setting(json!(true), secondary));
                assert_eq!(issues.len(), 1, "{name} {value}: {issues:?}");
                assert!(issues[0].path.ends_with("ignoreAtRules"));
            }
            for primary in [json!(false), json!("on"), json!(1), json!(["x"])] {
                let issues = run(name, &setting(primary.clone(), Value::Null));
                assert_eq!(issues.len(), 1, "{name} {primary}: {issues:?}");
                assert!(issues[0].is_error());
            }
            let issues = run(name, &setting(json!(true), json!({"ignore": ["x"]})));
            assert_eq!(issues.len(), 1, "{name}: {issues:?}");
            assert!(issues[0].path.ends_with("ignore"));
        }
    }

    #[test]
    fn at_rule_empty_line_before_primary_is_always_or_never() {
        for primary in ["always", "never"] {
            let issues = run(
                "at-rule-empty-line-before",
                &setting(json!(primary), Value::Null),
            );
            assert!(issues.is_empty(), "{primary}: {issues:?}");
        }
        for primary in [json!("Always"), json!(true), json!(1), json!(["always"])] {
            let issues = run(
                "at-rule-empty-line-before",
                &setting(primary.clone(), Value::Null),
            );
            assert_eq!(issues.len(), 1, "{primary}: {issues:?}");
            assert!(issues[0].is_error());
        }
        let secondary = json!({
            "except": ["blockless-after-same-name-blockless", "first-nested"],
            "ignore": ["after-comment"],
            "ignoreAtRules": ["import", "/^my-/"]
        });
        let issues = run(
            "at-rule-empty-line-before",
            &setting(json!("always"), secondary),
        );
        assert!(issues.is_empty(), "{issues:?}");
        let issues = run(
            "at-rule-empty-line-before",
            &setting(json!("always"), json!({"ignoreProperties": ["x"]})),
        );
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].path.ends_with("ignoreProperties"));
    }

    #[test]
    fn block_no_empty_takes_true_and_ignore_comments() {
        let issues = run("block-no-empty", &setting(json!(true), Value::Null));
        assert!(issues.is_empty(), "{issues:?}");
        for value in [json!("comments"), json!(["comments"])] {
            let secondary = json!({ "ignore": value });
            let issues = run("block-no-empty", &setting(json!(true), secondary));
            assert!(issues.is_empty(), "{value}: {issues:?}");
        }
        for value in [json!("other"), json!(["comments", "other"]), json!(1)] {
            let secondary = json!({ "ignore": value });
            let issues = run("block-no-empty", &setting(json!(true), secondary));
            assert_eq!(issues.len(), 1, "{value}: {issues:?}");
            assert!(issues[0].path.ends_with("ignore"));
        }
        let issues = run(
            "block-no-empty",
            &setting(json!(true), json!({"ignoreAtRules": ["x"]})),
        );
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].path.ends_with("ignoreAtRules"));
        for primary in [json!(false), json!("on"), json!(1)] {
            let issues = run("block-no-empty", &setting(primary.clone(), Value::Null));
            assert_eq!(issues.len(), 1, "{primary}: {issues:?}");
            assert!(issues[0].is_error());
        }
    }

    #[test]
    fn at_rule_property_required_list_primary_maps_names_to_strings_or_lists() {
        for primary in [
            json!({"page": "margin"}),
            json!({"font-face": ["font-display", "font-family"], "page": "margin"}),
            json!({"page": []}),
            json!({}),
        ] {
            let issues = run(
                "at-rule-property-required-list",
                &setting(primary.clone(), Value::Null),
            );
            assert!(issues.is_empty(), "{primary}: {issues:?}");
        }
        for primary in [
            json!(true),
            json!("page"),
            json!(["page"]),
            json!({"page": 1}),
            json!({"page": ["margin", 1]}),
            json!({"page": {"margin": true}}),
        ] {
            let issues = run(
                "at-rule-property-required-list",
                &setting(primary.clone(), Value::Null),
            );
            assert_eq!(issues.len(), 1, "{primary}: {issues:?}");
            assert!(issues[0].is_error());
            assert!(issues[0].message.contains("at-rule-property-required-list"));
        }
    }

    #[test]
    fn at_rule_property_required_list_has_no_secondary_options() {
        let issues = run(
            "at-rule-property-required-list",
            &setting(json!({"page": "margin"}), json!({"ignore": ["x"]})),
        );
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].path.ends_with("ignore"));
    }
}
