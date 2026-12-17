//! Option validation: everything between a raw `rules` entry of a config and the
//! messages put into `invalidOptionWarnings`.
//!
//! * [`OptionError`] and [`OptionErrorKind`] carry the exact validation messages.
//! * [`normalize`] splits a rule setting into its primary and secondary options.
//! * [`object_with_props`] and [`object_with_array_props`] validate objects whose
//!   values share a validator.
//! * [`validate_options`] checks an option description against the configured value.
//!
//! A rule describes every option it takes with a [`Possible`] set of values and hands
//! over the value it was configured with.

use std::fmt;

use serde_json::Value;

use super::value::{entries, stringify};

/// Options every rule accepts; validation does not check them.
const IGNORED_OPTIONS: [&str; 5] = ["severity", "message", "url", "reportDisables", "disableFix"];

/// Rule names for which `false` is a legitimate primary option.
const REPORT_OPTIONS: [&str; 4] = [
    "reportDescriptionlessDisables",
    "reportInvalidScopeDisables",
    "reportNeedlessDisables",
    "reportUnscopedDisables",
];

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// What is wrong with a rule's options.
///
/// One variant per validation message. The rule name is kept
/// separately in [`OptionError`] so every message ends the same way.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum OptionErrorKind {
    /// The primary option is `false`. Stylelint rejects it and points at `null`.
    FalsePrimary,
    /// The rule was enabled without a primary option it requires.
    MissingPrimary,
    /// The primary option is present but the rule takes none.
    UnexpectedValue(Value),
    /// A primary or secondary option has the wrong shape.
    InvalidOption(Value),
    /// A primary option value is outside the accepted set.
    InvalidValue(Value),
    /// A secondary option should have been an object.
    NotAnObject(Value),
    /// A secondary option object has a key the rule does not know.
    InvalidOptionName(String),
    /// A known secondary option holds a value of the wrong type.
    InvalidOptionValue {
        /// The secondary option name.
        option: String,
        /// The rejected value.
        value: Value,
    },
    /// An optional option was given, but the rule declares no possible values.
    NoPossibleValues,
}

/// A single invalid-option problem for one rule.
///
/// Rendered by [`fmt::Display`] exactly as Stylelint words it. These end up in
/// `invalidOptionWarnings`, not in `warnings`, so there is no ` (rule)` suffix.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OptionError {
    rule: String,
    kind: OptionErrorKind,
}

impl OptionError {
    /// Creates an error for `rule`.
    #[must_use]
    pub(crate) fn new(rule: impl Into<String>, kind: OptionErrorKind) -> Self {
        Self {
            rule: rule.into(),
            kind,
        }
    }

    /// The rule the options belong to.
    #[must_use]
    pub(crate) fn rule(&self) -> &str {
        &self.rule
    }

    /// What is wrong.
    #[must_use]
    pub(crate) fn kind(&self) -> &OptionErrorKind {
        &self.kind
    }
}

/// Quotes a value the way validation messages do: strings as-is, anything
/// else as compact JSON, both wrapped in double quotes.
fn quoted(value: &Value) -> String {
    match value {
        Value::String(text) => format!("\"{text}\""),
        other => format!("\"{}\"", stringify(other)),
    }
}

impl fmt::Display for OptionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rule = &self.rule;
        match &self.kind {
            OptionErrorKind::FalsePrimary => write!(
                f,
                "Invalid option value \"false\" for rule \"{rule}\". \
                 Are you trying to disable this rule? If so use \"null\" instead"
            ),
            OptionErrorKind::MissingPrimary => {
                write!(f, "Expected option value for rule \"{rule}\"")
            }
            OptionErrorKind::UnexpectedValue(value) => {
                write!(
                    f,
                    "Unexpected option value {} for rule \"{rule}\"",
                    quoted(value)
                )
            }
            OptionErrorKind::InvalidOption(value) => {
                write!(f, "Invalid option {} for rule \"{rule}\"", quoted(value))
            }
            OptionErrorKind::InvalidValue(value) => {
                write!(
                    f,
                    "Invalid option value {} for rule \"{rule}\"",
                    quoted(value)
                )
            }
            OptionErrorKind::NotAnObject(value) => write!(
                f,
                "Invalid option value {} for rule \"{rule}\": should be an object",
                quoted(value)
            ),
            OptionErrorKind::InvalidOptionName(name) => {
                write!(f, "Invalid option name \"{name}\" for rule \"{rule}\"")
            }
            OptionErrorKind::InvalidOptionValue { option, value } => write!(
                f,
                "Invalid value {} for option \"{option}\" of rule \"{rule}\"",
                quoted(value)
            ),
            OptionErrorKind::NoPossibleValues => write!(
                f,
                "Incorrect configuration for rule \"{rule}\". \
                 Rule should have \"possible\" values for options validation"
            ),
        }
    }
}

impl std::error::Error for OptionError {}

// ---------------------------------------------------------------------------
// Normalization
// ---------------------------------------------------------------------------

/// A rule setting after normalization.
///
/// `primary` is `None` for an empty array (`[]`): the rule is on but nothing was
/// given. The caller turns that into [`OptionErrorKind::MissingPrimary`] when the
/// rule requires a value.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Normalized {
    /// The primary option as written.
    pub(crate) primary: Option<Value>,
    /// The secondary options object, when one was given.
    pub(crate) secondary: Option<Value>,
}

