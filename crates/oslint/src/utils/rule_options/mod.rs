//! Rule option plumbing.
//!
//! * [`normalize`] splits a raw rule setting into its primary and secondary options;
//!   [`PrimaryKind`] says whether the primary option may be an array.
//! * [`OptionError`] carries the messages added to `invalidOptionWarnings`.
//! * [`validate_options`] validates an option description; [`Validation`] is the
//!   result.
//! * [`Matcher`] matches strings and slash-delimited regular expressions.
//! * [`unknown_rule_message`] builds the `Unknown rule` message.
//! * [`is_string`] and the other predicates of the `value` module check JSON values.
//! * [`object_with_props`] and [`object_with_array_props`] validate objects whose
//!   values share a validator.
//! * [`options_matches`] and [`options_matches_entry`] match options against text or
//!   a key/value pair.
//! * [`Enabled`], [`NoSecondary`], [`Pattern`] and [`MatcherMap`] are option shapes
//!   that recur across rules.
//!
//! Nothing here knows about individual rules; rule configuration builds on it.
//!
//! Layout:
//!
//! * `value`: JSON printing, key order and type predicates.
//! * `validate`: errors, normalization, object validators and option validation.
//! * `matching`: string-or-regex matchers, option matching and the shared option shapes.
//! * `unknown_rule`: known rule names and the `Unknown rule` message.

mod matching;
mod unknown_rule;
mod validate;
mod value;

pub(crate) use matching::{
    Enabled, Match, Matcher, MatcherError, MatcherMap, Matchers, NoSecondary, Pattern,
    options_matches, options_matches_entry,
};
pub(crate) use unknown_rule::unknown_rule_message;
pub(crate) use validate::{
    Normalized, OptionDescription, OptionError, OptionErrorKind, Possibility, Possible,
    PrimaryKind, Validation, normalize, object_with_array_props, object_with_props,
    validate_options,
};
pub(crate) use value::{
    is_boolean, is_nullish, is_number, is_object, is_plain_object, is_regexp, is_string,
};
