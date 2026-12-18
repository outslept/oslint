//! Reads Stylelint rule options from JSON and matches them against source text.
//!
//! [`PatternMatcher`] treats bare patterns as regular expressions; [`OptionMatcher`]
//! treats bare strings as literals. The JSON accessors do not coerce value types.

use oxc_css_parser::{Span, ast::Declaration};
use regex::Regex;
use serde_json::{Map, Value};

/// Default kebab-case regular expression used by `*-pattern` rules in Stylelint.
pub const DEFAULT_KEBAB_PATTERN: &str = "^([a-z][a-z0-9]*)(-[a-z0-9]+)*$";

/// Flags a `/regex/flags` literal may carry. `u` is Rust's default, and `g`
/// and `y` do not affect a match test.
const ACCEPTED_FLAGS: &str = "imsuyg";

/// The accepted flags that change matching; they become inline `(?ims)` flags.
const MATCHING_FLAGS: &str = "ims";

/// Returns `true` if `s` is a valid `kebab-case` identifier (`^[a-z][a-z0-9]*(-[a-z0-9]+)*$`).
#[must_use]
pub fn is_kebab_case(s: &str) -> bool {
    let Some((&first, rest)) = s.as_bytes().split_first() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    let mut prev_hyphen = false;
    for &b in rest {
        if b == b'-' {
            if prev_hyphen {
                return false;
            }
            prev_hyphen = true;
        } else if b.is_ascii_lowercase() || b.is_ascii_digit() {
            prev_hyphen = false;
        } else {
            return false;
        }
    }
    !prev_hyphen
}

#[derive(Debug, Clone)]
enum PatternKind {
    DefaultKebab,
    Custom(Regex),
}

/// Compiled pattern matcher used by `*-pattern` rules.
#[derive(Debug, Clone)]
pub struct PatternMatcher {
    /// Original pattern string used in diagnostic messages.
    pub raw_pattern: String,
    kind: PatternKind,
}

impl Default for PatternMatcher {
    fn default() -> Self {
        Self {
            raw_pattern: DEFAULT_KEBAB_PATTERN.to_string(),
            kind: PatternKind::DefaultKebab,
        }
    }
}

impl PatternMatcher {
    /// Compiles a pattern option as a `/regex/flags` literal, then as a bare Rust
    /// regex if slash-literal parsing fails.
    ///
    /// With `None` or if both compilations fail, matching uses
    /// [`DEFAULT_KEBAB_PATTERN`]. If supplied, the original string remains in
    /// [`Self::raw_pattern`] even on fallback. A bare `foo` matches `afoob`.
    #[must_use]
    pub fn new<S: AsRef<str>>(primary_str: Option<S>) -> Self {
        let Some(s_ref) = primary_str else {
            return Self::default();
        };
        let s = s_ref.as_ref();
        if s == DEFAULT_KEBAB_PATTERN {
            return Self::default();
        }
        if let Some(regex) = compile_js_regex_or_plain(s) {
            return Self {
                raw_pattern: s.to_string(),
                kind: PatternKind::Custom(regex),
            };
        }
        Self {
            raw_pattern: s.to_string(),
            kind: PatternKind::DefaultKebab,
        }
    }

    /// Returns `true` if `s` matches the configured pattern.
    #[inline]
    #[must_use]
    pub fn is_match(&self, s: &str) -> bool {
        match &self.kind {
            PatternKind::DefaultKebab => is_kebab_case(s),
            PatternKind::Custom(re) => re.is_match(s),
        }
    }
}

/// A single matcher entry in a Stylelint option array or scalar (either an exact
/// string or a compiled regular expression).
#[derive(Debug, Clone)]
pub enum OptionMatcher {
    /// Exact comparison against the full literal string.
    Exact(String),
    /// Compiled regular expression applied without adding anchors.
    Regex(Regex),
}

