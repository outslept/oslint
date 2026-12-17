//! Turns the configuration comments of a file (`/* stylelint-disable a */` and
//! its `oslint` twin) into per-rule line ranges. The state machine is ported
//! literally, including its quirks, because the ranges decide which warnings are
//! dropped.
//!
//! Stylelint walks a PostCSS tree; here the caller supplies a flat list of
//! comments in source order (see [`DisableComment`]). Lines are 1-based.

use super::{
    DISABLE_COMMAND, DISABLE_LINE_COMMAND, DISABLE_NEXT_LINE_COMMAND, DisableError,
    DisableErrorKind, ENABLE_COMMAND, get_configuration_comment, is_configuration_comment,
    is_js_whitespace, js_trim, match_configuration_comment,
};

/// The pseudo rule name that stands for "every rule".
pub(crate) const RULE_NAME_ALL: &str = "all";

/// Starts the description of a configuration comment (`-- why`).
const DESCRIPTION_MARKER: &str = "--";

/// Fewest dashes that make a ` -- ` separator (`/\s-{2,}\s/u` in Stylelint).
const MIN_SEPARATOR_DASHES: usize = 2;

/// Where a comment sits relative to the node tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommentKind {
    /// A comment that is a node of its own.
    Standalone {
        /// A `//` comment (SCSS/Less). Only these are merged into one comment.
        inline: bool,
        /// Index of the next sibling node when that node is also a standalone
        /// comment. Must be greater than the comment's own index.
        next_comment: Option<usize>,
    },
    /// A comment inside a selector, at-rule parameters, a value or the text
    /// between them. Stylelint finds these by tokenizing the raw string.
    Embedded,
}

/// One comment, prepared by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DisableComment {
    /// PostCSS `comment.text`; for embedded comments the inner text, trimmed.
    pub(crate) text: String,
    /// Line the comment starts on (1-based).
    pub(crate) start_line: u32,
    /// Line the comment ends on (1-based).
    pub(crate) end_line: u32,
    /// Byte offset of the comment, used to anchor errors and ranges.
    pub(crate) offset: u32,
    /// Standalone or embedded.
    pub(crate) kind: CommentKind,
}

impl DisableComment {
    /// A standalone block comment with no following sibling comment.
    #[must_use]
    pub(crate) fn standalone(
        text: impl Into<String>,
        start_line: u32,
        end_line: u32,
        offset: u32,
    ) -> Self {
        Self {
            text: text.into(),
            start_line,
            end_line,
            offset,
            kind: CommentKind::Standalone {
                inline: false,
                next_comment: None,
            },
        }
    }

    /// A comment embedded in another node.
    #[must_use]
    pub(crate) fn embedded(
        text: impl Into<String>,
        start_line: u32,
        end_line: u32,
        offset: u32,
    ) -> Self {
        Self {
            text: text.into(),
            start_line,
            end_line,
            offset,
            kind: CommentKind::Embedded,
        }
    }

    /// Marks a standalone comment as a `//` comment. No effect on embedded ones.
    #[must_use]
    pub(crate) fn inline(mut self) -> Self {
        if let CommentKind::Standalone { inline, .. } = &mut self.kind {
            *inline = true;
        }
        self
    }

    /// Links a standalone comment to its next sibling comment. No effect on
    /// embedded ones.
    #[must_use]
    pub(crate) fn followed_by(mut self, index: usize) -> Self {
        if let CommentKind::Standalone { next_comment, .. } = &mut self.kind {
            *next_comment = Some(index);
        }
        self
    }

    fn place(&self) -> Place {
        Place {
            anchor: self.offset,
            start_line: self.start_line,
            end_line: self.end_line,
        }
    }
}

/// A disabled line range for one rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DisabledRange {
    /// Byte offset of the comment that opened the range.
    ///
    /// Stylelint keeps the PostCSS node instead. For comments embedded in a
    /// selector or value that node is the owner, not the comment; the meta reports
    /// only use the range lines and order, never the node itself.
    pub(crate) anchor: u32,
    /// First disabled line.
    pub(crate) start: u32,
    /// Last disabled line; `None` while the range is open.
    pub(crate) end: Option<u32>,
    /// Whether the range was opened by a comment naming this rule.
    pub(crate) strict_start: bool,
    /// Whether the range was closed by a comment naming this rule.
    pub(crate) strict_end: Option<bool>,
    /// The text after `--` in the opening comment.
    pub(crate) description: Option<String>,
    /// Creation order across all rules, so reports can follow comment order.
    pub(crate) order: u32,
}

