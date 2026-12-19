//! Turns `oxstyle-` and Stylelint-compatible `stylelint-` configuration comments into
//! per-rule disabled line ranges.
//!
//! A custom `configurationComment` replaces the built-in pair rather than adding to it.
//! `crate::lint::disable` is the in-crate caller: it adapts oxc comments and records what
//! each directive suppressed.

mod assign;

use std::fmt;

pub(crate) use assign::{DisableComment, DisabledRanges, RULE_NAME_ALL, assign_disabled_ranges};

/// The ordering mistake a configuration comment made, without its position.
///
/// The variants mirror the four errors Stylelint throws out of its assigner. Rule
/// names are compared exactly, after the comment's rule list has been trimmed:
/// no case folding, no wildcard expansion, no vendor-prefix matching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DisableErrorKind {
    /// A disabling command hit an `all` range that was already open.
    ///
    /// Raised by a `-disable` that names no rule (or names `all`), and by any
    /// `-disable-line` or `-disable-next-line`, named or not, while everything is
    /// disabled.
    AllAlreadyOpen,
    /// A disabling command named a rule whose last range was still open.
    ///
    /// The payload is the rule name as the comment spelled it.
    RuleAlreadyOpen(String),
    /// An `-enable` covering `all` while no range was open at all.
    NoOpenRange,
    /// An `-enable` named a rule that had nothing to close and nothing to inherit.
    ///
    /// A rule with no entry of its own inherits the open `all` range instead of
    /// failing, so this is raised only when `all` is closed too.
    RuleNotOpen(String),
}

/// A configuration comment that broke an ordering rule, and where it was found.
///
/// [`Display`](fmt::Display) renders Stylelint's message for the kind; the
/// position is carried separately, so the caller decides how to attach the file
/// and the line. Assignment stops at the first bad comment, so a file produces at
/// most one of these.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DisableError {
    kind: DisableErrorKind,
    offset: u32,
}

impl DisableError {
    /// Creates an error of `kind` for the comment starting at byte `offset`.
    ///
    /// `offset` is a 0-based byte offset into the source text, not a line number,
    /// and it is stored as given.
    #[must_use]
    pub(crate) fn new(kind: DisableErrorKind, offset: u32) -> Self {
        Self { kind, offset }
    }

    /// The ordering mistake that aborted the file.
    #[must_use]
    #[cfg(test)]
    pub(crate) fn kind(&self) -> &DisableErrorKind {
        &self.kind
    }

    /// Byte offset of the offending comment, as passed to [`Self::new`].
    ///
    /// 0-based and measured in UTF-8 bytes; the line numbers in disabled ranges
    /// are 1-based.
    #[must_use]
    #[cfg(test)]
    pub(crate) fn offset(&self) -> u32 {
        self.offset
    }
}

// The texts are Stylelint's, kept verbatim: user-facing output and the ported
// tests both compare against them, and Stylelint's own docs quote them.
impl fmt::Display for DisableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            DisableErrorKind::AllAlreadyOpen => f.write_str("All rules have already been disabled"),
            DisableErrorKind::RuleAlreadyOpen(rule) => {
                write!(f, "\"{rule}\" has already been disabled")
            }
            DisableErrorKind::NoOpenRange => f.write_str("No rules have been disabled"),
            DisableErrorKind::RuleNotOpen(rule) => {
                write!(f, "\"{rule}\" has not been disabled")
            }
        }
    }
}

impl std::error::Error for DisableError {}

/// `-disable`: starts a disabled range.
pub(crate) const DISABLE_COMMAND: &str = "-disable";
/// `-disable-line`: disables the line the comment is on.
pub(crate) const DISABLE_LINE_COMMAND: &str = "-disable-line";
/// `-disable-next-line`: disables the line after the comment.
pub(crate) const DISABLE_NEXT_LINE_COMMAND: &str = "-disable-next-line";
/// `-enable`: ends a disabled range.
pub(crate) const ENABLE_COMMAND: &str = "-enable";

const ALL_COMMANDS: [&str; 4] = [
    DISABLE_COMMAND,
    DISABLE_LINE_COMMAND,
    DISABLE_NEXT_LINE_COMMAND,
    ENABLE_COMMAND,
];

/// The primary prefix, as in `/* oxstyle-disable */`.
pub(crate) const OXSTYLE_CONFIGURATION_COMMENT: &str = "oxstyle";
/// The Stylelint prefix still accepted for compatibility, as in `/* stylelint-disable */`.
pub(crate) const STYLELINT_CONFIGURATION_COMMENT: &str = "stylelint";

/// The prefixes accepted when the configuration names none, primary first.
pub(crate) const DEFAULT_CONFIGURATION_COMMENTS: &[&str] = &[
    OXSTYLE_CONFIGURATION_COMMENT,
    STYLELINT_CONFIGURATION_COMMENT,
];