impl OptionMatcher {
    /// Parses a `/pattern/flags` string as a Rust regex, or keeps the full input
    /// as an exact string if it is not a valid slash literal.
    ///
    /// Flags `i`, `m`, and `s` affect matching. `u`, `g`, and `y` are accepted
    /// but do not change matching. For example, `/a/x` matches the literal
    /// string `/a/x`, not `a`.
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        if let Some(re) = parse_slash_regex(raw) {
            Self::Regex(re)
        } else {
            Self::Exact(raw.to_string())
        }
    }

    /// Returns `true` if `s` matches this entry (case-sensitive for exact strings).
    #[inline]
    #[must_use]
    pub fn is_match(&self, s: &str) -> bool {
        match self {
            Self::Exact(ex) => ex == s,
            Self::Regex(re) => re.is_match(s),
        }
    }
}

/// The strings held by a JSON value: the value itself if it is a string, the
/// string elements if it is an array (nested arrays are ignored), nothing otherwise.
fn strings(value: &Value) -> impl Iterator<Item = &str> {
    let (single, many) = match value {
        Value::String(s) => (Some(s.as_str()), None),
        Value::Array(items) => (None, Some(items)),
        _ => (None, None),
    };
    single
        .into_iter()
        .chain(many.into_iter().flatten().filter_map(Value::as_str))
}

/// Looks up `key` in an optional secondary options object.
fn secondary_value<'a>(secondary: Option<&'a Map<String, Value>>, key: &str) -> Option<&'a Value> {
    secondary.and_then(|m| m.get(key))
}

/// Extracts a list of [`OptionMatcher`]s from `secondary[key]`, supporting both
/// a single string value and an array of strings.
#[must_use]
pub fn parse_option_matchers(
    secondary: Option<&Map<String, Value>>,
    key: &str,
) -> Vec<OptionMatcher> {
    secondary_value(secondary, key).map_or_else(Vec::new, parse_primary_option_matchers)
}

/// Parses a primary or secondary [`Value`] (either a single string or an array of strings)
/// into a vector of [`OptionMatcher`]s. Non-string array elements are ignored;
/// other value types return an empty vector.
#[must_use]
pub fn parse_primary_option_matchers(val: &Value) -> Vec<OptionMatcher> {
    strings(val).map(OptionMatcher::parse).collect()
}

/// Returns `true` if `input` matches any entry in `matchers` (case-sensitive for literal strings).
#[inline]
#[must_use]
pub fn options_matches(matchers: &[OptionMatcher], input: &str) -> bool {
    matchers.iter().any(|m| m.is_match(input))
}

/// Returns `true` if `secondary[list_key]` contains the string `flag` (either as a
/// scalar string or as an element of an array).
#[must_use]
pub fn secondary_has_flag(
    secondary: Option<&Map<String, Value>>,
    list_key: &str,
    flag: &str,
) -> bool {
    secondary_value(secondary, list_key).is_some_and(|val| strings(val).any(|s| s == flag))
}

/// Extracts all string elements from `secondary[key]` (supporting scalar string or array).
#[must_use]
pub fn secondary_str_list(secondary: Option<&Map<String, Value>>, key: &str) -> Vec<String> {
    secondary_value(secondary, key)
        .map_or_else(Vec::new, |val| strings(val).map(String::from).collect())
}

/// Extracts a boolean option from `secondary[key]`.
#[inline]
#[must_use]
pub fn secondary_bool(secondary: Option<&Map<String, Value>>, key: &str) -> Option<bool> {
    secondary_value(secondary, key).and_then(Value::as_bool)
}

/// Extracts a string slice option from `secondary[key]`.
#[inline]
#[must_use]
pub fn secondary_str<'a>(secondary: Option<&'a Map<String, Value>>, key: &str) -> Option<&'a str> {
    secondary_value(secondary, key).and_then(Value::as_str)
}

/// Returns the first string in `comparison` that occurs literally in `input`,
/// using case-sensitive matching. Arrays, including nested arrays, are searched
/// in order, not by match position in `input`.
///
/// Returns `None` if nothing matches. Empty strings and strings that start and
/// end with `/` are skipped, but `/bar/i` is tested as literal text.
#[must_use]
#[cfg(test)]
pub fn contains_string<'a>(input: &str, comparison: &'a Value) -> Option<&'a str> {
    match comparison {
        Value::String(s) => (!s.is_empty()
            && !(s.starts_with('/') && s.ends_with('/'))
            && input.contains(s.as_str()))
        .then_some(s.as_str()),
        Value::Array(items) => items.iter().find_map(|item| contains_string(input, item)),
        _ => None,
    }
}

