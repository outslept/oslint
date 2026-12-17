//! String-or-regex matching and the option shapes that recur across rules.
//!
//! # Matchers
//!
//! A pattern written in a config is either a plain string, compared with `===`,
//! or a regular expression written as `/source/` or `/source/i`. Nothing else is a
//! regular expression: `/source/g` is a literal string. Regular expressions are
//! unanchored and follow JavaScript syntax, hence `regress`.
//!
//! A JSON config cannot hold a `RegExp` object (JavaScript configs are not supported,
//! D1), so there is no such form here.
//!
//! # Option matching
//!
//! The rule hands over the option property it wants to test, already typed, as an
//! `Option`: `None` means the option is absent. The value is always a `&str`.
//!
//! # Option shapes
//!
//! A rule declares its primary and secondary options as plain types that implement
//! `Deserialize`; [`Enabled`], [`NoSecondary`], [`Pattern`] and [`MatcherMap`] are the
//! building blocks that recur across Stylelint's rules.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use serde::Deserialize;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Unexpected, Visitor};

// ---------------------------------------------------------------------------
// Matchers
// ---------------------------------------------------------------------------

/// A single string-or-regex pattern from a config.
#[derive(Clone)]
pub(crate) enum Matcher {
    /// Matches a string equal to the contents.
    Literal(String),
    /// Matches a string containing a match of the expression.
    Regex(CompiledRegex),
}

/// A compiled `/source/` or `/source/i` pattern.
#[derive(Clone)]
pub(crate) struct CompiledRegex {
    source: String,
    /// The text as written in the config: `/source/` or `/source/i`.
    pattern: String,
    ignore_case: bool,
    compiled: Arc<regress::Regex>,
}

/// A pattern that looked like a regular expression but did not compile.
///
/// Stylelint crashes here. oslint reports it as an invalid option instead
/// (a documented difference).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MatcherError {
    pattern: String,
    reason: String,
}

impl fmt::Display for MatcherError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Invalid regular expression \"{}\": {}",
            self.pattern, self.reason
        )
    }
}

impl std::error::Error for MatcherError {}

/// A successful match, in the shape `matchesStringOrRegExp` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Match<'a> {
    /// The input that matched (`match` in Stylelint).
    pub(crate) value: &'a str,
    /// The pattern as written in the config, for example `/^a/i`, not the expression
    /// between the slashes.
    pub(crate) pattern: &'a str,
    /// The part of `value` the pattern matched: all of `value` for a literal.
    pub(crate) substring: &'a str,
}

impl Matcher {
    /// Interprets `input` the way `matchesStringOrRegExp` does.
    ///
    /// A string is a regular expression only if it starts with `/` and ends with
    /// `/` or `/i`. The body may be empty (`//` matches everything).
    ///
    /// # Errors
    ///
    /// Returns a [`MatcherError`] when `input` looks like a regular expression but does
    /// not compile.
    pub(crate) fn parse(input: &str) -> Result<Self, MatcherError> {
        let Some((source, ignore_case)) = regex_literal(input) else {
            return Ok(Self::Literal(input.to_owned()));
        };
        let flags = if ignore_case { "i" } else { "" };
        let compiled = regress::Regex::with_flags(source, flags).map_err(|error| MatcherError {
            pattern: input.to_owned(),
            reason: error.to_string(),
        })?;
        Ok(Self::Regex(CompiledRegex {
            source: source.to_owned(),
            pattern: input.to_owned(),
            ignore_case,
            compiled: Arc::new(compiled),
        }))
    }

    /// Whether `text` matches: equality for literals, an unanchored search for
    /// regular expressions.
    #[must_use]
    pub(crate) fn is_match(&self, text: &str) -> bool {
        match self {
            Self::Literal(expected) => expected == text,
            Self::Regex(regex) => regex.compiled.find(text).is_some(),
        }
    }