/// JavaScript's `\s`.
///
/// Differs from [`char::is_whitespace`]: JavaScript counts U+FEFF and does not
/// count U+0085.
pub(super) fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// Trims whitespace the way JavaScript's `String.prototype.trim` does.
///
/// Stylelint relies on `trim()`, and JavaScript and Rust disagree on two
/// characters, so this must not be replaced with [`str::trim`].
#[must_use]
pub(crate) fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_whitespace)
}

/// Extracts the command from the text of a comment.
///
/// Takes the first whitespace-delimited word and removes the **first occurrence**
/// of `prefix` from it, wherever it is, as `String.prototype.replace` does. The
/// text must already be trimmed the way PostCSS trims `comment.text`.
#[cfg(test)]
#[must_use]
pub(crate) fn extract_configuration_comment(text: &str, prefix: &str) -> String {
    let command = text.split(is_js_whitespace).next().unwrap_or_default();
    match command.split_once(prefix) {
        Some((before, after)) => [before, after].concat(),
        None => command.to_owned(),
    }
}

/// Recognizes one of the four command words without allocating a `String`.
fn configuration_command(text: &str, prefix: &str) -> Option<&'static str> {
    let command = text.split(is_js_whitespace).next().unwrap_or_default();
    let (before, after) = command.split_once(prefix).unwrap_or(("", command));
    let total = before.len() + after.len();
    ALL_COMMANDS.iter().copied().find(|known| {
        known.len() == total
            && known.as_bytes().starts_with(before.as_bytes())
            && known.as_bytes()[before.len()..] == *after.as_bytes()
    })
}

/// A configuration comment found in the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConfigurationComment<'p> {
    /// One of the four command constants.
    pub(crate) command: &'static str,
    /// The entry of `prefixes` that was cut out of the comment's first word.
    pub(crate) prefix: &'p str,
}

/// Finds a configuration comment in `text`, trying `prefixes` in order.
///
/// The first prefix that yields one of the four commands wins, and it is returned
/// along with the command: the length of the two together is where the rule list
/// starts in the comment text. Text that matches no prefix is an ordinary
/// comment.
#[must_use]
pub(crate) fn match_configuration_comment<'p>(
    text: &str,
    prefixes: &[&'p str],
) -> Option<ConfigurationComment<'p>> {
    if text.is_empty() {
        return None;
    }
    prefixes.iter().find_map(|&prefix| {
        configuration_command(text, prefix).map(|command| ConfigurationComment { command, prefix })
    })
}

/// Whether the comment text is a configuration comment for any of `prefixes`.
#[must_use]
pub(crate) fn is_configuration_comment(text: &str, prefixes: &[&str]) -> bool {
    match_configuration_comment(text, prefixes).is_some()
}

/// The full command word, e.g. `stylelint-disable-line`.
#[cfg(test)]
#[must_use]
pub(crate) fn get_configuration_comment(command: &str, prefix: &str) -> String {
    format!("{prefix}{command}")
}

#[cfg(test)]
mod error_tests {
    use super::*;

    fn text(kind: DisableErrorKind) -> String {
        DisableError::new(kind, 7).to_string()
    }

    #[test]
    fn each_kind_has_its_stylelint_text() {
        assert_eq!(
            text(DisableErrorKind::AllAlreadyOpen),
            "All rules have already been disabled"
        );
        assert_eq!(
            text(DisableErrorKind::RuleAlreadyOpen("a".into())),
            "\"a\" has already been disabled"
        );
        assert_eq!(
            text(DisableErrorKind::NoOpenRange),
            "No rules have been disabled"
        );
        assert_eq!(
            text(DisableErrorKind::RuleNotOpen("a".into())),
            "\"a\" has not been disabled"
        );
    }

    #[test]
    fn the_offset_is_kept() {
        assert_eq!(
            DisableError::new(DisableErrorKind::NoOpenRange, 7).offset(),
            7
        );
    }
}

#[cfg(test)]
mod configuration_comment_tests {
    use super::*;

    const P: &str = STYLELINT_CONFIGURATION_COMMENT;

    #[test]
    fn the_four_commands_are_configuration_comments() {
        for text in [
            "stylelint-disable",
            "stylelint-disable-line",
            "stylelint-disable-next-line",
            "stylelint-enable",
        ] {
            assert!(is_configuration_comment(text, &[P]), "{text:?}");
        }
    }

    #[test]
    fn the_oxstyle_prefix_is_accepted_and_stylelint_remains_a_fallback() {
        for text in [
            "oxstyle-disable",
            "oxstyle-disable-line",
            "oxstyle-disable-next-line",
            "oxstyle-enable",
            "stylelint-disable",
            "stylelint-disable-line",
            "stylelint-disable-next-line",
            "stylelint-enable",
        ] {
            assert!(
                is_configuration_comment(text, DEFAULT_CONFIGURATION_COMMENTS),
                "{text:?}"
            );
        }
    }