/// Parses a JSON object into `(key, values)` pairs, lowercased with ASCII rules.
///
/// Uses the primary option if it is an object, even if empty; otherwise uses
/// `secondary`. Each value may be a string or an array of strings. Ignores
/// non-string values and omits entries with no strings. Does not deduplicate.
#[must_use]
#[cfg(test)]
pub fn parse_string_set_map(
    primary: &Value,
    secondary: Option<&Map<String, Value>>,
) -> Vec<(String, Vec<String>)> {
    let Some(obj) = primary.as_object().or(secondary) else {
        return Vec::new();
    };
    obj.iter()
        .filter_map(|(key, value)| {
            let set: Vec<String> = strings(value).map(str::to_ascii_lowercase).collect();
            (!set.is_empty()).then(|| (key.to_ascii_lowercase(), set))
        })
        .collect()
}

/// Compiles a `/pattern/flags` literal. Returns `None` if `raw` is not a slash
/// literal, carries a flag outside [`ACCEPTED_FLAGS`], or does not compile.
fn parse_slash_regex(raw: &str) -> Option<Regex> {
    let rest = raw.strip_prefix('/')?;
    let last_slash = rest.rfind('/')?;
    let pattern = &rest[..last_slash];
    let flags = &rest[last_slash + 1..];
    if !flags.chars().all(|f| ACCEPTED_FLAGS.contains(f)) {
        return None;
    }
    let inline: String = flags
        .chars()
        .filter(|f| MATCHING_FLAGS.contains(*f))
        .collect();
    let full_pattern = if inline.is_empty() {
        pattern.to_string()
    } else {
        format!("(?{inline}){pattern}")
    };
    Regex::new(&full_pattern).ok()
}

fn compile_js_regex_or_plain(raw: &str) -> Option<Regex> {
    parse_slash_regex(raw).or_else(|| Regex::new(raw).ok())
}

/// Extracts a list of strings from a primary JSON string or array of strings option.
#[must_use]
pub fn parse_primary_strings(value: &serde_json::Value) -> Vec<String> {
    match value {
        serde_json::Value::String(s) => vec![s.clone()],
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect(),
        _ => Vec::new(),
    }
}

/// Extracts a list of lowercase strings from a JSON string or array of strings.
#[must_use]
pub fn parse_primary_strings_lower(value: &serde_json::Value) -> Vec<String> {
    match value {
        serde_json::Value::String(s) => vec![s.to_ascii_lowercase()],
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_ascii_lowercase))
            .collect(),
        _ => Vec::new(),
    }
}

/// Parses a secondary option object mapping lowercase unit names to [`crate::utils::OptionMatcher`] lists.
#[must_use]
pub fn parse_unit_ignore_map(
    secondary: Option<&serde_json::Map<String, serde_json::Value>>,
    key: &str,
) -> Vec<(String, Vec<crate::utils::OptionMatcher>)> {
    let Some(obj) = secondary
        .and_then(|m| m.get(key))
        .and_then(serde_json::Value::as_object)
    else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(obj.len());
    for (unit, val) in obj {
        let mut matchers = Vec::new();
        match val {
            serde_json::Value::String(s) => {
                matchers.push(crate::utils::OptionMatcher::parse(s));
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    if let Some(s) = item.as_str() {
                        matchers.push(crate::utils::OptionMatcher::parse(s));
                    }
                }
            }
            _ => {}
        }
        out.push((unit.to_ascii_lowercase(), matchers));
    }
    out
}

/// Returns `true` if `target` matches any pattern configured for `unit` (case-insensitively) in `map`.
#[must_use]
pub fn unit_ignore_map_matches(
    map: &[(String, Vec<crate::utils::OptionMatcher>)],
    unit: &str,
    target: &str,
) -> bool {
    map.iter()
        .filter(|(u, _)| u.eq_ignore_ascii_case(unit))
        .any(|(_, ms)| crate::utils::options_matches(ms, target))
}