    /// `testAgainstStringOrRegExp`: the match of `text`, if any.
    ///
    /// The substring of a regular expression is the first match in `text`; the slice
    /// cannot fail because `regress` reports byte offsets of `text`.
    #[must_use]
    pub(crate) fn find<'a>(&'a self, text: &'a str) -> Option<Match<'a>> {
        match self {
            Self::Literal(expected) => (expected == text).then_some(Match {
                value: text,
                pattern: expected,
                substring: text,
            }),
            Self::Regex(regex) => {
                let found = regex.compiled.find(text)?;
                Some(Match {
                    value: text,
                    pattern: &regex.pattern,
                    substring: text.get(found.range()).unwrap_or_default(),
                })
            }
        }
    }
}

impl FromStr for Matcher {
    type Err = MatcherError;

    /// The same as [`Matcher::parse`].
    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Self::parse(input)
    }
}

/// Splits `/source/` or `/source/i` into the body and the case-insensitivity flag.
///
/// Mirrors `startsWith('/') && (endsWith('/') || endsWith('/i'))` followed by
/// `slice(1, -1)` or `slice(1, -2)`. `slice` clamps, so `/` and `/i` have an empty body
/// (the opening and the closing slash are the same character).
fn regex_literal(input: &str) -> Option<(&str, bool)> {
    if !input.starts_with('/') {
        return None;
    }
    let (rest, ignore_case) = if let Some(rest) = input.strip_suffix('/') {
        (rest, false)
    } else {
        (input.strip_suffix("/i")?, true)
    };
    Some((rest.strip_prefix('/').unwrap_or(""), ignore_case))
}

impl fmt::Debug for Matcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Literal(text) => f.debug_tuple("Literal").field(text).finish(),
            Self::Regex(regex) => {
                let flag = if regex.ignore_case { "i" } else { "" };
                write!(f, "Regex(/{}/{flag})", regex.source)
            }
        }
    }
}

impl<'de> Deserialize<'de> for Matcher {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(de::Error::custom)
    }
}

/// One or several [`Matcher`]s: Stylelint's `string | RegExp | Array<string | RegExp>`.
#[derive(Debug, Clone, Default)]
pub(crate) struct Matchers {
    matchers: Vec<Matcher>,
    /// The config held the empty string itself, not an array: falsy in JavaScript.
    falsy: bool,
}

impl Matchers {
    /// Whether any matcher accepts `text`.
    #[must_use]
    pub(crate) fn is_match(&self, text: &str) -> bool {
        self.matchers.iter().any(|matcher| matcher.is_match(text))
    }

    /// `matchesStringOrRegExp` for one input: the first matcher that accepts `text`.
    #[must_use]
    pub(crate) fn find<'a>(&'a self, text: &'a str) -> Option<Match<'a>> {
        self.matchers.iter().find_map(|matcher| matcher.find(text))
    }

    /// `matchesStringOrRegExp` for an array input: the first input, in order, that some
    /// matcher accepts, together with the first matcher that does.
    #[must_use]
    pub(crate) fn find_in<'a>(&'a self, inputs: &[&'a str]) -> Option<Match<'a>> {
        inputs.iter().find_map(|&text| self.find(text))
    }

    /// The matchers in config order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Matcher> {
        self.matchers.iter()
    }

    /// Whether JavaScript treats the config value as falsy: the empty string itself.
    ///
    /// `optionsMatches` skips a falsy option (`options[propertyName]`), so
    /// `{"ignoreX": ""}` ignores nothing while `[""]` is truthy and matches an empty
    /// input. `matchesStringOrRegExp` itself has no such check.
    #[must_use]
    pub(crate) fn is_falsy(&self) -> bool {
        self.falsy
    }

    /// Whether there are no matchers (an empty array in the config).
    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.matchers.is_empty()
    }
}

impl<'de> Deserialize<'de> for Matchers {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MatchersVisitor;

        impl<'de> Visitor<'de> for MatchersVisitor {
            type Value = Matchers;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string or an array of strings")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Matchers, E> {
                Matcher::parse(value)
                    .map(|matcher| Matchers {
                        matchers: vec![matcher],
                        falsy: value.is_empty(),
                    })
                    .map_err(E::custom)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Matchers, A::Error> {
                let mut matchers = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(matcher) = seq.next_element::<Matcher>()? {
                    matchers.push(matcher);
                }
                Ok(Matchers {
                    matchers,
                    falsy: false,
                })
            }
        }

        deserializer.deserialize_any(MatchersVisitor)
    }
}

