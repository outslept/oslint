//! JavaScript semantics over `serde_json::Value`.
//!
//! Two groups of helpers live here.
//!
//! The first decides how option values are printed in validation messages. The text of
//! a value depends on two rules of JavaScript: how a number becomes a string and in
//! which order an object lists its keys. `serde_json` follows neither by default; see
//! [`stringify`] and [`entries`].
//!
//! The second holds the type predicates for values read from a JSON config. A JSON
//! value is never a `Function`, a `RegExp`, a boxed primitive such as `Number(1)` or an
//! instance of a class, so predicates for those have no counterpart here. Functions,
//! positions, ranges and assertion helpers are not represented: positions are Rust
//! structs and a JSON config cannot supply the others.

use std::fmt::Write as _;

use serde_json::{Map, Value};

/// The most digits an array index can have: `u32::MAX` is `4294967295`.
const MAX_ARRAY_INDEX_DIGITS: usize = 10;

/// `Number::prototype.toString` writes a number without an exponent while its integer
/// part has at most this many digits (`n <= 21` in the specification).
const MAX_INTEGER_DIGITS: i32 = 21;

/// ... and a number below one while it has at most this many zeros after the point
/// (`-6 < n <= 0` in the specification).
const MAX_LEADING_ZEROS: i32 = 5;

// ---------------------------------------------------------------------------
// Printing
// ---------------------------------------------------------------------------

/// `JSON.stringify(value)` for a value parsed from a config.
#[must_use]
pub(crate) fn stringify(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out);
    out
}

/// `Object.entries(map)`: integer-like keys first, ascending, then the other
/// keys in insertion order.
#[must_use]
pub(crate) fn entries(map: &Map<String, Value>) -> Vec<(&String, &Value)> {
    let mut indexed: Vec<(u32, &String, &Value)> = Vec::new();
    let mut named: Vec<(&String, &Value)> = Vec::new();
    for (key, value) in map {
        match array_index(key) {
            Some(index) => indexed.push((index, key, value)),
            None => named.push((key, value)),
        }
    }
    indexed.sort_by_key(|(index, _, _)| *index);
    indexed
        .into_iter()
        .map(|(_, key, value)| (key, value))
        .chain(named)
        .collect()
}

/// The key as a canonical array index: `0`, or digits without a leading zero,
/// below 2^32 - 1.
fn array_index(key: &str) -> Option<u32> {
    if key.is_empty()
        || key.len() > MAX_ARRAY_INDEX_DIGITS
        || !key.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    if key.len() > 1 && key.starts_with('0') {
        return None;
    }
    let index: u32 = key.parse().ok()?;
    (index != u32::MAX).then_some(index)
}

fn write_value(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => match number.as_f64() {
            Some(finite) if finite.is_finite() => out.push_str(&number_to_string(finite)),
            _ => out.push_str("null"),
        },
        Value::String(text) => write_string(text, out),
        Value::Array(items) => {
            out.push('[');
            for (position, item) in items.iter().enumerate() {
                if position > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (position, (key, item)) in entries(map).into_iter().enumerate() {
                if position > 0 {
                    out.push(',');
                }
                write_string(key, out);
                out.push(':');
                write_value(item, out);
            }
            out.push('}');
        }
    }
}

fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if control < ' ' => {
                let _ = write!(out, "\\u{:04x}", u32::from(control));
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

fn width(count: i32) -> usize {
    usize::try_from(count).unwrap_or(0)
}

/// `Number::prototype.toString()` for a finite number.
///
/// Rust prints the shortest digits that read back as the same number, which is
/// what ECMAScript asks for; only the layout of those digits differs.
fn number_to_string(value: f64) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    if value < 0.0 {
        return format!("-{}", number_to_string(-value));
    }
    let scientific = format!("{value:e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let k = i32::try_from(digits.len()).unwrap_or(i32::MAX);
    let n = exponent + 1;
    if (k..=MAX_INTEGER_DIGITS).contains(&n) {
        format!("{digits}{}", "0".repeat(width(n - k)))
    } else if (1..=MAX_INTEGER_DIGITS).contains(&n) {
        let (integer, fraction) = digits.split_at(width(n));
        format!("{integer}.{fraction}")
    } else if (-MAX_LEADING_ZEROS..=0).contains(&n) {
        format!("0.{}{digits}", "0".repeat(width(-n)))
    } else {
        let power = n - 1;
        let sign = if power < 0 { '-' } else { '+' };
        let (first, rest) = digits.split_at(1);
        let mantissa = if rest.is_empty() {
            first.to_owned()
        } else {
            format!("{first}.{rest}")
        };
        format!("{mantissa}e{sign}{}", power.abs())
    }
}

// ---------------------------------------------------------------------------
// Type predicates
// ---------------------------------------------------------------------------

/// `isBoolean`.
#[must_use]
pub(crate) fn is_boolean(value: &Value) -> bool {
    value.is_boolean()
}

/// `isNullish`: `value == null`. `None` stands for `undefined`.
#[must_use]
pub(crate) fn is_nullish(value: Option<&Value>) -> bool {
    value.is_none_or(Value::is_null)
}

/// `isNumber`.
#[must_use]
pub(crate) fn is_number(value: &Value) -> bool {
    value.is_number()
}

/// `isObject`: `value !== null && typeof value === 'object'`, so arrays count.
#[must_use]
pub(crate) fn is_object(value: &Value) -> bool {
    matches!(value, Value::Array(_) | Value::Object(_))
}

/// `isPlainObject`: an object whose prototype is `null` or `Object.prototype`. Every JSON
/// object is one; an array is not.
#[must_use]
pub(crate) fn is_plain_object(value: &Value) -> bool {
    value.is_object()
}

/// `isRegExp`: JSON cannot hold a `RegExp` (JavaScript configs are not supported, D1), so
/// this is never true. A string such as `"/a/"` is a pattern string, not a `RegExp`.
#[must_use]
pub(crate) fn is_regexp(_value: &Value) -> bool {
    false
}

/// `isString`.
#[must_use]
pub(crate) fn is_string(value: &Value) -> bool {
    value.is_string()
}

#[cfg(test)]
mod tests {
    mod semantics {
        use serde_json::{Map, Value, json};

        use super::super::{entries, number_to_string, stringify};

        #[test]
        fn whole_and_fractional_numbers_print_without_padding() {
            assert_eq!(number_to_string(1.0), "1");
            assert_eq!(number_to_string(100.0), "100");
            assert_eq!(number_to_string(0.1), "0.1");
            assert_eq!(number_to_string(-1.5), "-1.5");
            assert_eq!(number_to_string(123_456.789), "123456.789");
            assert_eq!(number_to_string(0.000_123), "0.000123");
            assert_eq!(number_to_string(-0.0), "0");
            assert_eq!(number_to_string(0.0), "0");
        }

        #[test]
        fn exponent_form_starts_where_javascript_starts_it() {
            assert_eq!(number_to_string(1e20), "100000000000000000000");
            assert_eq!(
                number_to_string(123_456_789_012_345_680_000.0),
                "123456789012345680000"
            );
            assert_eq!(number_to_string(1e21), "1e+21");
            assert_eq!(number_to_string(1.2345e25), "1.2345e+25");
            assert_eq!(number_to_string(1e-6), "0.000001");
            assert_eq!(number_to_string(1e-7), "1e-7");
            assert_eq!(number_to_string(1.5e-7), "1.5e-7");
            assert_eq!(number_to_string(5e-324), "5e-324");
            assert_eq!(number_to_string(f64::MAX), "1.7976931348623157e+308");
        }

        #[test]
        fn integers_beyond_two_to_the_53_round_like_javascript() {
            let value: Value = serde_json::from_str("9007199254740993").unwrap();
            assert_eq!(stringify(&value), "9007199254740992");
        }

        #[test]
        fn integer_keys_come_first_in_ascending_order() {
            let map: Map<String, Value> = serde_json::from_str(
                r#"{"b":1,"10":2,"2":3,"01":4,"a":5,"4294967295":6,"4294967294":7,"-1":8}"#,
            )
            .unwrap();
            let keys: Vec<&str> = entries(&map)
                .into_iter()
                .map(|(key, _)| key.as_str())
                .collect();
            assert_eq!(
                keys,
                ["2", "10", "4294967294", "b", "01", "a", "4294967295", "-1"]
            );
        }

        #[test]
        fn containers_print_compact() {
            assert_eq!(
                stringify(&json!([1.5, {"x": []}, {}, null, true, false])),
                r#"[1.5,{"x":[]},{},null,true,false]"#
            );
        }

        #[test]
        fn strings_are_escaped_as_json_stringify_does() {
            assert_eq!(
                stringify(&json!("a\"b\\c\n\u{1}\u{7f}\u{2028}")),
                "\"a\\\"b\\\\c\\n\\u0001\u{7f}\u{2028}\""
            );
            assert_eq!(stringify(&json!("\u{8}\u{c}\r\t")), "\"\\b\\f\\r\\t\"");
        }
    }

    mod predicates {
        use serde_json::json;

        use super::super::{
            is_boolean, is_nullish, is_number, is_object, is_plain_object, is_regexp, is_string,
        };

        #[test]
        fn is_boolean_accepts_booleans_only() {
            assert!(is_boolean(&json!(true)));
            assert!(is_boolean(&json!(false)));
            assert!(!is_boolean(&json!(null)));
            assert!(!is_boolean(&json!("true")));
        }

        #[test]
        fn is_nullish_accepts_null_and_a_missing_value() {
            assert!(is_nullish(Some(&json!(null))));
            assert!(is_nullish(None));
            assert!(!is_nullish(Some(&json!(""))));
        }

        #[test]
        fn is_number_accepts_numbers_only() {
            assert!(is_number(&json!(1)));
            assert!(is_number(&json!(1.5)));
            assert!(!is_number(&json!(null)));
            assert!(!is_number(&json!("1")));
        }

        #[test]
        fn is_object_accepts_objects_and_arrays_but_not_null() {
            assert!(is_object(&json!({})));
            assert!(is_object(&json!([])));
            assert!(!is_object(&json!(null)));
            assert!(!is_object(&json!("x")));
        }

        #[test]
        fn is_regexp_is_never_true_for_a_json_value() {
            assert!(!is_regexp(&json!(null)));
            assert!(!is_regexp(&json!("/a/")));
        }

        #[test]
        fn is_string_accepts_strings_only() {
            assert!(is_string(&json!("")));
            assert!(!is_string(&json!(null)));
            assert!(!is_string(&json!(1)));
        }

        #[test]
        fn is_plain_object_accepts_objects() {
            assert!(is_plain_object(&json!({})));
            assert!(is_plain_object(&json!({ "a": 1 })));
        }

        #[test]
        fn is_plain_object_rejects_every_other_value() {
            assert!(!is_plain_object(&json!(null)));
            assert!(!is_plain_object(&json!("string")));
            assert!(!is_plain_object(&json!(123)));
            assert!(!is_plain_object(&json!(true)));
            assert!(!is_plain_object(&json!([])));
        }
    }
}
