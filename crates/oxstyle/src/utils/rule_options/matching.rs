//! String-or-regex matching.
//!
//! A pattern written in a config is either a plain string, compared with `===`,
//! or a regular expression written as `/source/` or `/source/i`. Nothing else is a
//! regular expression: `/source/g` is a literal string. Regular expressions are
//! unanchored and follow JavaScript syntax, hence `regress`.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use serde::Deserialize;
use serde::de::{self, Deserializer, SeqAccess, Visitor};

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
    ignore_case: bool,
    compiled: Arc<regress::Regex>,
}

/// A pattern that looked like a regular expression but did not compile.
///
/// Stylelint crashes here. oxstyle reports it as an invalid option instead.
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::str::FromStr;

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
                "input: {input:?}"
            );
        }
    }

    #[test]
    fn a_lone_slash_or_slash_i_is_an_empty_regex_that_matches_everything() {
        assert!(matches!(matcher("/"), Matcher::Regex(_)));
        assert!(matcher("/").is_match("anything"));
        assert!(matches!(matcher("/i"), Matcher::Regex(_)));
        assert!(matcher("/i").is_match("anything"));
    }

    #[test]
    fn an_empty_regex_matches_everything() {
        assert!(matches!(matcher("//"), Matcher::Regex(_)));
        assert!(matcher("//").is_match("anything"));
    }

    #[test]
    fn javascript_regex_features_work() {
        assert!(matcher(r"/^a(?=b)/").is_match("ab"));
        assert!(matcher(r"/\d{2,3}/").is_match("x123y"));
        assert!(!matcher(r"/\d{2,3}/").is_match("x1y"));
    }

    #[test]
    fn an_invalid_regex_is_an_error_not_a_panic() {
        let error = Matcher::parse("/(/").unwrap_err();
        assert!(error.to_string().contains("Invalid regular expression"));
    }

    #[test]
    fn from_str_is_parse() {
        assert!(Matcher::from_str("foo").is_ok());
        assert!(Matcher::from_str("/(/").is_err());
    }

    #[test]
    fn matchers_accept_one_string_or_an_array() {
        let one: Matchers = serde_json::from_value(json!("foo")).unwrap();
        assert_eq!(one.iter().filter(|m| m.is_match("foo")).count(), 1);
        let many: Matchers = serde_json::from_value(json!(["foo", "/^baz/"])).unwrap();
        assert_eq!(many.iter().count(), 2);
        assert!(many.iter().any(|m| m.is_match("baz")));
    }

    #[test]
    fn an_empty_array_matches_nothing() {
        let matchers: Matchers = serde_json::from_value(json!([])).unwrap();
        assert_eq!(matchers.iter().count(), 0);
        assert!(!matchers.is_falsy());
    }

    #[test]
    fn matchers_reject_other_types() {
        assert!(serde_json::from_value::<Matchers>(json!(1)).is_err());
        assert!(serde_json::from_value::<Matchers>(json!(null)).is_err());
    }

    #[test]
    fn an_invalid_regex_inside_matchers_fails_deserialization() {
        assert!(serde_json::from_value::<Matchers>(json!(["/(/"])).is_err());
    }

    #[test]
    fn only_a_bare_empty_string_is_falsy() {
        let bare: Matchers = serde_json::from_value(json!("")).unwrap();
        let array: Matchers = serde_json::from_value(json!([""])).unwrap();
        assert!(bare.is_falsy());
        assert!(!array.is_falsy());
    }
}