/// Parses a primary option object mapping property patterns to lowercase unit lists.
#[must_use]
pub fn parse_property_unit_entries(
    primary: &serde_json::Value,
) -> Option<Vec<(crate::utils::OptionMatcher, Vec<String>)>> {
    let object = primary.as_object()?;
    let mut entries = Vec::with_capacity(object.len());
    for (key, value) in object {
        let mut units = Vec::new();
        match value {
            serde_json::Value::String(s) => units.push(s.to_ascii_lowercase()),
            serde_json::Value::Array(items) => {
                for item in items {
                    let s = item.as_str()?;
                    units.push(s.to_ascii_lowercase());
                }
            }
            _ => return None,
        }
        entries.push((crate::utils::OptionMatcher::parse(key), units));
    }
    Some(entries)
}

/// Parses a primary option object mapping property names or `/regex/` patterns
/// to one or more `OptionMatcher` values (`String` or `Array` of `String`s).
#[must_use]
pub fn parse_property_matcher_entries(
    primary: &serde_json::Value,
) -> Option<
    Vec<(
        crate::utils::OptionMatcher,
        Vec<crate::utils::OptionMatcher>,
    )>,
> {
    let object = primary.as_object()?;
    let mut entries = Vec::with_capacity(object.len());
    for (key, value) in object {
        let mut matchers = Vec::new();
        match value {
            serde_json::Value::String(s) => matchers.push(crate::utils::OptionMatcher::parse(s)),
            serde_json::Value::Array(items) => {
                matchers.reserve(items.len());
                for item in items {
                    let s = item.as_str()?;
                    matchers.push(crate::utils::OptionMatcher::parse(s));
                }
            }
            _ => return None,
        }
        entries.push((crate::utils::OptionMatcher::parse(key), matchers));
    }
    Some(entries)
}