// ---------------------------------------------------------------------------
// Option matching
// ---------------------------------------------------------------------------

/// Whether `input` matches the option.
///
/// A missing option, an empty array and the bare empty string match nothing: the last
/// one because `options[propertyName]` is falsy in JavaScript.
#[must_use]
pub(crate) fn options_matches(option: Option<&Matchers>, input: &str) -> bool {
    option.is_some_and(|matchers| !matchers.is_falsy() && matchers.is_match(input))
}

/// Whether some entry of the option has a key that matches `input_name` and a value
/// that matches `input_value`.
#[must_use]
pub(crate) fn options_matches_entry(
    option: Option<&MatcherMap<Matchers>>,
    input_name: &str,
    input_value: &str,
) -> bool {
    option.is_some_and(|map| {
        map.values_matching(input_name)
            .any(|patterns| patterns.is_match(input_value))
    })
}

// ---------------------------------------------------------------------------
// Option shapes
// ---------------------------------------------------------------------------

/// A primary option that must be exactly `true` (Stylelint's `possible: [true]`).
///
/// `false` never reaches this type in a real run: it is rejected earlier with
/// `OptionErrorKind::FalsePrimary`. It is still refused here so the type is sound
/// on its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Enabled;

impl<'de> Deserialize<'de> for Enabled {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if bool::deserialize(deserializer)? {
            Ok(Self)
        } else {
            Err(de::Error::invalid_value(Unexpected::Bool(false), &"true"))
        }
    }
}

/// The secondary options of a rule that declares none.
///
/// Stylelint does not validate a secondary object the rule never described, so
/// anything is accepted and ignored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct NoSecondary;

impl<'de> Deserialize<'de> for NoSecondary {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        IgnoredAny::deserialize(deserializer)?;
        Ok(Self)
    }
}

/// A regular expression given as a string and compiled with `new RegExp(source)`.
///
/// Unlike [`Matcher`], a leading and trailing `/` has no special meaning: the
/// whole string is the pattern. The search is unanchored.
#[derive(Clone)]
pub(crate) struct Pattern {
    source: String,
    compiled: Arc<regress::Regex>,
}

impl Pattern {
    /// Compiles `source` as a JavaScript regular expression without flags.
    ///
    /// # Errors
    ///
    /// Returns the `regress` error when `source` is not a valid regular expression.
    pub(crate) fn new(source: &str) -> Result<Self, regress::Error> {
        Ok(Self {
            source: source.to_owned(),
            compiled: Arc::new(regress::Regex::new(source)?),
        })
    }

    /// Whether `text` contains a match.
    #[must_use]
    pub(crate) fn is_match(&self, text: &str) -> bool {
        self.compiled.find(text).is_some()
    }

    /// The source text the pattern was built from, for messages.
    #[must_use]
    pub(crate) fn source(&self) -> &str {
        &self.source
    }
}

impl fmt::Debug for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Pattern").field(&self.source).finish()
    }
}

impl<'de> Deserialize<'de> for Pattern {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let source = String::deserialize(deserializer)?;
        Self::new(&source).map_err(|error| {
            de::Error::custom(format_args!(
                "invalid regular expression \"{source}\": {error}"
            ))
        })
    }
}

#[derive(Debug, Clone)]
struct Entry<V> {
    key: String,
    matcher: Matcher,
    value: V,
}

/// A config object whose keys are string-or-regex patterns, e.g.
/// `{"/^border/": ["solid"], "color": ["red"]}`.
///
/// Keys keep the order of the config. [`MatcherMap::get`] returns the value of
/// the first key that matches, which is what Stylelint does with
/// `Object.keys(map)`. A repeated key keeps its first position and the last value,
/// as in JavaScript.
#[derive(Debug, Clone)]
pub(crate) struct MatcherMap<V> {
    entries: Vec<Entry<V>>,
}

impl<V> Default for MatcherMap<V> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<V> MatcherMap<V> {
    /// The value of the first key whose matcher accepts `text`.
    #[must_use]
    pub(crate) fn get(&self, text: &str) -> Option<&V> {
        self.entries
            .iter()
            .find(|entry| entry.matcher.is_match(text))
            .map(|entry| &entry.value)
    }