impl DisabledRange {
    fn is_open(&self) -> bool {
        self.end.is_none()
    }

    fn inherited(&self) -> Self {
        Self {
            strict_start: false,
            strict_end: Some(false),
            ..self.clone()
        }
    }

    fn covers(&self, line: u32) -> bool {
        self.start <= line && self.end.is_none_or(|end| end >= line)
    }
}

/// Disabled ranges per rule, in the order Stylelint's object keys would have.
///
/// `all` is always present and always first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DisabledRanges {
    entries: Vec<(String, Vec<DisabledRange>)>,
    next_order: u32,
}

impl Default for DisabledRanges {
    fn default() -> Self {
        Self {
            entries: vec![(RULE_NAME_ALL.to_owned(), Vec::new())],
            next_order: 0,
        }
    }
}

impl DisabledRanges {
    /// The ranges recorded for `rule`, if the rule has an entry.
    #[must_use]
    pub(crate) fn get(&self, rule: &str) -> Option<&[DisabledRange]> {
        self.entries
            .iter()
            .find(|(name, _)| name.as_str() == rule)
            .map(|(_, ranges)| ranges.as_slice())
    }

    /// Rule names with an entry, `all` first.
    pub(crate) fn rules(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(name, _)| name.as_str())
    }

    /// Rule names with their ranges, `all` first.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &[DisabledRange])> {
        self.entries
            .iter()
            .map(|(name, ranges)| (name.as_str(), ranges.as_slice()))
    }

    /// Whether a warning of `rule` on `line` is inside a disabled range.
    ///
    /// A rule without its own entry uses the `all` ranges (`??` in Stylelint).
    #[must_use]
    pub(crate) fn is_disabled_on_line(&self, rule: &str, line: u32) -> bool {
        // A named rule without its own entry inherits the `all` ranges.
        self.get(rule)
            .or_else(|| self.get(RULE_NAME_ALL))
            .is_some_and(|ranges| ranges.iter().any(|range| range.covers(line)))
    }

    fn get_mut(&mut self, rule: &str) -> Option<&mut Vec<DisabledRange>> {
        self.entries
            .iter_mut()
            .find(|(name, _)| name.as_str() == rule)
            .map(|(_, ranges)| ranges)
    }

    fn all(&self) -> &[DisabledRange] {
        self.get(RULE_NAME_ALL).unwrap_or_default()
    }

    fn rule_names(&self) -> Vec<String> {
        self.entries.iter().map(|(name, _)| name.clone()).collect()
    }

    fn is_disabled(&self, rule: &str) -> bool {
        self.get(rule)
            .and_then(<[DisabledRange]>::last)
            .is_some_and(DisabledRange::is_open)
    }

    fn ensure(&mut self, rule: &str) {
        if self.get(rule).is_none() {
            let inherited = self.all().iter().map(DisabledRange::inherited).collect();
            self.entries.push((rule.to_owned(), inherited));
        }
    }

    fn start(
        &mut self,
        anchor: u32,
        line: u32,
        rule: &str,
        strict: bool,
        description: Option<&str>,
    ) {
        let order = self.next_order;
        self.next_order = self.next_order.saturating_add(1);
        self.ensure(rule);
        if let Some(ranges) = self.get_mut(rule) {
            ranges.push(DisabledRange {
                anchor,
                start: line,
                end: None,
                strict_start: strict,
                strict_end: None,
                description: description.map(str::to_owned),
                order,
            });
        }
    }

    fn end(&mut self, line: u32, rule: &str, strict: bool) {
        if let Some(last) = self.get_mut(rule).and_then(|ranges| ranges.last_mut()) {
            last.end = Some(line);
            last.strict_end = Some(strict);
        }
    }
}

#[derive(Clone, Copy)]
struct Place {
    anchor: u32,
    start_line: u32,
    end_line: u32,
}