impl Normalized {
    fn new(primary: Option<Value>, secondary: Option<Value>) -> Self {
        Self { primary, secondary }
    }
}

/// What a rule's primary option looks like: Stylelint's `primaryOptionArray`.
///
/// When the primary option is itself an array, `[["a", "b"]]` and `["a", "b"]` must be
/// told apart from `[primary, secondary]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrimaryKind {
    /// The primary option is a single value; an array is always `[primary, secondary]`.
    Single,
    /// The primary option is itself an array.
    List,
}

/// Normalizes the raw value of one `rules` entry.
///
/// Returns `None` when the rule is off: the value is `null`, or an array whose
/// first element is `null`.
///
/// Stylelint's rules, in order:
/// 1. `null` is off.
/// 2. A non-array value is the primary option.
/// 3. An array starting with `null` is off.
/// 4. For [`PrimaryKind::Single`] the array is `[primary, secondary]`, extra
///    items are ignored.
/// 5. For [`PrimaryKind::List`] the array is kept as `[primary, secondary]` when it has
///    exactly one element that is an array, or exactly two elements where the first is
///    not an object and the second is. Otherwise the whole array is the primary option.
#[must_use]
pub(crate) fn normalize(raw: Value, primary: PrimaryKind) -> Option<Normalized> {
    let items = match raw {
        Value::Null => return None,
        Value::Array(items) => items,
        other => return Some(Normalized::new(Some(other), None)),
    };
    if matches!(items.first(), Some(Value::Null)) {
        return None;
    }
    if primary == PrimaryKind::Single {
        return Some(split(items));
    }
    let keep_as_pair = match items.as_slice() {
        [Value::Array(_)] => true,
        [first, Value::Object(_)] => !first.is_object(),
        _ => false,
    };
    if keep_as_pair {
        Some(split(items))
    } else {
        Some(Normalized::new(Some(Value::Array(items)), None))
    }
}

/// Reads `[primary, secondary, ...]`; anything after the second item is ignored.
fn split(items: Vec<Value>) -> Normalized {
    let mut items = items.into_iter();
    let primary = items.next();
    let secondary = items.next();
    Normalized::new(primary, secondary)
}

// ---------------------------------------------------------------------------
// Object validators
// ---------------------------------------------------------------------------
//
// Stylelint builds a validator closure from other validators; here the validators are
// plain `fn(&Value) -> bool` pointers, so a rule can pass them as `Possibility::Check`
// through a one-line wrapper function.

/// Returns `true` when `value` is a plain object and `validator` accepts every property
/// value.
#[must_use]
pub(crate) fn object_with_props(value: &Value, validator: fn(&Value) -> bool) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    object.values().all(validator)
}

/// Returns `true` when `value` is a plain object and every property value, or every
/// element of a property value that is an array, is accepted by at least one of
/// `validators`.
///
/// Like `Array.prototype.flat()`, only one level of arrays is opened.
#[must_use]
pub(crate) fn object_with_array_props(value: &Value, validators: &[fn(&Value) -> bool]) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    object
        .values()
        .flat_map(flat)
        .all(|item| validators.iter().any(|validate| validate(item)))
}

/// Flattens one array level: an array contributes its items, anything else itself.
fn flat(value: &Value) -> &[Value] {
    match value {
        Value::Array(items) => items.as_slice(),
        other => std::slice::from_ref(other),
    }
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

/// One accepted value: a literal compared with `===`, or a predicate.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Possibility<'a> {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A number.
    Number(f64),
    /// A string.
    Str(&'a str),
    /// A function that returns `true` for an accepted value.
    Check(fn(&Value) -> bool),
}

impl Possibility<'_> {
    fn accepts(self, actual: &Value) -> bool {
        match self {
            Self::Check(check) => check(actual),
            Self::Null => actual.is_null(),
            Self::Bool(expected) => actual.as_bool() == Some(expected),
            Self::Number(expected) => actual.as_f64() == Some(expected),
            Self::Str(expected) => actual.as_str() == Some(expected),
        }
    }
}

/// The `possible` field of an option description.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Possible<'a> {
    /// `undefined` or `null`: the option takes no values.
    Nothing,
    /// A function that decides on the whole option value.
    Check(fn(&Value) -> bool),
    /// An array of accepted values.
    List(&'a [Possibility<'a>]),
    /// An object of secondary options, each with its accepted values.
    Object(&'a [(&'a str, &'a [Possibility<'a>])]),
}

impl Possible<'_> {
    /// Whether this description accepts no value at all.
    fn is_nothing(self) -> bool {
        match self {
            Self::Nothing => true,
            Self::Check(_) => false,
            Self::List(list) => list.is_empty(),
            Self::Object(entries) => entries.is_empty(),
        }
    }
}

/// One `{ possible, actual, optional }` description.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OptionDescription<'a> {
    /// What the rule accepts.
    pub(crate) possible: Possible<'a>,
    /// What the config holds; `None` is `undefined`.
    pub(crate) actual: Option<&'a Value>,
    /// Whether the option may be left out.
    pub(crate) optional: bool,
}