    #[test]
    fn the_matched_prefix_is_reported_back() {
        assert_eq!(
            match_configuration_comment("oxstyle-disable a", DEFAULT_CONFIGURATION_COMMENTS),
            Some(ConfigurationComment {
                command: "-disable",
                prefix: "oxstyle",
            })
        );
        assert_eq!(
            match_configuration_comment("stylelint-enable a", DEFAULT_CONFIGURATION_COMMENTS),
            Some(ConfigurationComment {
                command: "-enable",
                prefix: "stylelint",
            })
        );
        // A prefix that was not passed in does not match.
        assert_eq!(match_configuration_comment("oxstyle-disable a", &[P]), None);
        // The first prefix that yields a command wins.
        assert_eq!(
            match_configuration_comment("-disablestylelint", DEFAULT_CONFIGURATION_COMMENTS)
                .map(|found| found.prefix),
            Some("stylelint")
        );
    }

    #[test]
    fn only_the_first_word_counts() {
        assert!(is_configuration_comment(
            "stylelint-disable-line foo, bar -- why",
            &[P]
        ));
        assert!(is_configuration_comment("stylelint-disable\nfoo", &[P]));
        assert!(is_configuration_comment("stylelint-disable\tfoo", &[P]));
        assert_eq!(
            extract_configuration_comment("stylelint-disable-line foo", P),
            "-disable-line"
        );
    }

    #[test]
    fn other_comments_are_not_configuration_comments() {
        for text in [
            "",
            "hello",
            "stylelint",
            "stylelint-disabled",
            "stylelint-disable-lines",
            "stylelint-enabled",
            "oxstyle",
            "oxstyle-disabled",
            "Oxstyle-disable",
            "x-disable",
            "Stylelint-disable",
        ] {
            assert!(
                !is_configuration_comment(text, DEFAULT_CONFIGURATION_COMMENTS),
                "{text:?}"
            );
        }
    }

    #[test]
    fn leading_whitespace_gives_an_empty_command() {
        assert!(!is_configuration_comment(" stylelint-disable", &[P]));
        assert_eq!(extract_configuration_comment(" stylelint-disable", P), "");
    }

    #[test]
    fn the_prefix_is_optional() {
        // Quirk of `command.replace(prefix, '')`: with nothing to remove, a bare
        // command is accepted.
        assert!(is_configuration_comment("-disable", &[P]));
        assert!(is_configuration_comment("-enable foo", &[P]));
    }

    #[test]
    fn the_prefix_is_removed_wherever_it_occurs() {
        // Quirk of `command.replace(prefix, '')`: the first occurrence is cut out of
        // the word, not only a leading one.
        assert!(is_configuration_comment("-disablestylelint", &[P]));
        assert_eq!(
            extract_configuration_comment("-disablestylelint", P),
            "-disable"
        );
        // `-disa` + `ble` once `-stylelint` is cut out of the middle.
        assert!(is_configuration_comment(
            "-disa-stylelintble",
            &["-stylelint"]
        ));
        // Only the first occurrence is removed.
        assert_eq!(
            extract_configuration_comment("stylelintstylelint-disable", P),
            "stylelint-disable"
        );
        assert!(!is_configuration_comment(
            "stylelintstylelint-disable",
            &[P]
        ));
    }

    #[test]
    fn whitespace_follows_javascript() {
        // U+FEFF is whitespace for `\s`, so the word ends before it.
        assert!(is_configuration_comment(
            "stylelint-disable\u{feff}foo",
            &[P]
        ));
        assert!(is_configuration_comment("stylelint-disable\u{a0}foo", &[P]));
        assert!(is_configuration_comment(
            "stylelint-disable\u{3000}foo",
            &[P]
        ));
        // U+0085 is not whitespace for `\s`, so it stays in the word.
        assert!(!is_configuration_comment(
            "stylelint-disable\u{85}foo",
            &[P]
        ));
    }

    #[test]
    fn js_trim_follows_javascript_not_rust() {
        // U+FEFF is trimmed by JavaScript but not by `str::trim`.
        assert_eq!(js_trim("\u{feff} a \u{feff}"), "a");
        // U+0085 is trimmed by `str::trim` but not by JavaScript.
        assert_eq!(js_trim("\u{85}a\u{85}"), "\u{85}a\u{85}");
        assert_eq!(js_trim("\t\n a b \u{a0}"), "a b");
        assert_eq!(js_trim(""), "");
        assert_eq!(js_trim(" \u{3000} "), "");
    }

    #[test]
    fn a_custom_prefix_replaces_the_default() {
        assert!(is_configuration_comment("my-disable", &["my"]));
        assert!(is_configuration_comment("my-disable-line foo", &["my"]));
        assert!(!is_configuration_comment("stylelint-disable", &["my"]));
    }

    #[test]
    fn an_empty_prefix_leaves_the_word_alone() {
        assert!(is_configuration_comment("-disable", &[""]));
        assert!(!is_configuration_comment("stylelint-disable", &[""]));
    }

    #[test]
    fn the_full_command_is_prefix_plus_command() {
        assert_eq!(
            get_configuration_comment(DISABLE_NEXT_LINE_COMMAND, P),
            "stylelint-disable-next-line"
        );
        assert_eq!(get_configuration_comment(ENABLE_COMMAND, "my"), "my-enable");
    }
}