/// Builds the disabled ranges of a file.
///
/// `comments` must be in source order. `prefixes` are the accepted configuration
/// comment prefixes, tried in order; callers normally pass
/// `DEFAULT_CONFIGURATION_COMMENTS` and prepend a configured prefix if the user
/// set one.
///
/// # Errors
///
/// Returns a [`DisableError`] for the first comment that breaks the ordering:
/// a `-disable` of something already disabled, or an `-enable` of something that
/// was never disabled. Stylelint turns it into a `CssSyntaxError` for the whole
/// file.
pub(crate) fn assign_disabled_ranges(
    comments: &[DisableComment],
    prefixes: &[&str],
) -> Result<DisabledRanges, DisableError> {
    let mut assigner = Assigner {
        ranges: DisabledRanges::default(),
        prefixes,
    };

    // Work around postcss/postcss-scss#109: adjacent `//` comments are merged
    // into one before the command is read. `inline_end` is the last merged one.
    let mut inline_end: Option<usize> = None;

    for (index, comment) in comments.iter().enumerate() {
        let CommentKind::Standalone { inline, .. } = comment.kind else {
            assigner.check(comment.place(), &comment.text)?;
            continue;
        };

        if let Some(end) = inline_end {
            // Comments already merged into a previous one are skipped.
            if end == index {
                inline_end = None;
            }
            continue;
        }

        let next = next_standalone(comments, index).filter(|&next| {
            inline
                && is_configuration_comment(&comment.text, prefixes)
                && (comment.text.contains(DESCRIPTION_MARKER)
                    || comments
                        .get(next)
                        .is_some_and(|following| following.text.starts_with(DESCRIPTION_MARKER)))
        });

        let Some(mut current) = next else {
            assigner.check(comment.place(), &comment.text)?;
            continue;
        };

        let mut text = comment.text.clone();
        let mut end_line = comment.end_line;
        let mut last_line = comment.end_line;

        while let Some(candidate) = comments.get(current) {
            let is_inline = matches!(candidate.kind, CommentKind::Standalone { inline: true, .. });
            if !is_inline || is_configuration_comment(&candidate.text, prefixes) {
                break;
            }

            let current_line = candidate.end_line;
            if last_line.saturating_add(1) != current_line {
                break;
            }

            text.push('\n');
            text.push_str(&candidate.text);
            end_line = candidate.end_line;
            inline_end = Some(current);

            let Some(following) = next_standalone(comments, current) else {
                break;
            };
            current = following;
            last_line = current_line;
        }

        let place = Place {
            end_line,
            ..comment.place()
        };
        assigner.check(place, &text)?;
    }

    Ok(assigner.ranges)
}

/// The next sibling comment of a standalone comment, if usable.
fn next_standalone(comments: &[DisableComment], index: usize) -> Option<usize> {
    let CommentKind::Standalone {
        next_comment: Some(next),
        ..
    } = comments.get(index)?.kind
    else {
        return None;
    };
    let is_standalone = matches!(
        comments.get(next).map(|comment| comment.kind),
        Some(CommentKind::Standalone { .. })
    );
    (next > index && is_standalone).then_some(next)
}

struct Assigner<'p> {
    ranges: DisabledRanges,
    prefixes: &'p [&'p str],
}