    /// The values of every key whose matcher accepts `text`, in config order.
    ///
    /// `optionsMatchesEntry` needs this and not [`MatcherMap::get`]: it passes when some
    /// entry matches both the key and the value, so an earlier key that matches the name
    /// must not hide a later one.
    pub(crate) fn values_matching<'a>(&'a self, text: &'a str) -> impl Iterator<Item = &'a V> {
        self.entries
            .iter()
            .filter(move |entry| entry.matcher.is_match(text))
            .map(|entry| &entry.value)
    }

    /// Matchers and values in config order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&Matcher, &V)> {
        self.entries
            .iter()
            .map(|entry| (&entry.matcher, &entry.value))
    }

    /// Whether the object had no keys.
    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl<'de, V: Deserialize<'de>> Deserialize<'de> for MatcherMap<V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MapVisitor<V>(std::marker::PhantomData<V>);

        impl<'de, V: Deserialize<'de>> Visitor<'de> for MapVisitor<V> {
            type Value = MatcherMap<V>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<MatcherMap<V>, A::Error> {
                let mut entries: Vec<Entry<V>> = Vec::with_capacity(map.size_hint().unwrap_or(0));
                while let Some(key) = map.next_key::<String>()? {
                    let matcher = Matcher::parse(&key).map_err(de::Error::custom)?;
                    let value = map.next_value::<V>()?;
                    match entries.iter_mut().find(|entry| entry.key == key) {
                        Some(existing) => existing.value = value,
                        None => entries.push(Entry {
                            key,
                            matcher,
                            value,
                        }),
                    }
                }
                Ok(MatcherMap { entries })
            }
        }

        deserializer.deserialize_map(MapVisitor(std::marker::PhantomData))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod matcher {
        use serde_json::json;

        use super::super::{Matcher, Matchers};

        fn matcher(input: &str) -> Matcher {
            Matcher::parse(input).unwrap()
        }

        #[test]
        fn a_plain_string_is_compared_for_equality() {
            let m = matcher("foo");
            assert!(m.is_match("foo"));
            assert!(!m.is_match("foobar"));
            assert!(!m.is_match("Foo"));
        }

        #[test]
        fn a_slashed_string_is_an_unanchored_regex() {
            let m = matcher("/^foo/");
            assert!(m.is_match("foobar"));
            assert!(!m.is_match("barfoo"));
            let unanchored = matcher("/oo/");
            assert!(unanchored.is_match("xxfooxx"));
        }

        #[test]
        fn the_i_flag_ignores_case() {
            let m = matcher("/^foo$/i");
            assert!(m.is_match("FOO"));
            assert!(!matcher("/^foo$/").is_match("FOO"));
        }

        #[test]
        fn other_flags_make_a_literal_string() {
            let m = matcher("/x/g");
            assert!(matches!(m, Matcher::Literal(_)));
            assert!(m.is_match("/x/g"));
            assert!(!m.is_match("x"));
        }

        #[test]
        fn a_missing_slash_at_either_end_is_a_literal() {
            for input in ["", "foo", "/foo", "foo/", "foo/i"] {
                assert!(
                    matches!(matcher(input), Matcher::Literal(_)),
                    "{input:?} must be a literal"
                );
            }
        }

        #[test]
        fn a_lone_slash_or_slash_i_is_an_empty_regex_that_matches_everything() {
            for input in ["/", "/i", "//i"] {
                let m = matcher(input);
                assert!(matches!(m, Matcher::Regex(_)), "{input:?} must be a regex");
                assert!(m.is_match("anything"), "{input:?} must match text");
                assert!(m.is_match(""), "{input:?} must match the empty string");
            }
        }

        #[test]
        fn an_empty_regex_matches_everything() {
            assert!(matcher("//").is_match("anything"));
            assert!(matcher("//").is_match(""));
        }

        #[test]
        fn javascript_regex_features_work() {
            let m = matcher("/^(?!foo)bar/");
            assert!(m.is_match("bar"));
            assert!(!m.is_match("foobar"));
        }

        #[test]
        fn an_invalid_regex_is_an_error_not_a_panic() {
            let error = Matcher::parse("/(/").unwrap_err();
            assert!(
                error
                    .to_string()
                    .starts_with("Invalid regular expression \"/(/\": ")
            );
        }

        #[test]
        fn from_str_is_parse() {
            let regex: Matcher = "/^a/i".parse().unwrap();
            assert!(regex.is_match("ABC"));
            assert!("/(/".parse::<Matcher>().is_err());
        }

        #[test]
        fn matchers_accept_one_string_or_an_array() {
            let one: Matchers = serde_json::from_value(json!("/^a/")).unwrap();
            assert!(one.is_match("abc"));
            assert!(!one.is_match("cba"));

            let many: Matchers = serde_json::from_value(json!(["x", "/^y/i"])).unwrap();
            assert!(many.is_match("x"));
            assert!(many.is_match("YES"));
            assert!(!many.is_match("no"));
            assert_eq!(many.iter().count(), 2);
        }

        #[test]
        fn an_empty_array_matches_nothing() {
            let none: Matchers = serde_json::from_value(json!([])).unwrap();
            assert!(none.is_empty());
            assert!(!none.is_match("anything"));
        }

        #[test]
        fn matchers_reject_other_types() {
            assert!(serde_json::from_value::<Matchers>(json!(5)).is_err());
            assert!(serde_json::from_value::<Matchers>(json!(["a", 5])).is_err());
            assert!(serde_json::from_value::<Matchers>(json!({"a": 1})).is_err());
        }

        #[test]
        fn an_invalid_regex_inside_matchers_fails_deserialization() {
            assert!(serde_json::from_value::<Matchers>(json!(["ok", "/(/"])).is_err());
        }

        type Found = Option<[String; 3]>;

        fn matchers(patterns: &[&str]) -> Matchers {
            Matchers {
                matchers: patterns.iter().map(|pattern| matcher(pattern)).collect(),
                falsy: false,
            }
        }

        /// `matchesStringOrRegExp(input, comparison)` with both sides as arrays; a single
        /// string is the same as an array of one.
        fn found(input: &[&str], comparison: &[&str]) -> Found {
            matchers(comparison).find_in(input).map(|found| {
                [
                    found.value.to_owned(),
                    found.pattern.to_owned(),
                    found.substring.to_owned(),
                ]
            })
        }

        fn hit(value: &str, pattern: &str, substring: &str) -> Found {
            Some([value.to_owned(), pattern.to_owned(), substring.to_owned()])
        }

        #[test]
        fn matches_string_or_regexp_comparing_with_string_comparison_values() {
            assert_eq!(found(&["bar"], &["bar"]), hit("bar", "bar", "bar"));
            assert_eq!(found(&["bar"], &["/bar something"]), None);
            assert_eq!(
                found(&["/bar something"], &["/bar something"]),
                hit("/bar something", "/bar something", "/bar something")
            );
            assert_eq!(
                found(&["bar something/"], &["bar something/"]),
                hit("bar something/", "bar something/", "bar something/")
            );
            assert_eq!(found(&["bar something/"], &["bar something//"]), None);
            assert_eq!(found(&["foo", "bar"], &["bar"]), hit("bar", "bar", "bar"));
            assert_eq!(found(&["foo", "baz"], &["bar"]), None);
            assert_eq!(found(&["bar"], &["foo", "bar"]), hit("bar", "bar", "bar"));
            assert_eq!(found(&["bar"], &["foo", "baz"]), None);
            assert_eq!(
                found(&["foo", "baz"], &["foo", "bar"]),
                hit("foo", "foo", "foo")
            );
            assert_eq!(found(&["bar", "hooha"], &["foo", "baz"]), None);
        }

        #[test]
        fn matches_string_or_regexp_comparing_with_a_regexp_comparison_value() {
            assert_eq!(
                found(&[".foo"], &["/\\.foo$/"]),
                hit(".foo", "/\\.foo$/", ".foo")
            );
            assert_eq!(
                found(&["bar .foo"], &["/\\.foo$/"]),
                hit("bar .foo", "/\\.foo$/", ".foo")
            );
            assert_eq!(found(&["bar .foo bar"], &["/\\.foo$/"]), None);
            assert_eq!(found(&["foo"], &["/\\.foo$/"]), None);
            assert_eq!(
                found(&[".foo", "bar"], &["/\\.foo$/"]),
                hit(".foo", "/\\.foo$/", ".foo")
            );
            assert_eq!(found(&["foo", "baz"], &["/\\.foo$/"]), None);
            assert_eq!(
                found(&[".foo"], &["/\\.foo$/", "/^bar/"]),
                hit(".foo", "/\\.foo$/", ".foo")
            );
            assert_eq!(
                found(&["bar"], &["/\\.foo$/", "/^bar/"]),
                hit("bar", "/^bar/", "bar")
            );
            assert_eq!(found(&["ebarz"], &["/\\.foo$/", "/^bar/"]), None);
            assert_eq!(
                found(&[".foo", "ebarz"], &["/\\.foo$/", "/^bar/"]),
                hit(".foo", "/\\.foo$/", ".foo")
            );
            assert_eq!(
                found(&["bar", "foo"], &["/\\.foo$/", "/^bar/"]),
                hit("bar", "/^bar/", "bar")
            );
            assert_eq!(found(&["ebarz", "foo"], &["/\\.foo$/", "/^bar/"]), None);
            assert_eq!(found(&["foobar"], &["/FOO/"]), None);
            assert_eq!(
                found(&["FOOBAR"], &["/FOO/"]),
                hit("FOOBAR", "/FOO/", "FOO")
            );
        }

        #[test]
        fn matches_string_or_regexp_comparing_with_an_empty_array() {
            assert_eq!(found(&[".foo"], &[]), None);
        }

        #[test]
        fn the_pattern_of_a_match_is_the_text_written_in_the_config() {
            assert_eq!(found(&["FOO"], &["/foo/i"]), hit("FOO", "/foo/i", "FOO"));
            assert_eq!(found(&["anything"], &["/"]), hit("anything", "/", ""));
            assert_eq!(found(&["ab"], &["//"]), hit("ab", "//", ""));
        }

        #[test]
        fn the_substring_after_multibyte_text_is_cut_at_byte_offsets() {
            assert_eq!(
                found(&["\u{e9}.foo"], &["/\\.foo$/"]),
                hit("\u{e9}.foo", "/\\.foo$/", ".foo")
            );
            assert_eq!(
                found(&["\u{1F600} bar"], &["/b.r/"]),
                hit("\u{1F600} bar", "/b.r/", "bar")
            );
        }

        #[test]
        fn a_single_matcher_finds_the_first_match_in_the_text() {
            let b_run = matcher("/b+/");
            let found = b_run.find("abbcb").unwrap();
            assert_eq!(found.value, "abbcb");
            assert_eq!(found.pattern, "/b+/");
            assert_eq!(found.substring, "bb");
            assert_eq!(b_run.find("xyz"), None);
        }
    }

    mod options_matching {
        use serde_json::{Value, json};

        use super::super::{MatcherMap, Matchers, options_matches, options_matches_entry};

        /// `optionsMatches(options, property, input)`.
        fn matches(options: &Value, property: &str, input: &str) -> bool {
            let option = options
                .get(property)
                .map(|value| serde_json::from_value::<Matchers>(value.clone()).unwrap());
            options_matches(option.as_ref(), input)
        }

        /// `optionsMatchesEntry(options, property, name, value)`.
        fn entry_matches(options: &Value, property: &str, name: &str, value: &str) -> bool {
            let option = options.get(property).map(|value| {
                serde_json::from_value::<MatcherMap<Matchers>>(value.clone()).unwrap()
            });
            options_matches_entry(option.as_ref(), name, value)
        }

        // The cases with a number as input (`optionsMatches({ foo: '100' }, 'foo', 100)` and
        // `optionsMatchesEntry` with `inputName 1` or `inputValue 2`) have no counterpart:
        // the input is a `&str`.

        #[test]
        fn options_matches_compares_with_a_string() {
            assert!(matches(&json!({ "foo": "bar" }), "foo", "bar"));
            assert!(!matches(&json!({ "foo": "bar" }), "foo", "BAR"));
            assert!(!matches(&json!({ "baz": "bar" }), "foo", "bar"));
            assert!(!matches(&json!({ "foo": "baz" }), "foo", "bar"));
        }

        #[test]
        fn options_matches_compares_with_an_array_of_strings() {
            assert!(matches(&json!({ "foo": ["baz", "bar"] }), "foo", "bar"));
            assert!(!matches(&json!({ "foo": ["baz", "qux"] }), "foo", "bar"));
        }

        #[test]
        fn options_matches_compares_with_regular_expressions() {
            assert!(matches(&json!({ "foo": "/\\.bar/" }), "foo", ".bar"));
            assert!(!matches(&json!({ "foo": "/\\.baz$/" }), "foo", ".bar"));
            assert!(!matches(&json!({ "foo": "/[a-z]+/" }), "foo", "BAR"));
            assert!(matches(&json!({ "foo": "/[A-Z]+/" }), "foo", "BAR"));
            assert!(matches(&json!({ "foo": "/[a-z]+/i" }), "foo", "BAR"));
            assert!(matches(&json!({ "foo": "/[A-Z]+/i" }), "foo", "bar"));
            let mixed = json!({ "foo": ["/\\.bar$/", ".baz"] });
            assert!(matches(&mixed, "foo", ".bar"));
            assert!(matches(&mixed, "foo", ".baz"));
            let no_match = json!({ "foo": ["/\\.bar$/", "qux"] });
            assert!(!matches(&no_match, "foo", ".baz"));
        }

        #[test]
        fn options_matches_without_a_usable_option() {
            assert!(!matches(&json!("not an object"), "foo", "bar"));
            assert!(!matches(&json!({}), "foo", "bar"));
            assert!(!matches(&json!({ "foo": [] }), "foo", "bar"));
            assert!(!options_matches(None, "bar"));
        }

        #[test]
        fn options_matches_skips_an_option_that_is_the_empty_string() {
            assert!(!matches(&json!({ "foo": "" }), "foo", ""));
            assert!(matches(&json!({ "foo": [""] }), "foo", ""));
            assert!(!matches(&json!({ "foo": [""] }), "foo", "bar"));
        }

        #[test]
        fn only_a_bare_empty_string_is_falsy() {
            let bare: Matchers = serde_json::from_value(json!("")).unwrap();
            let in_array: Matchers = serde_json::from_value(json!([""])).unwrap();
            let empty_array: Matchers = serde_json::from_value(json!([])).unwrap();
            assert!(bare.is_falsy());
            assert!(!in_array.is_falsy());
            assert!(!empty_array.is_falsy());
            // `matchesStringOrRegExp` has no truthiness check: `'' === ''`.
            assert!(bare.is_match(""));
        }

        #[test]
        fn options_matches_entry_compares_name_and_value() {
            let options = json!({ "foo": { "bar": "baz" } });
            assert!(entry_matches(&options, "foo", "bar", "baz"));
            assert!(!entry_matches(&options, "foo", "bar", "qux"));
        }

        #[test]
        fn options_matches_entry_compares_with_an_array_of_values() {
            let options = json!({ "foo": { "bar": ["baz", "qux"] } });
            assert!(entry_matches(&options, "foo", "bar", "qux"));
            assert!(!entry_matches(&options, "foo", "bar", "nope"));
        }

        #[test]
        fn options_matches_entry_compares_with_regular_expressions() {
            let regex_name = json!({ "foo": { "/^ba/": "baz" } });
            assert!(entry_matches(&regex_name, "foo", "bar", "baz"));
            let regex_value = json!({ "foo": { "bar": "/^ba/" } });
            assert!(entry_matches(&regex_value, "foo", "bar", "baz"));
            let neither = json!({ "foo": { "/^ba/": "/^qux/" } });
            assert!(!entry_matches(&neither, "foo", "bar", "baz"));
        }

        #[test]
        fn options_matches_entry_passes_when_any_entry_matches_both() {
            let options = json!({ "foo": { "/^ba/": "baz", "bar": "qux" } });
            assert!(entry_matches(&options, "foo", "bar", "baz"));
            assert!(entry_matches(&options, "foo", "bar", "qux"));
        }

        #[test]
        fn options_matches_entry_without_a_usable_option() {
            assert!(!entry_matches(&json!({}), "foo", "bar", "baz"));
            assert!(!entry_matches(&Value::Null, "foo", "bar", "baz"));
            assert!(!options_matches_entry(None, "bar", "baz"));
        }
    }

    mod shapes {
        use serde_json::json;

        use super::super::{Enabled, MatcherMap, NoSecondary, Pattern};

        #[test]
        fn enabled_accepts_only_true() {
            assert_eq!(
                serde_json::from_value::<Enabled>(json!(true)).unwrap(),
                Enabled
            );
            assert!(serde_json::from_value::<Enabled>(json!(false)).is_err());
            assert!(serde_json::from_value::<Enabled>(json!("true")).is_err());
            assert!(serde_json::from_value::<Enabled>(json!(1)).is_err());
        }

        #[test]
        fn no_secondary_accepts_anything() {
            for value in [json!(null), json!(1), json!("x"), json!({"typo": [1, 2]})] {
                assert_eq!(
                    serde_json::from_value::<NoSecondary>(value).unwrap(),
                    NoSecondary
                );
            }
        }

        #[test]
        fn a_pattern_is_an_unanchored_regex_source() {
            let pattern: Pattern = serde_json::from_value(json!("^foo-")).unwrap();
            assert!(pattern.is_match("foo-bar"));
            assert!(!pattern.is_match("a-foo-bar"));
            assert_eq!(pattern.source(), "^foo-");
            let unanchored: Pattern = serde_json::from_value(json!("oo")).unwrap();
            assert!(unanchored.is_match("xxfooxx"));
        }

        #[test]
        fn slashes_in_a_pattern_are_literal() {
            let pattern: Pattern = serde_json::from_value(json!("/a/")).unwrap();
            assert!(pattern.is_match("x/a/y"));
            assert!(!pattern.is_match("a"));
        }

        #[test]
        fn a_pattern_rejects_bad_input() {
            assert!(serde_json::from_value::<Pattern>(json!("(")).is_err());
            assert!(serde_json::from_value::<Pattern>(json!(5)).is_err());
            assert!(serde_json::from_value::<Pattern>(json!(["a"])).is_err());
        }

        #[test]
        fn a_matcher_map_returns_the_first_matching_key() {
            let map: MatcherMap<Vec<String>> = serde_json::from_str(
                r#"{ "/^border/": ["solid"], "border-top": ["dashed"], "color": ["red"] }"#,
            )
            .unwrap();
            assert_eq!(map.get("border-top"), Some(&vec!["solid".to_owned()]));
            assert_eq!(map.get("color"), Some(&vec!["red".to_owned()]));
            assert_eq!(map.get("margin"), None);
            assert_eq!(map.iter().count(), 3);
        }

        #[test]
        fn a_repeated_key_keeps_its_position_and_the_last_value() {
            let map: MatcherMap<u32> =
                serde_json::from_str(r#"{ "a": 1, "/a/": 2, "a": 3 }"#).unwrap();
            let values: Vec<u32> = map.iter().map(|(_, value)| *value).collect();
            assert_eq!(values, [3, 2]);
            assert_eq!(map.get("a"), Some(&3));
        }

        #[test]
        fn a_matcher_map_rejects_bad_input() {
            assert!(serde_json::from_str::<MatcherMap<u32>>(r#"{ "/(/": 1 }"#).is_err());
            assert!(serde_json::from_str::<MatcherMap<u32>>(r#"{ "a": "x" }"#).is_err());
            assert!(serde_json::from_str::<MatcherMap<u32>>("[1]").is_err());
        }

        #[test]
        fn values_matching_returns_every_entry_whose_key_matches() {
            let map: MatcherMap<u32> =
                serde_json::from_str(r#"{ "/^ba/": 1, "bar": 2, "x": 3 }"#).unwrap();
            let values: Vec<u32> = map.values_matching("bar").copied().collect();
            assert_eq!(values, [1, 2]);
            assert_eq!(map.values_matching("nope").count(), 0);
        }

        #[test]
        fn an_empty_matcher_map_matches_nothing() {
            let map: MatcherMap<u32> = serde_json::from_str("{}").unwrap();
            assert!(map.is_empty());
            assert_eq!(map.get("a"), None);
        }
    }
}