/// Whether [`validate_options`] checks anything: the `validate` option of Stylelint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Validation {
    /// Check every description.
    Run,
    /// `validate: false`: check nothing.
    Skip,
}

/// `validateOptions(result, ruleName, ...optionDescriptions)`.
///
/// Returns the messages in the order Stylelint warns; an empty list means the
/// options are valid. With [`Validation::Skip`] nothing is checked.
#[must_use]
pub(crate) fn validate_options(
    validation: Validation,
    rule: &str,
    descriptions: &[OptionDescription<'_>],
) -> Vec<OptionError> {
    let mut errors = Vec::new();
    if validation == Validation::Run {
        for description in descriptions {
            validate(*description, rule, &mut errors);
        }
    }
    errors
}

fn validate(description: OptionDescription<'_>, rule: &str, errors: &mut Vec<OptionError>) {
    let OptionDescription {
        possible,
        actual,
        optional,
    } = description;
    let mut complain = |kind: OptionErrorKind| errors.push(OptionError::new(rule, kind));

    if matches!(actual, Some(Value::Bool(false))) && !REPORT_OPTIONS.contains(&rule) {
        complain(OptionErrorKind::FalsePrimary);
        return;
    }

    // `null` means to turn off a rule.
    match actual {
        Some(Value::Null) => return,
        Some(Value::Array(items)) if matches!(items.as_slice(), [Value::Null]) => return,
        _ => {}
    }

    let nothing = possible.is_nothing();

    if nothing && matches!(actual, Some(Value::Bool(true))) {
        return;
    }

    let Some(actual) = actual else {
        if !(nothing || optional) {
            complain(OptionErrorKind::MissingPrimary);
        }
        return;
    };

    if nothing {
        complain(if optional {
            OptionErrorKind::NoPossibleValues
        } else {
            OptionErrorKind::UnexpectedValue(actual.clone())
        });
        return;
    }

    match possible {
        // Handled by the `nothing` check above.
        Possible::Nothing => {}
        Possible::Check(check) => {
            if !check(actual) {
                complain(OptionErrorKind::InvalidOption(actual.clone()));
            }
        }
        Possible::List(list) => {
            for value in flat(actual) {
                if !is_valid(list, value) {
                    complain(OptionErrorKind::InvalidValue(value.clone()));
                }
            }
        }
        Possible::Object(schema) => {
            let Value::Object(map) = actual else {
                complain(OptionErrorKind::NotAnObject(actual.clone()));
                return;
            };
            for (name, option_value) in entries(map) {
                if IGNORED_OPTIONS.contains(&name.as_str()) {
                    continue;
                }
                let Some((_, accepted)) = schema.iter().find(|(key, _)| *key == name.as_str())
                else {
                    complain(OptionErrorKind::InvalidOptionName(name.clone()));
                    continue;
                };
                for value in flat(option_value) {
                    if !is_valid(accepted, value) {
                        complain(OptionErrorKind::InvalidOptionValue {
                            option: name.clone(),
                            value: value.clone(),
                        });
                    }
                }
            }
        }
    }
}

fn is_valid(possibilities: &[Possibility<'_>], actual: &Value) -> bool {
    possibilities
        .iter()
        .any(|possibility| possibility.accepts(actual))
}

#[cfg(test)]
mod tests {
    mod errors {
        use serde_json::{Value, json};

        use super::super::{OptionError, OptionErrorKind};

        fn text(kind: OptionErrorKind) -> String {
            OptionError::new("block-no-empty", kind).to_string()
        }

        #[test]
        fn false_primary_points_at_null() {
            assert_eq!(
                text(OptionErrorKind::FalsePrimary),
                "Invalid option value \"false\" for rule \"block-no-empty\". \
                 Are you trying to disable this rule? If so use \"null\" instead"
            );
        }

        #[test]
        fn every_kind_has_its_stylelint_text() {
            assert_eq!(
                text(OptionErrorKind::MissingPrimary),
                "Expected option value for rule \"block-no-empty\""
            );
            assert_eq!(
                text(OptionErrorKind::UnexpectedValue(json!("x"))),
                "Unexpected option value \"x\" for rule \"block-no-empty\""
            );
            assert_eq!(
                text(OptionErrorKind::InvalidOption(json!("x"))),
                "Invalid option \"x\" for rule \"block-no-empty\""
            );
            assert_eq!(
                text(OptionErrorKind::InvalidValue(json!("x"))),
                "Invalid option value \"x\" for rule \"block-no-empty\""
            );
            assert_eq!(
                text(OptionErrorKind::NotAnObject(json!(5))),
                "Invalid option value \"5\" for rule \"block-no-empty\": should be an object"
            );
            assert_eq!(
                text(OptionErrorKind::InvalidOptionName("typo".into())),
                "Invalid option name \"typo\" for rule \"block-no-empty\""
            );
            assert_eq!(
                text(OptionErrorKind::InvalidOptionValue {
                    option: "except".into(),
                    value: json!(["a"]),
                }),
                "Invalid value \"[\"a\"]\" for option \"except\" of rule \"block-no-empty\""
            );
        }

        #[test]
        fn non_string_values_are_quoted_json() {
            assert_eq!(
                text(OptionErrorKind::InvalidValue(json!({"a": 1}))),
                "Invalid option value \"{\"a\":1}\" for rule \"block-no-empty\""
            );
        }

        #[test]
        fn object_keys_keep_the_order_of_the_config() {
            assert_eq!(
                text(OptionErrorKind::InvalidValue(json!({"foo": 1, "bar": 2}))),
                "Invalid option value \"{\"foo\":1,\"bar\":2}\" for rule \"block-no-empty\""
            );
        }

        #[test]
        fn numbers_in_config_text_are_parsed_exactly() {
            let text = "123456789012345680000";
            let value: Value = serde_json::from_str(text).unwrap();
            let exact: f64 = text.parse().unwrap();
            assert_eq!(value.as_f64().map(f64::to_bits), Some(exact.to_bits()));
        }

        #[test]
        fn numbers_and_integer_keys_print_as_javascript_does() {
            let value: Value = serde_json::from_str(r#"{"b": 1.0, "1": 2}"#).unwrap();
            assert_eq!(
                text(OptionErrorKind::InvalidValue(value)),
                "Invalid option value \"{\"1\":2,\"b\":1}\" for rule \"block-no-empty\""
            );
        }
    }

    mod normalization {
        use serde_json::{Value, json};

        use super::super::PrimaryKind::{List, Single};
        use super::super::{Normalized, normalize};

        fn one(primary: Value) -> Option<Normalized> {
            Some(Normalized::new(Some(primary), None))
        }

        fn pair(primary: Value, secondary: Value) -> Option<Normalized> {
            Some(Normalized::new(Some(primary), Some(secondary)))
        }

        #[test]
        fn null_is_off() {
            assert_eq!(normalize(json!(null), Single), None);
            assert_eq!(normalize(json!(null), List), None);
        }

        #[test]
        fn an_array_starting_with_null_is_off() {
            assert_eq!(normalize(json!([null]), Single), None);
            assert_eq!(
                normalize(json!([null, {"severity": "warning"}]), Single),
                None
            );
            assert_eq!(normalize(json!([null]), List), None);
        }

        #[test]
        fn a_scalar_is_the_primary_option() {
            assert_eq!(normalize(json!(true), Single), one(json!(true)));
            assert_eq!(normalize(json!("always"), Single), one(json!("always")));
            assert_eq!(normalize(json!(2), Single), one(json!(2)));
            // `false` is kept: rejecting it is the validator's job, not normalization's.
            assert_eq!(normalize(json!(false), Single), one(json!(false)));
        }

        #[test]
        fn a_scalar_is_the_primary_option_even_for_list_rules() {
            assert_eq!(normalize(json!("a"), List), one(json!("a")));
        }

        #[test]
        fn a_plain_array_is_primary_and_secondary() {
            assert_eq!(normalize(json!([true]), Single), one(json!(true)));
            assert_eq!(
                normalize(json!(["always", {"except": ["x"]}]), Single),
                pair(json!("always"), json!({"except": ["x"]}))
            );
        }

        #[test]
        fn a_plain_array_ignores_items_past_the_second() {
            assert_eq!(
                normalize(json!([1, {"a": 1}, "tail"]), Single),
                pair(json!(1), json!({"a": 1}))
            );
        }

        #[test]
        fn an_empty_array_has_no_primary() {
            assert_eq!(
                normalize(json!([]), Single),
                Some(Normalized::new(None, None))
            );
        }

        #[test]
        fn a_list_rule_keeps_a_single_nested_array() {
            assert_eq!(normalize(json!([["a", "b"]]), List), one(json!(["a", "b"])));
        }

        #[test]
        fn a_list_rule_keeps_primary_and_secondary_when_the_second_is_an_object() {
            assert_eq!(
                normalize(json!(["a", {"severity": "warning"}]), List),
                pair(json!("a"), json!({"severity": "warning"}))
            );
            assert_eq!(
                normalize(json!([["a"], {"severity": "warning"}]), List),
                pair(json!(["a"]), json!({"severity": "warning"}))
            );
        }

        #[test]
        fn a_list_rule_wraps_everything_else_as_the_primary() {
            assert_eq!(normalize(json!(["a", "b"]), List), one(json!(["a", "b"])));
            assert_eq!(normalize(json!(["a"]), List), one(json!(["a"])));
            assert_eq!(normalize(json!([]), List), one(json!([])));
            // The first element is an object, so this is not `[primary, secondary]`.
            assert_eq!(
                normalize(json!([{"a": 1}, {"b": 2}]), List),
                one(json!([{"a": 1}, {"b": 2}]))
            );
            assert_eq!(
                normalize(json!(["a", "b", {"c": 1}]), List),
                one(json!(["a", "b", {"c": 1}]))
            );
        }

        fn warning() -> Value {
            json!({"severity": "warning"})
        }

        /// Cases for a rule whose primary option is not an array.
        #[test]
        fn stylelint_cases_for_a_rule_without_a_primary_option_array() {
            assert_eq!(normalize(json!(null), Single), None);
            assert_eq!(normalize(json!([null]), Single), None);
            assert_eq!(normalize(json!(2), Single), one(json!(2)));
            assert_eq!(normalize(json!([2]), Single), one(json!(2)));
            assert_eq!(
                normalize(json!([2, warning()]), Single),
                pair(json!(2), warning())
            );
            assert_eq!(normalize(json!("always"), Single), one(json!("always")));
            assert_eq!(normalize(json!(["always"]), Single), one(json!("always")));
            assert_eq!(
                normalize(json!(["always", warning()]), Single),
                pair(json!("always"), warning())
            );
            assert_eq!(normalize(json!(true), Single), one(json!(true)));
            assert_eq!(normalize(json!([false]), Single), one(json!(false)));
            assert_eq!(
                normalize(json!([true, warning()]), Single),
                pair(json!(true), warning())
            );
        }

        /// Cases for a rule whose primary option can be an array. The cases without an
        /// array primary option run through the default normalization path.
        #[test]
        fn stylelint_cases_for_a_rule_that_can_take_an_array() {
            assert_eq!(normalize(json!(null), Single), None);
            assert_eq!(normalize(json!([null]), Single), None);
            assert_eq!(
                normalize(json!(["calc", "rgba"]), List),
                one(json!(["calc", "rgba"]))
            );
            assert_eq!(
                normalize(json!([["calc", "rgba"]]), List),
                one(json!(["calc", "rgba"]))
            );
            assert_eq!(
                normalize(json!([["calc", "rgba"], warning()]), List),
                pair(json!(["calc", "rgba"]), warning())
            );
            assert_eq!(
                normalize(json!(["alphabetical", warning()]), Single),
                pair(json!("alphabetical"), warning())
            );
            assert_eq!(
                normalize(json!([{"foo": 1}, {"foo": 2}]), List),
                one(json!([{"foo": 1}, {"foo": 2}]))
            );
            assert_eq!(
                normalize(json!([[{"foo": 1}, {"foo": 2}], warning()]), List),
                pair(json!([{"foo": 1}, {"foo": 2}]), warning())
            );
        }
    }

    mod object_validators {
        use serde_json::{Value, json};

        use super::super::super::value::{is_number, is_regexp, is_string};
        use super::super::{object_with_array_props, object_with_props};

        fn accepts_all(_value: &Value) -> bool {
            true
        }

        fn is_positive(value: &Value) -> bool {
            value.as_f64().is_some_and(|number| number > 0.0)
        }

        fn is_negative(value: &Value) -> bool {
            value.as_f64().is_some_and(|number| number < 0.0)
        }

        #[test]
        fn object_with_props_rejects_non_objects() {
            assert!(!object_with_props(&json!(42), accepts_all));
            assert!(!object_with_props(&json!([1]), accepts_all));
        }

        #[test]
        fn object_with_props_accepts_an_object_whose_values_all_pass() {
            assert!(object_with_props(
                &json!({ "value1": 1, "value2": 2 }),
                is_number
            ));
        }

        #[test]
        fn object_with_props_rejects_an_object_with_a_failing_value() {
            assert!(!object_with_props(
                &json!({ "value1": 1, "value2": "2" }),
                is_number
            ));
        }

        #[test]
        fn object_with_props_accepts_an_empty_object() {
            assert!(object_with_props(&json!({}), is_number));
        }

        #[test]
        fn object_with_array_props_rejects_a_property_the_validator_refuses() {
            let value = json!({ "arrayProp": [1, 2], "nonArrayProp": 0 });
            assert!(!object_with_array_props(&value, &[is_positive]));
        }

        #[test]
        fn object_with_array_props_accepts_when_every_value_passes() {
            let value = json!({ "arrayProp": [1, 2], "nonArrayProp": 3 });
            assert!(object_with_array_props(&value, &[is_positive]));
        }

        #[test]
        fn object_with_array_props_accepts_a_value_any_validator_accepts() {
            let value = json!({ "arrayProp": [1, -1], "nonArrayProp": 3 });
            assert!(object_with_array_props(&value, &[is_positive, is_negative]));
        }

        #[test]
        fn object_with_array_props_rejects_a_value_no_validator_accepts() {
            let value = json!({ "arrayProp": [1, -1], "nonArrayProp": 0 });
            assert!(!object_with_array_props(
                &value,
                &[is_positive, is_negative]
            ));
        }

        #[test]
        fn object_with_array_props_rejects_non_objects() {
            assert!(!object_with_array_props(&json!("a"), &[is_string]));
            assert!(!object_with_array_props(&json!(["a"]), &[is_string]));
        }

        #[test]
        fn object_with_array_props_flattens_one_level_only() {
            assert!(object_with_array_props(
                &json!({ "a": ["x"] }),
                &[is_string]
            ));
            assert!(!object_with_array_props(
                &json!({ "a": [["x"]] }),
                &[is_string]
            ));
        }

        #[test]
        fn object_with_array_props_accepts_the_documented_example() {
            let value = json!({
                "value1": ["item11", "item12", "item13"],
                "value2": "item2",
            });
            assert!(object_with_array_props(&value, &[is_string]));
            assert!(object_with_array_props(&value, &[is_string, is_regexp]));
        }

        #[test]
        fn object_with_array_props_without_validators_accepts_only_empty_values() {
            assert!(object_with_array_props(&json!({}), &[]));
            assert!(object_with_array_props(&json!({ "a": [] }), &[]));
            assert!(!object_with_array_props(&json!({ "a": 1 }), &[]));
        }
    }

    mod options {
        use serde_json::{Value, json};

        use super::super::{
            OptionDescription, Possibility, Possible, Validation, validate_options,
        };

        const NONE: [&str; 0] = [];

        fn pair<'a>(possible: Possible<'a>, actual: Option<&'a Value>) -> OptionDescription<'a> {
            OptionDescription {
                possible,
                actual,
                optional: false,
            }
        }

        fn messages(rule: &str, descriptions: &[OptionDescription<'_>]) -> Vec<String> {
            validate_options(Validation::Run, rule, descriptions)
                .iter()
                .map(ToString::to_string)
                .collect()
        }

        fn is_number(value: &Value) -> bool {
            value.is_number()
        }

        fn is_string(value: &Value) -> bool {
            value.is_string()
        }

        fn greater_than_two(value: &Value) -> bool {
            value.as_f64().is_some_and(|number| number > 2.0)
        }

        fn is_truthy(value: &Value) -> bool {
            match value {
                Value::Null => false,
                Value::Bool(flag) => *flag,
                Value::Number(number) => number.as_f64() != Some(0.0),
                Value::String(text) => !text.is_empty(),
                _ => true,
            }
        }

        const ABC: &[Possibility<'static>] = &[
            Possibility::Str("a"),
            Possibility::Str("b"),
            Possibility::Str("c"),
        ];
        const TRUE_OR_NULL: &[Possibility<'static>] = &[Possibility::Bool(true), Possibility::Null];
        const TRUE_OR_FALSE: &[Possibility<'static>] =
            &[Possibility::Bool(true), Possibility::Bool(false)];
        const ONLY_TRUE: &[Possibility<'static>] = &[Possibility::Bool(true)];
        const WITH_EVALUATION: &[Possibility<'static>] = &[
            Possibility::Str("a"),
            Possibility::Check(greater_than_two),
            Possibility::Str("c"),
        ];
        const FOO: &[Possibility<'static>] =
            &[Possibility::Str("always"), Possibility::Str("never")];
        const BAR: &[Possibility<'static>] =
            &[Possibility::Check(is_number), Possibility::Str("tab")];
        const SCHEMA: &[(&str, &[Possibility<'static>])] = &[("foo", FOO), ("bar", BAR)];
        const SUBARRAYS: &[(&str, &[Possibility<'static>])] = &[(
            "bar",
            &[
                Possibility::Str("one"),
                Possibility::Str("two"),
                Possibility::Str("three"),
                Possibility::Str("four"),
            ],
        )];
        const ONE_TWO: &[Possibility<'static>] =
            &[Possibility::Str("one"), Possibility::Str("two")];
        const THREE_FOUR: &[Possibility<'static>] =
            &[Possibility::Str("three"), Possibility::Str("four")];
        const ONLY_STRINGS: &[Possibility<'static>] = &[Possibility::Check(is_string)];

        // validateOptions for primary options

        #[test]
        fn passing_string_equivalence() {
            let actual = json!("a");
            assert_eq!(
                messages("foo", &[pair(Possible::List(ABC), Some(&actual))]),
                NONE
            );
        }

        #[test]
        fn failing_string_equivalence() {
            let actual = json!("d");
            assert_eq!(
                messages("foo", &[pair(Possible::List(ABC), Some(&actual))]),
                [r#"Invalid option value "d" for rule "foo""#]
            );
        }

        #[test]
        fn passing_null_equivalence() {
            let actual = Value::Null;
            assert_eq!(
                messages("foo", &[pair(Possible::List(TRUE_OR_NULL), Some(&actual))]),
                NONE
            );
        }

        #[test]
        fn failing_null_equivalence() {
            let actual = json!("a");
            assert_eq!(
                messages("foo", &[pair(Possible::List(TRUE_OR_NULL), Some(&actual))]),
                [r#"Invalid option value "a" for rule "foo""#]
            );
        }

        #[test]
        fn passing_evaluation() {
            let actual = json!(3);
            assert_eq!(
                messages(
                    "bar",
                    &[pair(Possible::List(WITH_EVALUATION), Some(&actual))]
                ),
                NONE
            );
        }

        #[test]
        fn failing_evaluation() {
            let actual = json!(1);
            assert_eq!(
                messages(
                    "bar",
                    &[pair(Possible::List(WITH_EVALUATION), Some(&actual))]
                ),
                [r#"Invalid option value "1" for rule "bar""#]
            );
        }

        #[test]
        fn undefined_actual_with_possible_value_and_no_optional_option() {
            assert_eq!(
                messages("foo", &[pair(Possible::List(ONLY_TRUE), None)]),
                [r#"Expected option value for rule "foo""#]
            );
        }

        #[test]
        fn false_actual_for_report_properties() {
            let actual = json!(false);
            assert_eq!(
                messages(
                    "reportInvalidScopeDisables",
                    &[pair(Possible::List(TRUE_OR_FALSE), Some(&actual))]
                ),
                NONE
            );
        }

        #[test]
        fn false_actual_for_rules_named_report() {
            let actual = json!(false);
            assert_eq!(
                messages(
                    "report-bar-qux",
                    &[pair(Possible::List(TRUE_OR_FALSE), Some(&actual))]
                )
                .len(),
                1
            );
        }

        // validateOptions for secondary options objects

        #[test]
        fn valid_secondary_options() {
            let first = json!({"foo": "always", "bar": 2});
            assert_eq!(
                messages("foo", &[pair(Possible::Object(SCHEMA), Some(&first))]),
                NONE
            );
            let second = json!({"foo": "never", "bar": "tab"});
            assert_eq!(
                messages("foo", &[pair(Possible::Object(SCHEMA), Some(&second))]),
                NONE
            );
        }

        #[test]
        fn invalid_secondary_options() {
            let actual = json!({"foo": "neveer", "bar": false});
            assert_eq!(
                messages("bar", &[pair(Possible::Object(SCHEMA), Some(&actual))]),
                [
                    r#"Invalid value "neveer" for option "foo" of rule "bar""#,
                    r#"Invalid value "false" for option "bar" of rule "bar""#,
                ]
            );
            let unknown = json!({"foo": "never", "barr": 1});
            assert_eq!(
                messages("bar", &[pair(Possible::Object(SCHEMA), Some(&unknown))]),
                [r#"Invalid option name "barr" for rule "bar""#]
            );
        }

        #[test]
        fn undefined_actual_with_possible_value_and_an_optional_option() {
            let description = OptionDescription {
                possible: Possible::List(ONLY_TRUE),
                actual: None,
                optional: true,
            };
            assert_eq!(messages("foo", &[description]), NONE);
        }

        #[test]
        fn possible_is_actual_but_actual_is_non_object() {
            let actual = json!(2);
            assert_eq!(
                messages("foo", &[pair(Possible::Object(SCHEMA), Some(&actual))]),
                [r#"Invalid option value "2" for rule "foo": should be an object"#]
            );
        }

        #[test]
        fn should_have_possible_if_optional_is_set() {
            let actual = json!({"foo": "always"});
            let description = OptionDescription {
                possible: Possible::Nothing,
                actual: Some(&actual),
                optional: true,
            };
            assert_eq!(
                messages("foo", &[description]),
                [
                    r#"Incorrect configuration for rule "foo". Rule should have "possible" values for options validation"#
                ]
            );
        }

        #[test]
        fn secondary_options_objects_with_subarrays() {
            let valid = json!({"bar": ["one", "three"]});
            assert_eq!(
                messages("foo", &[pair(Possible::Object(SUBARRAYS), Some(&valid))]),
                NONE
            );
            let invalid = json!({"bar": ["one", "three", {"floor": 1}]});
            assert_eq!(
                messages("foo", &[pair(Possible::Object(SUBARRAYS), Some(&invalid))]),
                [r#"Invalid value "{"floor":1}" for option "bar" of rule "foo""#]
            );
        }

        // validateOptions for `*-no-*` rule with no valid options

        #[test]
        fn empty_array_as_possible() {
            assert_eq!(
                messages("no-dancing", &[pair(Possible::List(&[]), None)]),
                NONE
            );
        }

        #[test]
        fn empty_object_as_possible() {
            assert_eq!(
                messages("no-dancing", &[pair(Possible::Object(&[]), None)]),
                NONE
            );
        }

        // `possible: undefined`, `possible: null` and a missing `possible` are all
        // `Possible::Nothing`.
        #[test]
        fn undefined_null_or_missing_possible() {
            assert_eq!(
                messages("no-dancing", &[pair(Possible::Nothing, None)]),
                NONE
            );
        }

        #[test]
        fn options_as_string_where_none_are_possible() {
            let actual = json!("foo");
            assert_eq!(
                messages("no-dancing", &[pair(Possible::Nothing, Some(&actual))]),
                [r#"Unexpected option value "foo" for rule "no-dancing""#]
            );
        }

        #[test]
        fn options_as_boolean_where_none_are_possible() {
            let actual = json!(false);
            assert_eq!(
                messages("no-dancing", &[pair(Possible::Nothing, Some(&actual))]),
                [
                    r#"Invalid option value "false" for rule "no-dancing". Are you trying to disable this rule? If so use "null" instead"#
                ]
            );
        }

        #[test]
        fn options_as_object_where_none_are_possible() {
            let actual = json!({"bar": 1});
            assert_eq!(
                messages("no-dancing", &[pair(Possible::Nothing, Some(&actual))]),
                [r#"Unexpected option value "{"bar":1}" for rule "no-dancing""#]
            );
        }

        // validateOptions for multiple actual/possible pairs

        #[test]
        fn multiple_pairs_check_the_return_value() {
            let one = json!("one");
            let three = json!("three");
            let valid = validate_options(
                Validation::Run,
                "foo",
                &[
                    pair(Possible::List(ONE_TWO), Some(&one)),
                    pair(Possible::List(THREE_FOUR), Some(&three)),
                ],
            );
            assert!(valid.is_empty());

            let onne = json!("onne");
            let three_underscore = json!({"three_": 1});
            assert_eq!(
                messages(
                    "foo",
                    &[
                        pair(Possible::List(ONE_TWO), Some(&onne)),
                        pair(Possible::List(THREE_FOUR), Some(&three_underscore)),
                    ]
                ),
                [
                    r#"Invalid option value "onne" for rule "foo""#,
                    r#"Invalid option value "{"three_":1}" for rule "foo""#,
                ]
            );
        }

        // validateOptions with a function for 'possible'

        fn accepts_names_and_arrays(value: &Value) -> bool {
            if value.as_str() == Some("bar") {
                return true;
            }
            let Value::Array(items) = value else {
                return false;
            };
            items
                .iter()
                .all(|item| item.is_string() || item.get("properties").is_some_and(is_truthy))
        }

        #[test]
        fn explicitly_named_string_passes() {
            let actual = json!("bar");
            let errors = validate_options(
                Validation::Run,
                "foo",
                &[pair(
                    Possible::Check(accepts_names_and_arrays),
                    Some(&actual),
                )],
            );
            assert!(errors.is_empty());
        }

        #[test]
        fn array_of_strings_passes() {
            let actual = json!(["one", "two", "three"]);
            assert_eq!(
                messages(
                    "foo",
                    &[pair(
                        Possible::Check(accepts_names_and_arrays),
                        Some(&actual)
                    )]
                ),
                NONE
            );
        }

        #[test]
        fn array_of_objects_passes() {
            let actual = json!([{"properties": ["one"]}, {"properties": ["two", "three"]}]);
            assert_eq!(
                messages(
                    "foo",
                    &[pair(
                        Possible::Check(accepts_names_and_arrays),
                        Some(&actual)
                    )]
                ),
                NONE
            );
        }

        #[test]
        fn array_of_mixed_objects_and_strings_passes() {
            let actual = json!([{"properties": ["one"]}, {"properties": ["two", "three"]}, "four"]);
            assert_eq!(
                messages(
                    "foo",
                    &[pair(
                        Possible::Check(accepts_names_and_arrays),
                        Some(&actual)
                    )]
                ),
                NONE
            );
        }

        #[test]
        fn object_instead_of_array_is_rejected() {
            let actual = json!({"properties": ["one"]});
            let errors = validate_options(
                Validation::Run,
                "foo",
                &[pair(
                    Possible::Check(accepts_names_and_arrays),
                    Some(&actual),
                )],
            );
            assert_eq!(
                errors.iter().map(ToString::to_string).collect::<Vec<_>>(),
                [r#"Invalid option "{"properties":["one"]}" for rule "foo""#]
            );
        }

        // validateOptions for null instead of array

        #[test]
        fn null_instead_of_array() {
            let actual = Value::Null;
            assert_eq!(
                messages(
                    "no-dancing",
                    &[pair(Possible::List(ONLY_STRINGS), Some(&actual))]
                ),
                NONE
            );
        }

        #[test]
        fn arrayed_null_instead_of_array() {
            let actual = json!([null]);
            assert_eq!(
                messages(
                    "no-dancing",
                    &[pair(Possible::List(ONLY_STRINGS), Some(&actual))]
                ),
                NONE
            );
        }

        // Behaviour that follows from the port rather than from a Stylelint test.

        #[test]
        fn nothing_is_checked_when_validation_is_off() {
            let actual = json!("zzz");
            let errors = validate_options(
                Validation::Skip,
                "foo",
                &[pair(Possible::List(ABC), Some(&actual))],
            );
            assert!(errors.is_empty());
        }

        #[test]
        fn true_is_accepted_when_nothing_is_possible() {
            let actual = json!(true);
            assert_eq!(
                messages("no-dancing", &[pair(Possible::Nothing, Some(&actual))]),
                NONE
            );
        }

        #[test]
        fn options_every_rule_accepts_are_not_checked() {
            let actual = json!({
                "severity": "warning",
                "message": 1,
                "url": [],
                "reportDisables": "x",
                "disableFix": null,
                "foo": "always"
            });
            assert_eq!(
                messages("foo", &[pair(Possible::Object(SCHEMA), Some(&actual))]),
                NONE
            );
        }

        #[test]
        fn unknown_option_names_come_in_object_entries_order() {
            let actual: Value = serde_json::from_str(r#"{"b": 1, "1": 2}"#).unwrap();
            assert_eq!(
                messages("foo", &[pair(Possible::Object(SCHEMA), Some(&actual))]),
                [
                    r#"Invalid option name "1" for rule "foo""#,
                    r#"Invalid option name "b" for rule "foo""#,
                ]
            );
        }

        #[test]
        fn numbers_and_booleans_match_by_value() {
            const MIXED: &[Possibility<'static>] =
                &[Possibility::Number(2.0), Possibility::Bool(true)];
            let two = json!(2);
            let yes = json!(true);
            let text = json!("2");
            assert_eq!(
                messages("foo", &[pair(Possible::List(MIXED), Some(&two))]),
                NONE
            );
            assert_eq!(
                messages("foo", &[pair(Possible::List(MIXED), Some(&yes))]),
                NONE
            );
            assert_eq!(
                messages("foo", &[pair(Possible::List(MIXED), Some(&text))]),
                [r#"Invalid option value "2" for rule "foo""#]
            );
        }
    }
}