impl Assigner<'_> {
    fn check(&mut self, place: Place, text: &str) -> Result<(), DisableError> {
        let Some(found) = match_configuration_comment(text, self.prefixes) else {
            return Ok(());
        };
        match found.command.as_str() {
            DISABLE_LINE_COMMAND => self.process_disable_line(place, text, found.prefix),
            DISABLE_NEXT_LINE_COMMAND => self.process_disable_next_line(place, text, found.prefix),
            DISABLE_COMMAND => self.process_disable(place, text, found.prefix),
            ENABLE_COMMAND => self.process_enable(place, text, found.prefix),
            // `match_configuration_comment` yields only the four commands above.
            _ => Ok(()),
        }
    }

    fn process_disable_line(
        &mut self,
        place: Place,
        text: &str,
        prefix: &str,
    ) -> Result<(), DisableError> {
        let description = description_of(text);
        for rule in command_rules(DISABLE_LINE_COMMAND, text, prefix) {
            self.disable_line(place.anchor, place.start_line, &rule, description)?;
        }
        Ok(())
    }

    fn process_disable_next_line(
        &mut self,
        place: Place,
        text: &str,
        prefix: &str,
    ) -> Result<(), DisableError> {
        let description = description_of(text);
        let line = place.end_line.saturating_add(1);
        for rule in command_rules(DISABLE_NEXT_LINE_COMMAND, text, prefix) {
            self.disable_line(place.anchor, line, &rule, description)?;
        }
        Ok(())
    }

    /// `disableLine`: a one-line range, opened and closed at once.
    fn disable_line(
        &mut self,
        anchor: u32,
        line: u32,
        rule: &str,
        description: Option<&str>,
    ) -> Result<(), DisableError> {
        if self.ranges.is_disabled(RULE_NAME_ALL) {
            return Err(DisableError::new(DisableErrorKind::AllAlreadyOpen, anchor));
        }

        if rule == RULE_NAME_ALL {
            for name in self.ranges.rule_names() {
                if self.ranges.is_disabled(&name) {
                    continue;
                }
                let strict = name == RULE_NAME_ALL;
                self.ranges.start(anchor, line, &name, strict, description);
                self.ranges.end(line, &name, strict);
            }
        } else {
            if self.ranges.is_disabled(rule) {
                return Err(DisableError::new(
                    DisableErrorKind::RuleAlreadyOpen(rule.to_owned()),
                    anchor,
                ));
            }
            self.ranges.start(anchor, line, rule, true, description);
            self.ranges.end(line, rule, true);
        }
        Ok(())
    }

    fn process_disable(
        &mut self,
        place: Place,
        text: &str,
        prefix: &str,
    ) -> Result<(), DisableError> {
        let description = description_of(text);
        for rule in command_rules(DISABLE_COMMAND, text, prefix) {
            let is_all = rule == RULE_NAME_ALL;
            if self.ranges.is_disabled(&rule) {
                let kind = if is_all {
                    DisableErrorKind::AllAlreadyOpen
                } else {
                    DisableErrorKind::RuleAlreadyOpen(rule)
                };
                return Err(DisableError::new(kind, place.anchor));
            }

            if is_all {
                // Quirk kept: a rule that is already disabled gets a second,
                // open, non-strict range here.
                for name in self.ranges.rule_names() {
                    let strict = name == RULE_NAME_ALL;
                    self.ranges
                        .start(place.anchor, place.start_line, &name, strict, description);
                }
            } else {
                self.ranges
                    .start(place.anchor, place.start_line, &rule, true, description);
            }
        }
        Ok(())
    }

    fn process_enable(
        &mut self,
        place: Place,
        text: &str,
        prefix: &str,
    ) -> Result<(), DisableError> {
        let end_line = place.end_line;
        for rule in command_rules(ENABLE_COMMAND, text, prefix) {
            if rule == RULE_NAME_ALL {
                let nothing_open = self
                    .ranges
                    .entries
                    .iter()
                    .all(|(_, ranges)| ranges.last().is_none_or(|last| last.end.is_some()));
                if nothing_open {
                    return Err(DisableError::new(
                        DisableErrorKind::NoOpenRange,
                        place.anchor,
                    ));
                }
                for name in self.ranges.rule_names() {
                    let open = self
                        .ranges
                        .get(&name)
                        .and_then(<[DisabledRange]>::last)
                        .is_none_or(DisabledRange::is_open);
                    if open {
                        self.ranges.end(end_line, &name, name == RULE_NAME_ALL);
                    }
                }
                continue;
            }

            if self.ranges.is_disabled(RULE_NAME_ALL) && self.ranges.get(&rule).is_none() {
                // The rule inherits the open `all` range and closes it here.
                // Unlike `ensure`, the copies are anchored at this comment.
                let inherited = self
                    .ranges
                    .all()
                    .iter()
                    .map(|range| DisabledRange {
                        anchor: place.anchor,
                        ..range.inherited()
                    })
                    .collect();
                self.ranges.entries.push((rule.clone(), inherited));
                self.ranges.end(end_line, &rule, true);
                continue;
            }

            if self.ranges.is_disabled(&rule) {
                self.ranges.end(end_line, &rule, true);
                continue;
            }

            return Err(DisableError::new(
                DisableErrorKind::RuleNotOpen(rule),
                place.anchor,
            ));
        }
        Ok(())
    }
}

/// The rule names a command applies to, or `["all"]`.
///
/// `prefix` must be the prefix the comment actually carried, because the command
/// word is cut off by the length of the two together, whether or not the text
/// really starts with it (Stylelint does the same). The description after ` -- `
/// is then dropped.
fn command_rules(command: &str, text: &str, prefix: &str) -> Vec<String> {
    let command_len = get_configuration_comment(command, prefix)
        .encode_utf16()
        .count();
    let rules_text = before_description(skip_utf16_units(text, command_len));
    let rules: Vec<String> = js_trim(rules_text)
        .split(',')
        .filter(|rule| !rule.is_empty())
        .map(|rule| js_trim(rule).to_owned())
        .collect();
    if rules.is_empty() {
        vec![RULE_NAME_ALL.to_owned()]
    } else {
        rules
    }
}