/// Evaluates a declaration's property and value against configured
/// `(property_matcher, value_matchers)` entries.
///
/// When `is_allowed_list` is `true`, returns `Some((prop, value, value_span))`
/// if at least one property entry matches `prop` and none of the matching
/// entries' value matchers match `value`.
/// When `is_allowed_list` is `false`, returns `Some((prop, value, value_span))`
/// if any matching property entry has a value matcher that matches `value`.
#[must_use]
pub fn check_declaration_property_value<'a>(
    source: &'a str,
    decl: &'a Declaration<'a>,
    entries: &[(
        crate::utils::OptionMatcher,
        Vec<crate::utils::OptionMatcher>,
    )],
    is_allowed_list: bool,
) -> Option<(&'a str, &'a str, Span)> {
    let prop = crate::utils::ident_name(&decl.name)?;
    let mut cached_value = None;
    let mut matched_prop = false;
    for (key, values) in entries {
        if !key.is_match(prop) {
            continue;
        }
        matched_prop = true;
        let (value_span, value) = match cached_value {
            Some(pair) => pair,
            None => {
                let span = crate::utils::decl_value_span(source, decl)?;
                let pair = (span, &source[span.start as usize..span.end as usize]);
                cached_value = Some(pair);
                pair
            }
        };
        if values.iter().any(|matcher| matcher.is_match(value)) {
            return if is_allowed_list {
                None
            } else {
                Some((prop, value, value_span))
            };
        }
    }
    if is_allowed_list && matched_prop {
        cached_value.map(|(value_span, value)| (prop, value, value_span))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().cloned().expect("object")
    }

    fn opts_match(options: Value, key: &str, input: &str) -> bool {
        options_matches(&parse_option_matchers(options.as_object(), key), input)
    }

    fn msr(inputs: &[&str], comparison: Value) -> bool {
        let matchers = parse_primary_option_matchers(&comparison);
        inputs.iter().any(|i| options_matches(&matchers, i))
    }

    #[test]
    fn slash_regex_accepts_js_flags() {
        assert!(OptionMatcher::parse("/^ignore/u").is_match("ignore-at-start"));
        assert!(OptionMatcher::parse("/^IGN/iu").is_match("ignore"));
        assert!(matches!(
            OptionMatcher::parse("/a/x"),
            OptionMatcher::Exact(_)
        ));
    }

    #[test]
    fn is_kebab_case_cases() {
        let re = Regex::new(DEFAULT_KEBAB_PATTERN).unwrap();
        for (input, expected) in [
            ("a", true),
            ("foo", true),
            ("foo-bar", true),
            ("foo-bar-baz", true),
            ("h1", true),
            ("a-1", true),
            ("foo-1a-2", true),
            ("", false),
            ("-foo", false),
            ("1foo", false),
            ("foo-", false),
            ("foo--bar", false),
            ("Foo", false),
            ("fooBar", false),
            ("foo_bar", false),
            ("foo bar", false),
            ("café", false),
        ] {
            assert_eq!(is_kebab_case(input), expected, "{input:?}");
            assert_eq!(re.is_match(input), expected, "regex {input:?}");
        }
    }

    #[test]
    fn pattern_matcher_cases() {
        let default = PatternMatcher::default();
        assert_eq!(default.raw_pattern, DEFAULT_KEBAB_PATTERN);
        assert!(default.is_match("foo-bar") && !default.is_match("fooBar"));

        let none = PatternMatcher::new(None::<&str>);
        assert_eq!(none.raw_pattern, DEFAULT_KEBAB_PATTERN);
        assert!(none.is_match("foo-bar") && !none.is_match("foo--bar"));

        let explicit = PatternMatcher::new(Some(DEFAULT_KEBAB_PATTERN));
        assert!(explicit.is_match("a-b") && !explicit.is_match("A-b"));

        let anchored = PatternMatcher::new(Some("^foo-[a-z]+$"));
        assert_eq!(anchored.raw_pattern, "^foo-[a-z]+$");
        assert!(anchored.is_match("foo-bar"));
        assert!(!anchored.is_match("foo-Bar") && !anchored.is_match("xfoo-bar"));

        let start_only = PatternMatcher::new(Some("^foo"));
        assert!(start_only.is_match("foobar") && !start_only.is_match("xfoo"));

        let slash = PatternMatcher::new(Some("/^FOO/i"));
        assert_eq!(slash.raw_pattern, "/^FOO/i");
        assert!(slash.is_match("foo-bar") && slash.is_match("FOOBAR"));
        assert!(!slash.is_match("barfoo"));

        let slash_cs = PatternMatcher::new(Some("/bar/"));
        assert!(slash_cs.is_match("foobarbaz") && !slash_cs.is_match("BAR"));

        let invalid = PatternMatcher::new(Some("(unclosed"));
        assert_eq!(invalid.raw_pattern, "(unclosed");
        assert!(invalid.is_match("foo-bar") && !invalid.is_match("(unclosed"));

        let owned = PatternMatcher::new(Some(String::from("[0-9]+")));
        assert!(owned.is_match("123"));
    }

    #[test]
    fn pattern_matcher_unanchored() {
        assert!(PatternMatcher::new(Some("foo")).is_match("afoob"));
        assert!(PatternMatcher::new(Some("[a-z]+")).is_match("Abc"));
    }

    #[test]
    fn option_matcher_strings_upstream() {
        assert!(msr(&["bar"], json!("bar")));
        assert!(!msr(&["bar"], json!("/bar something")));
        assert!(msr(&["/bar something"], json!("/bar something")));
        assert!(msr(&["bar something/"], json!("bar something/")));
        assert!(!msr(&["bar something/"], json!("bar something//")));
        assert!(msr(&["foo", "bar"], json!("bar")));
        assert!(!msr(&["foo", "baz"], json!("bar")));
        assert!(msr(&["bar"], json!(["foo", "bar"])));
        assert!(!msr(&["bar"], json!(["foo", "baz"])));
        assert!(msr(&["foo", "baz"], json!(["foo", "bar"])));
        assert!(!msr(&["bar", "hooha"], json!(["foo", "baz"])));
    }

    #[test]
    fn option_matcher_regex_strings_upstream() {
        assert!(msr(&[".foo"], json!("/\\.foo$/")));
        assert!(msr(&["bar .foo"], json!("/\\.foo$/")));
        assert!(!msr(&["bar .foo bar"], json!("/\\.foo$/")));
        assert!(!msr(&["foo"], json!("/\\.foo$/")));
        assert!(msr(&[".foo", "bar"], json!("/\\.foo$/")));
        assert!(!msr(&["foo", "baz"], json!("/\\.foo$/")));
        assert!(msr(&[".foo"], json!(["/\\.foo$/", "/^bar/"])));
        assert!(msr(&["bar"], json!(["/\\.foo$/", "/^bar/"])));
        assert!(!msr(&["ebarz"], json!(["/\\.foo$/", "/^bar/"])));
        assert!(msr(&[".foo", "ebarz"], json!(["/\\.foo$/", "/^bar/"])));
        assert!(msr(&["bar", "foo"], json!(["/\\.foo$/", "/^bar/"])));
        assert!(!msr(&["ebarz", "foo"], json!(["/\\.foo$/", "/^bar/"])));
        assert!(!msr(&["foobar"], json!(["/FOO/"])));
        assert!(msr(&["FOOBAR"], json!(["/FOO/"])));
        assert!(!msr(&[".foo"], json!([])));
    }

    #[test]
    fn option_matcher_actual_regex_upstream() {
        let re = |p: &str| OptionMatcher::Regex(Regex::new(p).unwrap());
        let foo_end = [re(".foo$")];
        assert!(options_matches(&foo_end, ".foo"));
        assert!(options_matches(&foo_end, "bar .foo"));
        assert!(!options_matches(&foo_end, "bar .foo bar"));
        assert!(!options_matches(&foo_end, "foo"));

        let both = [re(".foo$"), re("^bar")];
        assert!([".foo", "ebarz"].iter().any(|i| options_matches(&both, i)));

        assert!(!options_matches(&[re("FOO")], "foobar"));
        assert!(options_matches(&[re("FOO")], "FOOBAR"));
    }

    #[test]
    fn option_matcher_parse_and_match() {
        assert!(matches!(OptionMatcher::parse("foo"), OptionMatcher::Exact(s) if s == "foo"));
        assert!(matches!(OptionMatcher::parse("/"), OptionMatcher::Exact(_)));
        assert!(matches!(
            OptionMatcher::parse("/foo"),
            OptionMatcher::Exact(_)
        ));
        assert!(matches!(OptionMatcher::parse(""), OptionMatcher::Exact(_)));
        assert!(matches!(
            OptionMatcher::parse("//"),
            OptionMatcher::Regex(_)
        ));
        assert!(matches!(
            OptionMatcher::parse("/foo/"),
            OptionMatcher::Regex(_)
        ));
        assert!(matches!(
            OptionMatcher::parse("/foo/i"),
            OptionMatcher::Regex(_)
        ));
        assert!(matches!(OptionMatcher::parse("/(/"), OptionMatcher::Exact(s) if s == "/(/"));

        let exact = OptionMatcher::parse("Foo");
        assert!(exact.is_match("Foo") && !exact.is_match("foo"));

        let matchers = parse_primary_option_matchers(&json!(["Foo", "/^bar/"]));
        assert!(options_matches(&matchers, "Foo"));
        assert!(options_matches(&matchers, "barx"));
        assert!(!options_matches(&matchers, "FOO"));
        assert!(!options_matches(&matchers, "BARX"));
        assert!(!options_matches(&[], "foo"));
    }

    #[test]
    fn option_matcher_only_accepts_supported_regex_flags() {
        // An unsupported flag keeps the whole input as a literal string.
        assert!(OptionMatcher::parse("/a/b").is_match("/a/b"));
        assert!(!OptionMatcher::parse("/a/b").is_match("a"));
        // `g` is accepted and ignored, so the input is a regex, not a literal.
        let global = OptionMatcher::parse("/a/g");
        assert!(matches!(global, OptionMatcher::Regex(_)));
        assert!(global.is_match("a"));
        assert!(!global.is_match("b"));
    }

    #[test]
    fn parse_primary_option_matchers_cases() {
        assert_eq!(parse_primary_option_matchers(&json!("a")).len(), 1);
        assert_eq!(
            parse_primary_option_matchers(&json!(["a", 1, null, "/b/"])).len(),
            2
        );
        assert!(parse_primary_option_matchers(&json!([])).is_empty());
        assert!(parse_primary_option_matchers(&json!([["a"]])).is_empty());
        assert!(parse_primary_option_matchers(&json!(true)).is_empty());
        assert!(parse_primary_option_matchers(&json!(1)).is_empty());
        assert!(parse_primary_option_matchers(&json!({"a": "b"})).is_empty());
        assert!(parse_primary_option_matchers(&Value::Null).is_empty());
    }

    #[test]
    fn parse_option_matchers_cases() {
        let sec = obj(json!({"ignore": ["a", "/b/"], "one": "x", "num": 1}));
        assert_eq!(parse_option_matchers(Some(&sec), "ignore").len(), 2);
        assert_eq!(parse_option_matchers(Some(&sec), "one").len(), 1);
        assert!(parse_option_matchers(Some(&sec), "num").is_empty());
        assert!(parse_option_matchers(Some(&sec), "missing").is_empty());
        assert!(parse_option_matchers(None, "ignore").is_empty());
    }

    #[test]
    fn options_matches_upstream() {
        assert!(opts_match(json!({"foo": "bar"}), "foo", "bar"));
        assert!(!opts_match(json!({"foo": "bar"}), "foo", "BAR"));
        assert!(!opts_match(json!("not an object"), "foo", "bar"));
        assert!(!opts_match(json!({"baz": "bar"}), "foo", "bar"));
        assert!(!opts_match(json!({"foo": "baz"}), "foo", "bar"));
        assert!(opts_match(json!({"foo": ["baz", "bar"]}), "foo", "bar"));
        assert!(!opts_match(json!({"foo": ["baz", "qux"]}), "foo", "bar"));
        assert!(opts_match(json!({"foo": "/\\.bar/"}), "foo", ".bar"));
        assert!(!opts_match(json!({"foo": "/\\.baz$/"}), "foo", ".bar"));
        assert!(!opts_match(json!({"foo": "/[a-z]+/"}), "foo", "BAR"));
        assert!(opts_match(json!({"foo": "/[A-Z]+/"}), "foo", "BAR"));
        assert!(opts_match(json!({"foo": "/[a-z]+/i"}), "foo", "BAR"));
        assert!(opts_match(json!({"foo": "/[A-Z]+/i"}), "foo", "bar"));
        assert!(opts_match(
            json!({"foo": ["/\\.bar$/", ".baz"]}),
            "foo",
            ".bar"
        ));
        assert!(opts_match(
            json!({"foo": ["/\\.bar$/", ".baz"]}),
            "foo",
            ".baz"
        ));
        assert!(!opts_match(
            json!({"foo": ["/\\.bar$/", "qux"]}),
            "foo",
            ".baz"
        ));
        assert!(!opts_match(json!({}), "foo", "bar"));
        assert!(!opts_match(json!({"foo": []}), "foo", "bar"));
    }

    #[test]
    fn secondary_has_flag_cases() {
        let sec =
            obj(json!({"ignore": ["comments", "after-comment"], "one": "first-nested", "num": 1}));
        assert!(secondary_has_flag(Some(&sec), "ignore", "comments"));
        assert!(secondary_has_flag(Some(&sec), "ignore", "after-comment"));
        assert!(!secondary_has_flag(Some(&sec), "ignore", "Comments"));
        assert!(!secondary_has_flag(Some(&sec), "ignore", "comment"));
        assert!(secondary_has_flag(Some(&sec), "one", "first-nested"));
        assert!(!secondary_has_flag(Some(&sec), "num", "1"));
        assert!(!secondary_has_flag(Some(&sec), "missing", "comments"));
        assert!(!secondary_has_flag(None, "ignore", "comments"));
    }

    #[test]
    fn secondary_str_list_cases() {
        let sec = obj(json!({"a": ["x", 1, "y", null], "b": "z", "c": true, "d": []}));
        assert_eq!(secondary_str_list(Some(&sec), "a"), ["x", "y"]);
        assert_eq!(secondary_str_list(Some(&sec), "b"), ["z"]);
        assert!(secondary_str_list(Some(&sec), "c").is_empty());
        assert!(secondary_str_list(Some(&sec), "d").is_empty());
        assert!(secondary_str_list(Some(&sec), "missing").is_empty());
        assert!(secondary_str_list(None, "a").is_empty());
    }

    #[test]
    fn secondary_bool_cases() {
        let sec = obj(json!({"t": true, "f": false, "s": "true", "n": 1}));
        assert_eq!(secondary_bool(Some(&sec), "t"), Some(true));
        assert_eq!(secondary_bool(Some(&sec), "f"), Some(false));
        assert_eq!(secondary_bool(Some(&sec), "s"), None);
        assert_eq!(secondary_bool(Some(&sec), "n"), None);
        assert_eq!(secondary_bool(Some(&sec), "missing"), None);
        assert_eq!(secondary_bool(None, "t"), None);
    }

    #[test]
    fn secondary_str_cases() {
        let sec = obj(json!({"s": "always", "e": "", "a": ["x"], "b": false}));
        assert_eq!(secondary_str(Some(&sec), "s"), Some("always"));
        assert_eq!(secondary_str(Some(&sec), "e"), Some(""));
        assert_eq!(secondary_str(Some(&sec), "a"), None);
        assert_eq!(secondary_str(Some(&sec), "b"), None);
        assert_eq!(secondary_str(Some(&sec), "missing"), None);
        assert_eq!(secondary_str(None, "s"), None);
    }

    #[test]
    fn contains_string_upstream() {
        assert_eq!(contains_string("bar", &json!("bar")), Some("bar"));
        assert_eq!(
            contains_string("foo bar something", &json!("bar")),
            Some("bar")
        );
        assert_eq!(contains_string("bar", &json!("foo")), None);
        assert_eq!(
            contains_string("/bar something", &json!("/bar")),
            Some("/bar")
        );
        assert_eq!(
            contains_string("bar something/", &json!("something/")),
            Some("something/")
        );
        assert_eq!(contains_string("/bar/", &json!("/bar/")), None);
        assert_eq!(contains_string("/bar/ something", &json!("/bar/")), None);
        assert_eq!(contains_string("bar", &json!("")), None);
        assert_eq!(contains_string("bar", &Value::Null), None);
        assert_eq!(contains_string("bar", &json!(["foo", "bar"])), Some("bar"));
        assert_eq!(
            contains_string("foo baz something", &json!(["bar", "baz"])),
            Some("baz")
        );
        assert_eq!(
            contains_string("foo bar", &json!(["bar", "foo"])),
            Some("bar")
        );
        assert_eq!(contains_string("bar", &json!(["foo", "baz"])), None);
        assert_eq!(contains_string("/bar/", &json!(["/bar/"])), None);
        assert_eq!(
            contains_string("/bar/ something", &json!(["/bar/", "foo"])),
            None
        );
        assert_eq!(contains_string("bar", &json!([])), None);
    }

    #[test]
    fn contains_string_extra() {
        assert_eq!(contains_string("bar", &json!(1)), None);
        assert_eq!(
            contains_string("bar", &json!([1, null, "", "ar"])),
            Some("ar")
        );
        assert_eq!(contains_string("bar", &json!([["b"]])), Some("b"));
        assert_eq!(contains_string("BAR", &json!("bar")), None);
        assert_eq!(contains_string("", &json!("a")), None);
        assert_eq!(contains_string("café", &json!("é")), Some("é"));
    }

    #[test]
    fn contains_string_regex_flags_are_literal() {
        assert_eq!(
            contains_string("x /bar/i y", &json!("/bar/i")),
            Some("/bar/i")
        );
    }

    #[test]
    fn parse_string_set_map_cases() {
        let sorted = |mut v: Vec<(String, Vec<String>)>| {
            v.sort();
            v
        };
        let primary =
            json!({"Font-Face": ["Font-Family", 1, "SRC"], "page": "Margin", "empty": [], "n": 2});
        assert_eq!(
            sorted(parse_string_set_map(&primary, None)),
            vec![
                (
                    "font-face".to_string(),
                    vec!["font-family".to_string(), "src".to_string()]
                ),
                ("page".to_string(), vec!["margin".to_string()]),
            ]
        );

        let sec = obj(json!({"Property": ["Syntax"]}));
        assert_eq!(
            parse_string_set_map(&json!(true), Some(&sec)),
            vec![("property".to_string(), vec!["syntax".to_string()])]
        );
        assert_eq!(
            parse_string_set_map(&json!({"a": "b"}), Some(&sec)).len(),
            1
        );
        assert_eq!(
            parse_string_set_map(&json!({"a": "b"}), Some(&sec))[0].0,
            "a"
        );
        assert!(parse_string_set_map(&json!({}), Some(&sec)).is_empty());
        assert!(parse_string_set_map(&json!(null), None).is_empty());
        assert!(parse_string_set_map(&json!(["a"]), None).is_empty());
    }
}
