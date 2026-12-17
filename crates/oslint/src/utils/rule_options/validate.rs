//! Normalization of a raw rule setting into its primary and secondary options.

use serde_json::Value;

/// A rule setting after normalization.
///
/// `primary` is `None` for an empty array (`[]`): the rule is on but nothing was
/// given.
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

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::PrimaryKind::{List, Single};
    use super::{Normalized, normalize};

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