/// The trimmed text after the first `--`, if there is one.
fn description_of(text: &str) -> Option<&str> {
    text.split_once(DESCRIPTION_MARKER)
        .map(|(_, rest)| js_trim(rest))
}

/// `text.slice(n)` where `n` counts UTF-16 code units.
fn skip_utf16_units(text: &str, units: usize) -> &str {
    let mut consumed = 0;
    for (index, ch) in text.char_indices() {
        if consumed >= units {
            return &text[index..];
        }
        consumed += ch.len_utf16();
    }
    ""
}

/// `text.split(/\s-{2,}\s/u)[0]`.
fn before_description(text: &str) -> &str {
    for (index, ch) in text.char_indices() {
        if !is_js_whitespace(ch) {
            continue;
        }
        let rest = &text[index + ch.len_utf8()..];
        let dashes = rest.chars().take_while(|&c| c == '-').count();
        if dashes >= MIN_SEPARATOR_DASHES
            && rest[dashes..].chars().next().is_some_and(is_js_whitespace)
        {
            return &text[..index];
        }
    }
    text
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::super::DEFAULT_CONFIGURATION_COMMENTS;
    use super::*;

    type Shape = (u32, Option<u32>, bool, Option<bool>);

    const PREFIX: &str = "stylelint";
    const PREFIXES: &[&str] = &[PREFIX];

    fn at(text: &str, line: u32) -> DisableComment {
        DisableComment::standalone(text, line, line, line * 100)
    }

    fn run(comments: &[DisableComment]) -> DisabledRanges {
        assign_disabled_ranges(comments, PREFIXES).unwrap()
    }

    fn fail(comments: &[DisableComment]) -> DisableError {
        assign_disabled_ranges(comments, PREFIXES).unwrap_err()
    }

    fn shape(ranges: &DisabledRanges, rule: &str) -> Vec<Shape> {
        ranges
            .get(rule)
            .unwrap_or_default()
            .iter()
            .map(|r| (r.start, r.end, r.strict_start, r.strict_end))
            .collect()
    }

    fn description(ranges: &DisabledRanges, rule: &str) -> Option<String> {
        ranges.get(rule)?.first()?.description.clone()
    }

    #[test]
    fn no_comments_leave_only_an_empty_all() {
        let ranges = run(&[]);
        assert_eq!(ranges.rules().collect::<Vec<_>>(), ["all"]);
        assert!(shape(&ranges, "all").is_empty());
        assert!(!ranges.is_disabled_on_line("a", 1));
    }

    #[test]
    fn a_rule_is_disabled_between_disable_and_enable() {
        let ranges = run(&[at("stylelint-disable a", 1), at("stylelint-enable a", 3)]);
        assert_eq!(ranges.rules().collect::<Vec<_>>(), ["all", "a"]);
        assert_eq!(shape(&ranges, "a"), [(1, Some(3), true, Some(true))]);
        assert!(shape(&ranges, "all").is_empty());
        assert!(ranges.is_disabled_on_line("a", 1));
        assert!(ranges.is_disabled_on_line("a", 3));
        assert!(!ranges.is_disabled_on_line("a", 4));
        assert!(!ranges.is_disabled_on_line("b", 2));
    }

    #[test]
    fn a_range_without_enable_runs_to_the_end_of_the_file() {
        let ranges = run(&[at("stylelint-disable a", 1)]);
        assert_eq!(shape(&ranges, "a"), [(1, None, true, None)]);
        assert!(ranges.is_disabled_on_line("a", 10_000));
    }

    #[test]
    fn disabling_all_uses_the_all_entry() {
        let ranges = run(&[at("stylelint-disable", 1), at("stylelint-enable", 5)]);
        assert_eq!(shape(&ranges, "all"), [(1, Some(5), true, Some(true))]);
        assert!(ranges.is_disabled_on_line("anything", 3));
        assert!(!ranges.is_disabled_on_line("anything", 6));
    }

    #[test]
    fn naming_all_is_the_same_as_naming_nothing() {
        let bare = run(&[at("stylelint-disable", 1)]);
        let named = run(&[at("stylelint-disable all", 1)]);
        assert_eq!(bare, named);
    }

    #[test]
    fn disable_line_covers_only_its_own_line() {
        let ranges = run(&[at("stylelint-disable-line a", 4)]);
        assert_eq!(shape(&ranges, "a"), [(4, Some(4), true, Some(true))]);
        assert!(!ranges.is_disabled_on_line("a", 3));
        assert!(ranges.is_disabled_on_line("a", 4));
        assert!(!ranges.is_disabled_on_line("a", 5));
    }

    #[test]
    fn disable_next_line_uses_the_end_line_of_the_comment() {
        let comment = DisableComment::standalone("stylelint-disable-next-line a", 2, 3, 10);
        let ranges = run(&[comment]);
        assert_eq!(shape(&ranges, "a"), [(4, Some(4), true, Some(true))]);
    }

    #[test]
    fn disable_next_line_saturates_at_the_last_line() {
        let comment = DisableComment::standalone("stylelint-disable-next-line a", 1, u32::MAX, 0);
        let ranges = run(&[comment]);
        assert_eq!(
            shape(&ranges, "a"),
            [(u32::MAX, Some(u32::MAX), true, Some(true))]
        );
    }

    #[test]
    fn disable_line_for_all_skips_rules_that_are_already_disabled() {
        let ranges = run(&[
            at("stylelint-disable a", 1),
            at("stylelint-disable-line", 3),
        ]);
        assert_eq!(shape(&ranges, "all"), [(3, Some(3), true, Some(true))]);
        assert_eq!(shape(&ranges, "a"), [(1, None, true, None)]);
    }

    #[test]
    fn disable_line_for_all_is_not_strict_for_other_rules() {
        let ranges = run(&[
            at("stylelint-disable a", 1),
            at("stylelint-enable a", 2),
            at("stylelint-disable-line", 5),
        ]);
        assert_eq!(shape(&ranges, "all"), [(5, Some(5), true, Some(true))]);
        assert_eq!(
            shape(&ranges, "a"),
            [
                (1, Some(2), true, Some(true)),
                (5, Some(5), false, Some(false))
            ]
        );
    }

    #[test]
    fn enabling_one_rule_while_all_are_disabled_copies_the_all_range() {
        let ranges = run(&[
            at("stylelint-disable", 1),
            at("stylelint-enable a", 3),
            at("stylelint-enable", 6),
        ]);
        assert_eq!(shape(&ranges, "all"), [(1, Some(6), true, Some(true))]);
        assert_eq!(shape(&ranges, "a"), [(1, Some(3), false, Some(true))]);
        // `a` has its own entry; `b` falls back to `all`.
        assert!(!ranges.is_disabled_on_line("a", 4));
        assert!(ranges.is_disabled_on_line("b", 4));
    }

    #[test]
    fn the_copy_made_by_enable_is_anchored_at_the_enable_comment() {
        let ranges = run(&[at("stylelint-disable", 1), at("stylelint-enable a", 3)]);
        let all = ranges.get("all").unwrap();
        let copy = ranges.get("a").unwrap();
        assert_eq!(all[0].anchor, 100);
        assert_eq!(copy[0].anchor, 300);
    }

    #[test]
    fn disabling_all_after_a_rule_adds_a_duplicate_open_range() {
        // Quirk kept from `processDisableCommand`.
        let ranges = run(&[at("stylelint-disable a", 1), at("stylelint-disable", 2)]);
        assert_eq!(shape(&ranges, "all"), [(2, None, true, None)]);
        assert_eq!(
            shape(&ranges, "a"),
            [(1, None, true, None), (2, None, false, None)]
        );
    }

    #[test]
    fn descriptions_are_kept_on_the_range() {
        let ranges = run(&[at("stylelint-disable a -- because", 1)]);
        assert_eq!(description(&ranges, "a").as_deref(), Some("because"));
    }

    #[test]
    fn order_errors_name_the_comment_that_broke_them() {
        let error = fail(&[at("stylelint-disable", 1), at("stylelint-disable", 2)]);
        assert_eq!(error.kind(), &DisableErrorKind::AllAlreadyOpen);
        assert_eq!(error.offset(), 200);

        let error = fail(&[at("stylelint-disable a", 1), at("stylelint-disable a", 2)]);
        assert_eq!(error.kind(), &DisableErrorKind::RuleAlreadyOpen("a".into()));

        let error = fail(&[at("stylelint-enable", 1)]);
        assert_eq!(error.kind(), &DisableErrorKind::NoOpenRange);

        let error = fail(&[at("stylelint-enable a", 1)]);
        assert_eq!(error.kind(), &DisableErrorKind::RuleNotOpen("a".into()));
    }

    #[test]
    fn disable_line_fails_when_everything_is_already_disabled() {
        let error = fail(&[
            at("stylelint-disable", 1),
            at("stylelint-disable-line a", 2),
        ]);
        assert_eq!(error.kind(), &DisableErrorKind::AllAlreadyOpen);
    }

    #[test]
    fn disable_line_fails_when_the_rule_is_already_disabled() {
        let error = fail(&[
            at("stylelint-disable a", 1),
            at("stylelint-disable-line a", 2),
        ]);
        assert_eq!(error.kind(), &DisableErrorKind::RuleAlreadyOpen("a".into()));
    }

    #[test]
    fn ordinary_comments_are_ignored() {
        let ranges = run(&[at("just a note", 1), at("stylelint-disabled a", 2)]);
        assert!(shape(&ranges, "all").is_empty());
        assert_eq!(ranges.rules().count(), 1);
    }

    #[test]
    fn embedded_comments_are_read_like_standalone_ones() {
        let comment = DisableComment::embedded("stylelint-disable-line a", 2, 2, 30);
        let ranges = run(&[comment]);
        assert_eq!(shape(&ranges, "a"), [(2, Some(2), true, Some(true))]);
    }

    #[test]
    fn a_custom_prefix_is_honoured() {
        let ranges = assign_disabled_ranges(&[at("my-disable a", 1)], &["my"]).unwrap();
        assert_eq!(shape(&ranges, "a"), [(1, None, true, None)]);

        let ranges = assign_disabled_ranges(&[at("stylelint-disable a", 1)], &["my"]).unwrap();
        assert!(ranges.get("a").is_none());
    }

    #[test]
    fn oslint_comments_are_honoured_alongside_stylelint() {
        let ranges = assign_disabled_ranges(
            &[at("oslint-disable a", 1), at("stylelint-enable a", 3)],
            DEFAULT_CONFIGURATION_COMMENTS,
        )
        .unwrap();
        assert_eq!(shape(&ranges, "a"), [(1, Some(3), true, Some(true))]);
    }

    #[test]
    fn an_oslint_disable_next_line_cuts_its_own_prefix() {
        // The shorter prefix must not be cut by the length of `stylelint`.
        let comment = DisableComment::standalone("oslint-disable-next-line a -- why", 2, 2, 20);
        let ranges = assign_disabled_ranges(&[comment], DEFAULT_CONFIGURATION_COMMENTS).unwrap();
        assert_eq!(shape(&ranges, "a"), [(3, Some(3), true, Some(true))]);
        assert_eq!(description(&ranges, "a").as_deref(), Some("why"));
    }

    #[test]
    fn adjacent_inline_comments_are_merged_into_one_description() {
        let ranges = run(&[
            DisableComment::standalone("stylelint-disable a -- because", 1, 1, 10)
                .inline()
                .followed_by(1),
            DisableComment::standalone("this is why", 2, 2, 40).inline(),
        ]);
        assert_eq!(shape(&ranges, "a"), [(1, None, true, None)]);
        assert_eq!(
            description(&ranges, "a").as_deref(),
            Some("because\nthis is why")
        );
    }

    #[test]
    fn a_description_may_start_on_the_following_line() {
        let ranges = run(&[
            DisableComment::standalone("stylelint-disable a", 1, 1, 10)
                .inline()
                .followed_by(1),
            DisableComment::standalone("-- first line", 2, 2, 40)
                .inline()
                .followed_by(2),
            DisableComment::standalone("second line", 3, 3, 70).inline(),
        ]);
        assert_eq!(shape(&ranges, "a"), [(1, None, true, None)]);
        assert_eq!(
            description(&ranges, "a").as_deref(),
            Some("first line\nsecond line")
        );
    }

    #[test]
    fn merged_comments_move_disable_next_line_to_the_last_line() {
        let ranges = run(&[
            DisableComment::standalone("stylelint-disable-next-line a", 1, 1, 10)
                .inline()
                .followed_by(1),
            DisableComment::standalone("-- why", 2, 2, 50).inline(),
        ]);
        assert_eq!(shape(&ranges, "a"), [(3, Some(3), true, Some(true))]);
        assert_eq!(description(&ranges, "a").as_deref(), Some("why"));
    }

    #[test]
    fn inline_comments_on_separated_lines_are_not_merged() {
        let ranges = run(&[
            DisableComment::standalone("stylelint-disable a", 1, 1, 10)
                .inline()
                .followed_by(1),
            DisableComment::standalone("-- why", 3, 3, 50).inline(),
        ]);
        assert_eq!(description(&ranges, "a"), None);
    }

    #[test]
    fn block_comments_are_never_merged() {
        let ranges = run(&[
            DisableComment::standalone("stylelint-disable a", 1, 1, 10).followed_by(1),
            DisableComment::standalone("-- why", 2, 2, 50),
        ]);
        assert_eq!(description(&ranges, "a"), None);
    }

    #[test]
    fn a_following_configuration_comment_is_not_swallowed() {
        let ranges = run(&[
            DisableComment::standalone("stylelint-disable a -- why", 1, 1, 10)
                .inline()
                .followed_by(1),
            DisableComment::standalone("stylelint-enable a", 2, 2, 50).inline(),
        ]);
        assert_eq!(shape(&ranges, "a"), [(1, Some(2), true, Some(true))]);
        assert_eq!(description(&ranges, "a").as_deref(), Some("why"));
    }

    fn rules(command: &str, text: &str) -> Vec<String> {
        command_rules(command, text, PREFIX)
    }

    #[test]
    fn rule_lists_are_split_on_commas() {
        assert_eq!(rules(DISABLE_COMMAND, "stylelint-disable a, b"), ["a", "b"]);
        assert_eq!(rules(DISABLE_COMMAND, "stylelint-disable a,b"), ["a", "b"]);
        assert_eq!(
            rules(DISABLE_LINE_COMMAND, "stylelint-disable-line a"),
            ["a"]
        );
    }

    #[test]
    fn no_rule_list_means_all() {
        assert_eq!(rules(DISABLE_COMMAND, "stylelint-disable"), ["all"]);
        assert_eq!(rules(DISABLE_COMMAND, "stylelint-disable   "), ["all"]);
        assert_eq!(rules(DISABLE_COMMAND, "stylelint-disable -- why"), ["all"]);
    }

    #[test]
    fn the_description_separator_needs_whitespace_on_both_sides() {
        assert_eq!(rules(DISABLE_COMMAND, "stylelint-disable a -- why"), ["a"]);
        assert_eq!(rules(DISABLE_COMMAND, "stylelint-disable a --- why"), ["a"]);
        assert_eq!(
            rules(DISABLE_COMMAND, "stylelint-disable a --why"),
            ["a --why"]
        );
        assert_eq!(rules(DISABLE_COMMAND, "stylelint-disable a--b"), ["a--b"]);
    }

    #[test]
    fn empty_entries_between_commas_follow_filter_then_trim() {
        assert_eq!(
            rules(DISABLE_COMMAND, "stylelint-disable a,, b"),
            ["a", "b"]
        );
        // Quirk: a blank entry survives `filter(Boolean)` and trims to "".
        assert_eq!(
            rules(DISABLE_COMMAND, "stylelint-disable a, , b"),
            ["a", "", "b"]
        );
    }

    #[test]
    fn the_command_is_cut_off_by_length_even_without_the_prefix() {
        // Quirk: `-disable a, b` is shorter than `stylelint-disable`, so the whole
        // text is sliced away and every rule is disabled.
        assert_eq!(rules(DISABLE_COMMAND, "-disable a, b"), ["all"]);
    }

    #[test]
    fn descriptions_start_at_the_first_double_dash() {
        assert_eq!(description_of("stylelint-disable a -- why"), Some("why"));
        assert_eq!(description_of("stylelint-disable a"), None);
        assert_eq!(description_of("stylelint-disable a --"), Some(""));
        assert_eq!(description_of("stylelint-disable a--b"), Some("b"));
    }

    #[test]
    fn skipping_counts_utf16_units_not_chars() {
        // U+1F600 is one `char` but two UTF-16 code units.
        assert_eq!(skip_utf16_units("\u{1f600}abc", 2), "abc");
        assert_eq!(skip_utf16_units("\u{1f600}abc", 3), "bc");
        assert_eq!(skip_utf16_units("a\u{1f600}bc", 3), "bc");
    }

    #[test]
    fn skipping_handles_the_edges() {
        assert_eq!(skip_utf16_units("abc", 0), "abc");
        assert_eq!(skip_utf16_units("abc", 3), "");
        assert_eq!(skip_utf16_units("abc", 99), "");
        assert_eq!(skip_utf16_units("", 0), "");
    }

    #[test]
    fn a_non_bmp_character_in_the_rule_list_is_kept() {
        assert_eq!(
            rules(DISABLE_COMMAND, "stylelint-disable \u{1f600}-rule, b"),
            ["\u{1f600}-rule", "b"]
        );
    }
}
