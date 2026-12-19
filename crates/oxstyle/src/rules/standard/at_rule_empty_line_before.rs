//! Requires or disallows an empty line before at-rules (`at-rule-empty-line-before`).
//!
//! # Checked Constructs
//!
//! 1. Standard-syntax at-rules at the root level and nested inside any block.
//! 2. The very first node of the stylesheet is ignored (`isFirstNodeOfRoot`).
//! 3. Less variables (`@var: 1`), Less mixin calls (`@mixin();`), `@content;` and at-rules
//!    with interpolation glued to the name are ignored (`isStandardSyntaxAtRule`).
//! 4. A comment that shares a line with the node before it is transparent when looking for
//!    the previous sibling (`getPreviousNonSharedLineCommentNode`).
//! 5. `fix` and edit info keep the file's newline style.
//!
//! # How siblings are found
//!
//! The rule does not use the AST: it needs `raws.before` (whitespace and stray `;` before a
//! node), which the AST does not keep. It walks the source with a small structural scanner
//! ([`parse_children`]) that mirrors PostCSS node boundaries: comments, statements ending in
//! `;` or `{ … }`, strings, parentheses and `#{…}` / `@{…}` interpolation. Bodies that
//! contain no `@` are never scanned.

use memchr::{memchr, memchr2};
use oxc_css_parser::Span;
use serde_json::Value;

use crate::{
    context::LintContext,
    diagnostic::Fix,
    rules::CssRule,
    utils::{OptionMatcher, options_matches, parse_option_matchers, secondary_has_flag},
};

const EXPECTED_MESSAGE: &str = "Expected empty line before at-rule";
const REJECTED_MESSAGE: &str = "Expected no empty line before at-rule";

crate::define_oxstyle_rule! {
    /// Requires or disallows an empty line before at-rules.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/at-rule-empty-line-before>
    ///
    /// ### What it does
    ///
    /// Enforces consistent vertical spacing before standard-syntax at-rules (`"always"` or
    /// `"never"`), with `except`, `ignore` and `ignoreAtRules` secondary options and autofix.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, require an empty line before each
    /// at-rule for readability.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {} @media {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {}
    ///
    /// @media {}
    /// ```
    "at-rule-empty-line-before", style, fix = fix,
    short_description = "Require or disallow an empty line before at-rules.";
    #[derive(Debug, Clone)]
    pub struct AtRuleEmptyLineBefore {
        /// `true` for `"always"`, `false` for `"never"`.
        expect_empty_line: bool,
        except: Switches,
        ignore: Switches,
        ignore_at_rules: Vec<OptionMatcher>,
    }
}

/// The `except` / `ignore` flags of one secondary option, as a bit set.
#[derive(Debug, Clone, Copy, Default)]
struct Switches(u8);

impl Switches {
    const AFTER_SAME_NAME: u8 = 1 << 0;
    const INSIDE_BLOCK: u8 = 1 << 1;
    const FIRST_NESTED: u8 = 1 << 2;
    const BLOCKLESS_AFTER_BLOCKLESS: u8 = 1 << 3;
    const BLOCKLESS_AFTER_SAME_NAME_BLOCKLESS: u8 = 1 << 4;
    const AFTER_COMMENT: u8 = 1 << 5;

    const NAMES: [(&'static str, u8); 6] = [
        ("after-same-name", Self::AFTER_SAME_NAME),
        ("inside-block", Self::INSIDE_BLOCK),
        ("first-nested", Self::FIRST_NESTED),
        ("blockless-after-blockless", Self::BLOCKLESS_AFTER_BLOCKLESS),
        (
            "blockless-after-same-name-blockless",
            Self::BLOCKLESS_AFTER_SAME_NAME_BLOCKLESS,
        ),
        ("after-comment", Self::AFTER_COMMENT),
    ];

    /// Reads the flags listed under `key`; unknown names are ignored (`validate.rs` rejects them).
    fn parse(secondary: Option<&Value>, key: &str) -> Self {
        let mut bits = 0;
        for (name, bit) in Self::NAMES {
            if secondary_has_flag(secondary.and_then(Value::as_object), key, name) {
                bits |= bit;
            }
        }
        Self(bits)
    }

    fn is_empty(self) -> bool {
        self.0 == 0
    }

    fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }
}

impl CssRule for AtRuleEmptyLineBefore {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let expect_empty_line = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self {
            expect_empty_line,
            except: Switches::parse(secondary, "except"),
            ignore: Switches::parse(secondary, "ignore"),
            ignore_at_rules: parse_option_matchers(
                secondary.and_then(Value::as_object),
                "ignoreAtRules",
            ),
        })
    }

    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        memchr(b'@', ctx.source.as_bytes()).is_some()
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        self.check_container(ctx, source, 0, source.len(), false);
    }
}

crate::impl_rule_runner!(AtRuleEmptyLineBefore, run_once);

impl AtRuleEmptyLineBefore {
    /// Checks every at-rule among the children of `[start, end)` and descends into the bodies.
    fn check_container(
        &self,
        ctx: &mut LintContext<'_>,
        source: &str,
        start: usize,
        end: usize,
        nested: bool,
    ) {
        let children = parse_children(source, start, end);
        for (idx, child) in children.iter().enumerate() {
            if let Kind::AtRule(at_rule) = &child.kind {
                self.check_at_rule(ctx, source, &children, idx, at_rule, nested);
            }
            if let Some((body_start, body_end)) = child.body {
                // A body without `@` cannot contain an at-rule: skip it without scanning.
                if memchr(b'@', &source.as_bytes()[body_start..body_end]).is_some() {
                    self.check_container(ctx, source, body_start, body_end, true);
                }
            }
        }
    }

    fn check_at_rule(
        &self,
        ctx: &mut LintContext<'_>,
        source: &str,
        children: &[Child<'_>],
        idx: usize,
        at_rule: &AtRule<'_>,
        nested: bool,
    ) {
        // `isFirstNodeOfRoot`
        if !nested && idx == 0 {
            return;
        }
        if !at_rule.standard || options_matches(&self.ignore_at_rules, at_rule.name) {
            return;
        }

        let child = &children[idx];
        let before = &source[child.before_start..child.start];
        let has_empty = has_empty_line(before);
        // Without `except` the expectation cannot flip: a satisfied node needs no sibling lookups.
        if self.except.is_empty() && has_empty == self.expect_empty_line {
            return;
        }

        let relations = Relations::new(source, children, idx, at_rule, nested);
        if relations.is_ignored(self.ignore) {
            return;
        }
        let expect_empty = self.expect_empty_line != relations.flips_expectation(self.except);
        if expect_empty == has_empty {
            return;
        }

        let (message, fixed) = if expect_empty {
            (
                EXPECTED_MESSAGE,
                add_empty_line(before, detect_newline(source)),
            )
        } else {
            (REJECTED_MESSAGE, remove_empty_lines(before))
        };
        let before_span = Span {
            start: offset(child.before_start),
            end: offset(child.start),
        };
        let node_span = Span {
            start: offset(child.start),
            end: offset(child.end),
        };
        ctx.report_with_fix(
            Self::NAME,
            node_span,
            message.to_string(),
            Some(Fix::single(before_span, fixed)),
        );
    }
}

/// How an at-rule relates to its neighbours; decides `except` and `ignore`.
struct Relations {
    nested: bool,
    first_nested: bool,
    after_comment: bool,
    after_same_name: bool,
    blockless_after_blockless: bool,
    blockless_after_same_name_blockless: bool,
}

impl Relations {
    fn new(
        source: &str,
        children: &[Child<'_>],
        idx: usize,
        at_rule: &AtRule<'_>,
        nested: bool,
    ) -> Self {
        let previous = previous_non_shared_line_comment(source, children, idx);
        let previous_at_rule = match previous {
            Some(Child {
                kind: Kind::AtRule(previous),
                ..
            }) => Some(previous),
            _ => None,
        };
        let after_blockless = previous_at_rule.is_some_and(|previous| previous.blockless);
        let after_same_name =
            previous_at_rule.is_some_and(|previous| previous.name == at_rule.name);
        let blockless_after_blockless = at_rule.blockless && after_blockless;
        Self {
            nested,
            first_nested: nested && is_first_nested(source, children, idx),
            after_comment: matches!(
                previous,
                Some(Child {
                    kind: Kind::Comment,
                    ..
                })
            ),
            after_same_name,
            blockless_after_blockless,
            blockless_after_same_name_blockless: blockless_after_blockless && after_same_name,
        }
    }

    fn is_ignored(&self, ignore: Switches) -> bool {
        (ignore.has(Switches::BLOCKLESS_AFTER_BLOCKLESS) && self.blockless_after_blockless)
            || (ignore.has(Switches::FIRST_NESTED) && self.first_nested)
            || (ignore.has(Switches::BLOCKLESS_AFTER_SAME_NAME_BLOCKLESS)
                && self.blockless_after_same_name_blockless)
            || (ignore.has(Switches::INSIDE_BLOCK) && self.nested)
            || (ignore.has(Switches::AFTER_COMMENT) && self.after_comment)
    }

    fn flips_expectation(&self, except: Switches) -> bool {
        (except.has(Switches::AFTER_SAME_NAME) && self.after_same_name)
            || (except.has(Switches::INSIDE_BLOCK) && self.nested)
            || (except.has(Switches::FIRST_NESTED) && self.first_nested)
            || (except.has(Switches::BLOCKLESS_AFTER_BLOCKLESS) && self.blockless_after_blockless)
            || (except.has(Switches::BLOCKLESS_AFTER_SAME_NAME_BLOCKLESS)
                && self.blockless_after_same_name_blockless)
    }
}

/// One node of a container: a comment, an at-rule, or anything else (rule, declaration).
#[derive(Debug)]
struct Child<'a> {
    /// Start of the whitespace and stray `;` before the node (`raws.before`).
    before_start: usize,
    start: usize,
    /// End of the node as PostCSS reports it: the `}` or `;`, never trailing whitespace.
    end: usize,
    /// Inner byte range of the `{ … }` body.
    body: Option<(usize, usize)>,
    kind: Kind<'a>,
}

#[derive(Debug)]
enum Kind<'a> {
    Comment,
    AtRule(AtRule<'a>),
    Other,
}

#[derive(Debug)]
struct AtRule<'a> {
    /// Name without the leading `@`.
    name: &'a str,
    blockless: bool,
    /// `isStandardSyntaxAtRule`
    standard: bool,
}

/// How a statement ends.
enum Terminator {
    Block(usize),
    Semicolon(usize),
    End,
}

/// Splits `[start, end)` into its direct children.
fn parse_children(source: &str, start: usize, end: usize) -> Vec<Child<'_>> {
    let bytes = &source.as_bytes()[..end];
    let mut children = Vec::new();
    let mut before_start = start;
    let mut pos = start;

    while pos < bytes.len() {
        let byte = bytes[pos];
        // Whitespace and stray semicolons are not nodes: they belong to the next `raws.before`.
        if byte.is_ascii_whitespace() || byte == b';' {
            pos += 1;
            continue;
        }
        let node_start = pos;

        if byte == b'/' && matches!(bytes.get(pos + 1), Some(b'*' | b'/')) {
            let comment_end = if bytes[pos + 1] == b'*' {
                skip_block_comment(bytes, pos + 2)
            } else {
                skip_line_comment_text(bytes, pos + 2)
            };
            children.push(Child {
                before_start,
                start: node_start,
                end: comment_end,
                body: None,
                kind: Kind::Comment,
            });
            pos = comment_end;
            before_start = pos;
            continue;
        }

        // `term` is where the prelude stops: the `{`, the `;` or the end of the container.
        let (node_end, term, body) = match scan_statement(bytes, node_start) {
            Terminator::Block(open) => {
                let close = find_matching_brace(bytes, open + 1);
                ((close + 1).min(bytes.len()), open, Some((open + 1, close)))
            }
            Terminator::Semicolon(semi) => (semi + 1, semi, None),
            Terminator::End => {
                let mut node_end = bytes.len();
                while node_end > node_start && bytes[node_end - 1].is_ascii_whitespace() {
                    node_end -= 1;
                }
                (node_end, bytes.len(), None)
            }
        };

        let kind = if byte == b'@' {
            at_rule(source, node_start, term, body.is_none()).map_or(Kind::Other, Kind::AtRule)
        } else {
            Kind::Other
        };
        children.push(Child {
            before_start,
            start: node_start,
            end: node_end,
            body,
            kind,
        });
        pos = if body.is_none() && node_end < term {
            term
        } else {
            node_end.max(pos + 1)
        };
        // A statement that ended at the end of the container consumed everything.
        if node_end <= node_start {
            pos = bytes.len();
        }
        before_start = pos;
    }
    children
}

/// Reads the at-rule starting at `node_start` (`@`); `None` when no name follows (`@#{$x}`).
fn at_rule(source: &str, node_start: usize, term: usize, blockless: bool) -> Option<AtRule<'_>> {
    let name_start = node_start + 1;
    let name_end = scan_ident_end(&source.as_bytes()[..term], name_start);
    if name_end == name_start {
        return None;
    }
    Some(AtRule {
        name: &source[name_start..name_end],
        blockless,
        standard: is_standard_at_rule(source, name_end, term, blockless),
    })
}

/// `isStandardSyntaxAtRule`: false for Less variables, Less mixin calls, `@content;` and
/// interpolation glued to the name.
fn is_standard_at_rule(source: &str, name_end: usize, term: usize, blockless: bool) -> bool {
    let bytes = source.as_bytes();
    let after_name = bytes.get(name_end).copied();
    // Less variable or detached ruleset: `@var: value;`, `@detached: { … }`.
    if after_name == Some(b':') {
        return false;
    }
    // `@prefix-#{$x}`, `@prefix-@{x}`.
    if matches!(after_name, Some(b'#' | b'@')) && bytes.get(name_end + 1) == Some(&b'{') {
        return false;
    }
    // Less mixin call: `@mixin();`.
    if blockless && after_name == Some(b'(') {
        return false;
    }
    // SCSS `@content;`.
    !(blockless && source[name_end..term].trim().is_empty())
}

/// Finds the `{`, `;` or end that terminates the statement starting at `start`.
fn scan_statement(bytes: &[u8], start: usize) -> Terminator {
    let mut pos = start;
    let mut parens: u32 = 0;
    while pos < bytes.len() {
        match bytes[pos] {
            b'/' if bytes.get(pos + 1) == Some(&b'*') => pos = skip_block_comment(bytes, pos + 2),
            b'/' if is_line_comment(bytes, pos) => pos = skip_line_comment(bytes, pos + 2),
            quote @ (b'"' | b'\'') => pos = skip_string(bytes, pos + 1, quote),
            b'#' | b'@' if bytes.get(pos + 1) == Some(&b'{') => {
                pos = (find_matching_brace(bytes, pos + 2) + 1).min(bytes.len());
            }
            b'(' => {
                parens += 1;
                pos += 1;
            }
            b')' => {
                parens = parens.saturating_sub(1);
                pos += 1;
            }
            b'{' if parens == 0 => return Terminator::Block(pos),
            b';' if parens == 0 => return Terminator::Semicolon(pos),
            _ => pos += 1,
        }
    }
    Terminator::End
}

/// Finds the `}` matching a `{` whose body starts at `from`; the end of input if unclosed.
fn find_matching_brace(bytes: &[u8], from: usize) -> usize {
    let mut pos = from;
    let mut depth: u32 = 1;
    while pos < bytes.len() {
        match bytes[pos] {
            b'/' if bytes.get(pos + 1) == Some(&b'*') => pos = skip_block_comment(bytes, pos + 2),
            b'/' if is_line_comment(bytes, pos) => pos = skip_line_comment(bytes, pos + 2),
            quote @ (b'"' | b'\'') => pos = skip_string(bytes, pos + 1, quote),
            b'{' => {
                depth += 1;
                pos += 1;
            }
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return pos;
                }
                pos += 1;
            }
            _ => pos += 1,
        }
    }
    bytes.len()
}

/// `//` starts a line comment unless it follows `:` or `(` (`http://`, `url(//cdn…)`).
fn is_line_comment(bytes: &[u8], pos: usize) -> bool {
    bytes[pos] == b'/'
        && bytes.get(pos + 1) == Some(&b'/')
        && (pos == 0 || !matches!(bytes[pos - 1], b':' | b'('))
}

/// Position after the `*/` that closes a comment whose text starts at `from`.
fn skip_block_comment(bytes: &[u8], from: usize) -> usize {
    let mut pos = from;
    while let Some(star) = memchr(b'*', &bytes[pos..]) {
        pos += star + 1;
        if bytes.get(pos) == Some(&b'/') {
            return pos + 1;
        }
    }
    bytes.len()
}

/// End of a standalone `// …` comment text, before its line break (`\r\n` or `\n`), so that the
/// break stays in `raws.before` of the next node.
fn skip_line_comment_text(bytes: &[u8], from: usize) -> usize {
    match memchr(b'\n', &bytes[from..]) {
        Some(i) => {
            let newline = from + i;
            if newline > from && bytes[newline - 1] == b'\r' {
                newline - 1
            } else {
                newline
            }
        }
        None => bytes.len(),
    }
}

/// Position after the line break that ends a `// …` comment inside a statement.
fn skip_line_comment(bytes: &[u8], from: usize) -> usize {
    memchr(b'\n', &bytes[from..]).map_or(bytes.len(), |i| from + i + 1)
}

/// Position after the closing `quote`, honouring `\` escapes.
fn skip_string(bytes: &[u8], from: usize, quote: u8) -> usize {
    let mut pos = from;
    while let Some(i) = memchr2(quote, b'\\', &bytes[pos..]) {
        pos += i;
        if bytes[pos] == quote {
            return pos + 1;
        }
        pos = (pos + 2).min(bytes.len());
    }
    bytes.len()
}

/// End of the ASCII identifier (`[A-Za-z0-9_-]*`) that starts at `from`.
fn scan_ident_end(bytes: &[u8], from: usize) -> usize {
    bytes[from..]
        .iter()
        .position(|&b| !(b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        .map_or(bytes.len(), |i| from + i)
}

/// `getPreviousNonSharedLineCommentNode`: the previous sibling, looking through comments that
/// share a line with the node before them.
fn previous_non_shared_line_comment<'b, 'a>(
    source: &str,
    children: &'b [Child<'a>],
    idx: usize,
) -> Option<&'b Child<'a>> {
    (0..idx).rev().map(|i| &children[i]).find(|candidate| {
        let is_shared_comment = matches!(candidate.kind, Kind::Comment)
            && candidate.before_start != 0
            && shares_line_with_previous(source, candidate);
        // The first child has no previous node to share a line with.
        let is_first = std::ptr::eq(*candidate, &children[0]);
        !(is_shared_comment && !is_first)
    })
}

/// `isFirstNested`: the first child, or the first child after a comment that sits on the line of
/// the opening `{`.
fn is_first_nested(source: &str, children: &[Child<'_>], idx: usize) -> bool {
    idx == 0
        || (idx == 1
            && matches!(children[0].kind, Kind::Comment)
            && shares_line_with_previous(source, &children[0]))
}

/// `true` when no line break separates the node from what comes before it.
fn shares_line_with_previous(source: &str, child: &Child<'_>) -> bool {
    memchr(b'\n', &source.as_bytes()[child.before_start..child.start]).is_none()
}

/// `hasEmptyLine`: `/\n[\r\t ]*\n/`.
fn has_empty_line(before: &str) -> bool {
    let mut after_line_break = false;
    for &byte in before.as_bytes() {
        match byte {
            b'\n' => {
                if after_line_break {
                    return true;
                }
                after_line_break = true;
            }
            b'\r' | b'\t' | b' ' => {}
            _ => after_line_break = false,
        }
    }
    false
}

/// `context.newline`: the style of the first line break in the file.
fn detect_newline(source: &str) -> &'static str {
    match memchr(b'\n', source.as_bytes()) {
        Some(i) if i > 0 && source.as_bytes()[i - 1] == b'\r' => "\r\n",
        _ => "\n",
    }
}

/// Adds one line break to `before`, keeping the indentation that follows the last one.
fn add_empty_line(before: &str, newline: &str) -> String {
    match before.rfind('\n') {
        Some(last) => format!("{}{newline}{}", &before[..=last], &before[last + 1..]),
        None => format!("{newline}{newline}{before}"),
    }
}

/// Removes the empty lines from `before`, keeping one line break and the indentation.
fn remove_empty_lines(before: &str) -> String {
    let Some(first) = before.find('\n') else {
        return before.to_string();
    };
    let last = before.rfind('\n').unwrap_or(first);
    format!("{}{}", &before[..=first], &before[last + 1..])
}

fn offset(position: usize) -> u32 {
    u32::try_from(position).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_edit};
    use serde_json::json;

    const RULE_NAME: &str = AtRuleEmptyLineBefore::NAME;
    const EXPECTED: &str = "Expected empty line before at-rule";
    const REJECTED: &str = "Expected no empty line before at-rule";

    /// `(code, fixed, message, (line, column, end_line, end_column), (edit_start, edit_end, edit_text))`
    type RejectCase = (
        &'static str,
        &'static str,
        &'static str,
        (usize, usize, usize, usize),
        (u32, u32, &'static str),
    );

    // Stylelint's `stripIndent` templates lost their blank lines when pasted; the cases below
    // that were written that way are reconstructed from the `fix.range` values.

    fn shared_always_accept() -> Vec<&'static str> {
        vec![
            "a {} b {}",
            "@font-face {}",
            "a {}\n\n@media {}",
            "a {}\n\n@mEdIa {}",
            "a {}\n\n@MEDIA {}",
            "@keyframes foo {}\n\n@media {}",
            "@kEyFrAmEs foo {}\n\n@MeDia {}",
            "@KEYFRAMES foo {}\n\n@MEDIA {}",
            "@-webkit-keyframes foo {}\n\n@media {}",
            "@-webkit-keyframes foo {}\n\n@-webkit-keyframes bar {}",
            "a {}\r\n\r\n@media {}",
            "a {}\n\r\n@media {}",
        ]
    }

    fn shared_always_reject() -> Vec<RejectCase> {
        vec![
            (
                "a {} @media {}",
                "a {}\n\n @media {}",
                EXPECTED,
                (1, 6, 1, 15),
                (3, 4, "}\n\n"),
            ),
            (
                "a {} @mEdIa {}",
                "a {}\n\n @mEdIa {}",
                EXPECTED,
                (1, 6, 1, 15),
                (3, 4, "}\n\n"),
            ),
            (
                "a {} @MEDIA {}",
                "a {}\n\n @MEDIA {}",
                EXPECTED,
                (1, 6, 1, 15),
                (3, 4, "}\n\n"),
            ),
            (
                "@keyframes foo {} @media {}",
                "@keyframes foo {}\n\n @media {}",
                EXPECTED,
                (1, 19, 1, 28),
                (16, 17, "}\n\n"),
            ),
            (
                "@-webkit-keyframes foo {} @media {}",
                "@-webkit-keyframes foo {}\n\n @media {}",
                EXPECTED,
                (1, 27, 1, 36),
                (24, 25, "}\n\n"),
            ),
            (
                "@-webkit-keyframes foo {} @-webkit-keyframes bar {}",
                "@-webkit-keyframes foo {}\n\n @-webkit-keyframes bar {}",
                EXPECTED,
                (1, 27, 1, 52),
                (24, 25, "}\n\n"),
            ),
            (
                "a {}\n@media {}",
                "a {}\n\n@media {}",
                EXPECTED,
                (2, 1, 2, 10),
                (4, 5, "\n\n"),
            ),
            (
                "a {}\r\n@media {}",
                "a {}\r\n\r\n@media {}",
                EXPECTED,
                (2, 1, 2, 10),
                (5, 6, "\n\r\n"),
            ),
            (
                "a {}\n\n/* comment */\n@media {}",
                "a {}\n\n/* comment */\n\n@media {}",
                EXPECTED,
                (4, 1, 4, 10),
                (19, 20, "\n\n"),
            ),
            (
                "a {}\r\n\r\n/* comment */\r\n@media {}",
                "a {}\r\n\r\n/* comment */\r\n\r\n@media {}",
                EXPECTED,
                (4, 1, 4, 10),
                (22, 23, "\n\r\n"),
            ),
        ]
    }

    fn shared_never_accept() -> Vec<&'static str> {
        vec![
            "a {}\n\nb {}",
            "\n\n@font-face {}",
            "a {}\n@media {}",
            "a {} @media {}",
            "@keyframes foo {}\n@media {}",
            "@keyframes foo {} @media {}",
        ]
    }

    fn shared_never_reject() -> Vec<RejectCase> {
        vec![
            (
                "a {}\n\n@media {}",
                "a {}\n@media {}",
                REJECTED,
                (3, 1, 3, 10),
                (5, 6, ""),
            ),
            (
                "a {}\r\n\r\n@media {}",
                "a {}\r\n@media {}",
                REJECTED,
                (3, 1, 3, 10),
                (6, 8, ""),
            ),
            (
                "@keyframes foo {}\n/* comment */\n\n@media {}",
                "@keyframes foo {}\n/* comment */\n@media {}",
                REJECTED,
                (4, 1, 4, 10),
                (32, 33, ""),
            ),
            (
                "@keyframes foo {}\r\n/* comment */\r\n\r\n@media {}",
                "@keyframes foo {}\r\n/* comment */\r\n@media {}",
                REJECTED,
                (4, 1, 4, 10),
                (34, 36, ""),
            ),
        ]
    }

    /// Runs the cases twice, like Stylelint: with `fix`, and with `computeEditInfo`.
    fn assert_fix_and_edits(config: Value, pass: &[&str], cases: &[RejectCase]) {
        let fail: Vec<_> = cases
            .iter()
            .map(|&(code, fixed, msg, span, _)| reject(code, fixed, msg, span))
            .collect();
        Tester::new(RULE_NAME, config.clone(), pass, &fail)
            .with_fix(true)
            .test();

        let fail_edits: Vec<_> = cases
            .iter()
            .map(|&(code, _, msg, span, edit)| reject_edit(code, msg, span, edit))
            .collect();
        Tester::new(RULE_NAME, config, [], &fail_edits)
            .with_compute_edit_info(true)
            .test();
    }

    fn assert_merged_always(
        config: Value,
        extra_pass: &[&'static str],
        extra_cases: &[RejectCase],
    ) {
        let mut pass = shared_always_accept();
        pass.extend_from_slice(extra_pass);
        let mut cases = shared_always_reject();
        cases.extend_from_slice(extra_cases);
        assert_fix_and_edits(config, &pass, &cases);
    }

    fn assert_merged_never(config: Value, extra_pass: &[&'static str], extra_cases: &[RejectCase]) {
        let mut pass = shared_never_accept();
        pass.extend_from_slice(extra_pass);
        let mut cases = shared_never_reject();
        cases.extend_from_slice(extra_cases);
        assert_fix_and_edits(config, &pass, &cases);
    }

    // ---- Stylelint ports -------------------------------------------------------------

    #[test]
    fn stylelint_always() {
        assert_merged_always(json!("always"), &["a {\n\n  @mixin foo;\n}"], &[]);
    }

    #[test]
    fn stylelint_always_except_blockless_after_blockless() {
        let pass = [
            "a {\n\n  @mixin foo;\n}",
            "@keyframes foo {}\n\n@import 'x.css'",
            "@import 'x.css';\n@import 'y.css'",
            "@import 'x.css';",
        ];
        let cases = [
            (
                "@keyframes foo {}\n@import 'x.css'",
                "@keyframes foo {}\n\n@import 'x.css'",
                EXPECTED,
                (2, 1, 2, 16),
                (17, 18, "\n\n"),
            ),
            (
                "@import 'x.css';\n\n@import 'y.css'",
                "@import 'x.css';\n@import 'y.css'",
                REJECTED,
                (3, 1, 3, 16),
                (17, 18, ""),
            ),
        ];
        assert_merged_always(
            json!(["always", { "except": ["blockless-after-blockless"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_always_except_blockless_after_blockless_without_shared_cases() {
        let pass = vec![
            "@import 'y.css'; @import 'x.css';",
            "@charset \"UTF-8\";\n@import url(x.css); /* comment */\n@import url(y.css);",
        ];
        let cases = vec![
            (
                "@keyframes foo {}\n@import 'x.css'",
                "@keyframes foo {}\n\n@import 'x.css'",
                EXPECTED,
                (2, 1, 2, 16),
                (17, 18, "\n\n"),
            ),
            (
                "@import 'x.css';\n\n@import 'y.css'",
                "@import 'x.css';\n@import 'y.css'",
                REJECTED,
                (3, 1, 3, 16),
                (17, 18, ""),
            ),
        ];
        assert_fix_and_edits(
            json!(["always", { "except": ["blockless-after-blockless"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_always_ignore_blockless_after_blockless() {
        let pass = vec!["@charset 'UTF-8'; @import 'x.css';"];
        let cases = vec![
            (
                "@import 'x.css'; @media {};",
                "@import 'x.css';\n\n @media {};",
                EXPECTED,
                (1, 18, 1, 27),
                (15, 16, ";\n\n"),
            ),
            (
                "@import 'test'; @include mixin(1) { @content; };",
                "@import 'test';\n\n @include mixin(1) { @content; };",
                EXPECTED,
                (1, 17, 1, 48),
                (14, 15, ";\n\n"),
            ),
        ];
        assert_fix_and_edits(
            json!(["always", { "ignore": ["blockless-after-blockless"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_always_ignore_after_comment() {
        let pass = vec![
            "/* foo */\n@media {}",
            "/* foo */\n\n@media{}",
            "/* foo */\r\n\r\n@media {}",
        ];
        let cases = vec![
            (
                "a {} @media {}",
                "a {}\n\n @media {}",
                EXPECTED,
                (1, 6, 1, 15),
                (3, 4, "}\n\n"),
            ),
            (
                "bar {} /* foo */\n@media {}",
                "bar {} /* foo */\n\n@media {}",
                EXPECTED,
                (2, 1, 2, 10),
                (16, 17, "\n\n"),
            ),
        ];
        assert_fix_and_edits(
            json!(["always", { "ignore": ["after-comment"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn supports_without_condition_is_reported_and_fixed() {
        // The parser rejects `@supports` without a condition; the parser retry
        // neutralizes the at-rule name while rules read the original text.
        let config = json!(["always", { "ignore": ["first-nested"] }]);
        let pass = vec![
            "@supports {\n  @media {}\n}",
            "@supports {\n\n  @media {}\n}",
        ];
        let cases = vec![
            (
                "@supports {\n  @media {}\n  @media{}\n}",
                "@supports {\n  @media {}\n\n  @media{}\n}",
                EXPECTED,
                (3, 3, 3, 11),
                (23, 24, "\n\n"),
            ),
            (
                "@supports (color: red) {\n  @media {}\n  @media{}\n}",
                "@supports (color: red) {\n  @media {}\n\n  @media{}\n}",
                EXPECTED,
                (3, 3, 3, 11),
                (36, 37, "\n\n"),
            ),
        ];
        Tester::new(
            RULE_NAME,
            config.clone(),
            &pass,
            Vec::<crate::tester::FailCase>::new(),
        )
        .test();
        assert_fix_and_edits(config, &[], &cases);
    }

    #[test]
    fn stylelint_always_except_inside_block() {
        let pass = [
            "a {\n  @mixin foo;\n  color: pink;\n}",
            "a {\n  color: pink;\n  @mixin foo;\n}",
        ];
        let cases = [
            (
                "a {\n\n  @mixin foo;\n  color: pink;\n}",
                "a {\n  @mixin foo;\n  color: pink;\n}",
                REJECTED,
                (3, 3, 3, 14),
                (4, 5, ""),
            ),
            (
                "a {\n\n  color: pink;\n\n  @mixin foo;\n}",
                "a {\n\n  color: pink;\n  @mixin foo;\n}",
                REJECTED,
                (5, 3, 5, 14),
                (20, 21, ""),
            ),
        ];
        assert_merged_always(
            json!(["always", { "except": ["inside-block"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_always_except_first_nested() {
        let pass = [
            "a {\n  @mixin foo;\n  color: pink;\n}",
            "a { /* comment */\n  @mixin foo;\n  color: pink;\n}",
        ];
        let cases = [
            (
                "a {\n  color: pink;\n  @mixin foo;\n}",
                "a {\n  color: pink;\n\n  @mixin foo;\n}",
                EXPECTED,
                (3, 3, 3, 14),
                (18, 19, "\n\n"),
            ),
            (
                "a {\n\n  @mixin foo;\n  color: pink;\n}",
                "a {\n  @mixin foo;\n  color: pink;\n}",
                REJECTED,
                (3, 3, 3, 14),
                (4, 5, ""),
            ),
            (
                "a {/* comment */\n\n  @mixin foo;\n  color: pink;\n}",
                "a {/* comment */\n  @mixin foo;\n  color: pink;\n}",
                REJECTED,
                (3, 3, 3, 14),
                (17, 18, ""),
            ),
        ];
        assert_merged_always(
            json!(["always", { "except": ["first-nested"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_always_ignore_inside_block() {
        let pass = [
            "a {\n  @mixin foo;\n  color: pink;\n}",
            "a {\n  color: pink;\n  @mixin foo;\n}",
            "a {\n\n  @mixin foo;\n  color: pink;\n}",
            "a {\n\n  color: pink;\n\n  @mixin foo;\n}",
        ];
        assert_merged_always(
            json!(["always", { "ignore": ["inside-block"] }]),
            &pass,
            &[],
        );
    }

    #[test]
    fn stylelint_always_except_blockless_after_blockless_and_inside_block() {
        let pass = [
            "a {\n  @mixin foo;\n  color: pink;\n}",
            "a {\n  color: pink;\n  @mixin foo;\n}",
            "@keyframes foo {}\n\n@import 'x.css'",
            "@import 'x.css';\n@import 'y.css'",
            "@import 'x.css';",
            "a {\n  @mixin foo;\n  @mixin bar;\n}",
        ];
        let cases = [
            (
                "@keyframes foo {}\n@import 'x.css'",
                "@keyframes foo {}\n\n@import 'x.css'",
                EXPECTED,
                (2, 1, 2, 16),
                (17, 18, "\n\n"),
            ),
            (
                "@import 'x.css';\n\n@import 'y.css'",
                "@import 'x.css';\n@import 'y.css'",
                REJECTED,
                (3, 1, 3, 16),
                (17, 18, ""),
            ),
            (
                "a {\n\n  @mixin foo;\n  color: pink;\n}",
                "a {\n  @mixin foo;\n  color: pink;\n}",
                REJECTED,
                (3, 3, 3, 14),
                (4, 5, ""),
            ),
            (
                "a {\n\n  color: pink;\n\n  @mixin foo;\n}",
                "a {\n\n  color: pink;\n  @mixin foo;\n}",
                REJECTED,
                (5, 3, 5, 14),
                (20, 21, ""),
            ),
        ];
        assert_merged_always(
            json!(["always", { "except": ["blockless-after-blockless", "inside-block"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_never() {
        assert_merged_never(json!("never"), &["a {\n  @mixin foo;\n}"], &[]);
    }

    #[test]
    fn stylelint_never_except_blockless_after_blockless() {
        let pass = [
            "a {\n  @mixin foo;\n}",
            "@keyframes foo {}\n@import 'x.css'",
            "@import 'x.css';\n\n@import 'y.css'",
            "@import 'x.css';",
        ];
        let cases = [
            (
                "@keyframes foo {}\n\n@import 'x.css'",
                "@keyframes foo {}\n@import 'x.css'",
                REJECTED,
                (3, 1, 3, 16),
                (18, 19, ""),
            ),
            (
                "@import 'x.css';\n@import 'y.css'",
                "@import 'x.css';\n\n@import 'y.css'",
                EXPECTED,
                (2, 1, 2, 16),
                (16, 17, "\n\n"),
            ),
        ];
        assert_merged_never(
            json!(["never", { "except": ["blockless-after-blockless"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_never_except_inside_block() {
        let pass = [
            "a {\n\n  @mixin foo;\n  color: pink;\n}",
            "a {\n  color: pink;\n\n  @mixin foo;\n}",
        ];
        let cases = [
            (
                "a {\n  @mixin foo;\n  color: pink;\n}",
                "a {\n\n  @mixin foo;\n  color: pink;\n}",
                EXPECTED,
                (2, 3, 2, 14),
                (3, 4, "\n\n"),
            ),
            (
                "a {\n\n  color: pink;\n  @mixin foo;\n}",
                "a {\n\n  color: pink;\n\n  @mixin foo;\n}",
                EXPECTED,
                (4, 3, 4, 14),
                (19, 20, "\n\n"),
            ),
        ];
        assert_merged_never(
            json!(["never", { "except": ["inside-block"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_never_except_first_nested() {
        let pass = ["a {\n\n  @mixin foo;\n  color: pink;\n}"];
        let cases = [
            (
                "a {\n  color: pink;\n\n  @mixin foo;\n}",
                "a {\n  color: pink;\n  @mixin foo;\n}",
                REJECTED,
                (4, 3, 4, 14),
                (19, 20, ""),
            ),
            (
                "a {\n  @mixin foo;\n  color: pink;\n}",
                "a {\n\n  @mixin foo;\n  color: pink;\n}",
                EXPECTED,
                (2, 3, 2, 14),
                (3, 4, "\n\n"),
            ),
        ];
        assert_merged_never(
            json!(["never", { "except": ["first-nested"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_never_ignore_blockless_after_blockless() {
        let pass = vec![
            "\n      @media {};\n      @import 'x.css';\n    ",
            "\n      @import 'x.css';\n      @import 'y.css';\n    ",
            "\n      @import 'x.css';\n\n      @import 'y.css';\n    ",
        ];
        let cases = vec![(
            "\n      @import 'x.css';\n\n      @media {};\n    ",
            "\n      @import 'x.css';\n      @media {};\n    ",
            REJECTED,
            (4, 7, 4, 16),
            (24, 25, ""),
        )];
        assert_fix_and_edits(
            json!(["never", { "ignore": ["blockless-after-blockless"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_never_ignore_after_comment() {
        let pass = vec![
            "/* foo */\n@media {}",
            "/* foo */\r\n\r\n@media {}",
            "/* foo */\n\n@media {}",
        ];
        let cases = vec![
            (
                "b {}\n\n@media {}",
                "b {}\n@media {}",
                REJECTED,
                (3, 1, 3, 10),
                (5, 6, ""),
            ),
            (
                "b {}\r\n\r\n@media {}",
                "b {}\r\n@media {}",
                REJECTED,
                (3, 1, 3, 10),
                (6, 8, ""),
            ),
            (
                "b {} /* comment */\n\n@media {}",
                "b {} /* comment */\n@media {}",
                REJECTED,
                (3, 1, 3, 10),
                (19, 20, ""),
            ),
        ];
        assert_fix_and_edits(
            json!(["never", { "ignore": ["after-comment"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_never_ignore_inside_block() {
        let pass = [
            "a {\n  @mixin foo;\n  color: pink;\n}",
            "a {\n  color: pink;\n  @mixin foo;\n}",
            "a {\n\n  @mixin foo;\n  color: pink;\n}",
            "a {\n\n  color: pink;\n\n  @mixin foo;\n}",
        ];
        assert_merged_never(json!(["never", { "ignore": ["inside-block"] }]), &pass, &[]);
    }

    #[test]
    fn stylelint_always_ignore_at_rules_else() {
        let pass = vec![
            "\n      @if(true) {\n      } @else {\n      }\n    ",
            "\n      @if(true) {\n      }\n      @else {\n      }\n    ",
            "\n      @if(true) {}\n\n      @else if(true) {\n      }  @else {\n      }\n    ",
        ];
        let cases = vec![
            (
                "\n      @if(true) {\n      } @else-mixin {\n      }\n    ",
                "\n      @if(true) {\n      }\n\n @else-mixin {\n      }\n    ",
                EXPECTED,
                (3, 9, 4, 8),
                (25, 26, "}\n\n"),
            ),
            (
                "\n      @if (true) {}\n      @if (false) {\n      }\n    ",
                "\n      @if (true) {}\n\n      @if (false) {\n      }\n    ",
                EXPECTED,
                (3, 7, 4, 8),
                (20, 21, "\n\n"),
            ),
        ];
        assert_fix_and_edits(
            json!(["always", { "ignoreAtRules": ["else"] }]),
            &pass,
            &cases,
        );
    }

    /// Stylelint passes a `RegExp` object; a JSON config can only carry the `/…/` string form.
    #[test]
    fn stylelint_always_ignore_at_rules_regexp_as_string() {
        let pass = vec!["\n\t\t\ta {}\n\t\t\t@--my-at-rule {}\n\t\t"];
        Tester::new(
            RULE_NAME,
            json!(["always", { "ignoreAtRules": "/^--my-/" }]),
            &pass,
            &[],
        )
        .test();
    }

    #[test]
    fn stylelint_always_ignore_at_rules_regex_string() {
        let pass = vec![
            "@keyframes {}; @an-element-mixin();",
            "\n      @if true {}\n      @else {\n      }\n    ",
        ];
        let cases = vec![(
            "\n      @else {\n        color: pink;\n      }\n      @if true {}\n    ",
            "\n      @else {\n        color: pink;\n      }\n\n      @if true {}\n    ",
            EXPECTED,
            (5, 7, 5, 18),
            (43, 44, "\n\n"),
        )];
        assert_fix_and_edits(
            json!(["always", { "ignoreAtRules": "/el/" }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_never_ignore_at_rules_else() {
        let pass = vec![
            "\n      @if(true) {\n      } @else {\n      }\n    ",
            "\n      @if(true) {\n      }\n\n      @else {\n      }\n    ",
            "\n      @if(true) {}\n\n      @else if(true) {}\n\n      @else {}\n    ",
        ];
        let cases = vec![
            (
                "\n      @if(true) {\n      }\n\n      @else-mixin {}\n    ",
                "\n      @if(true) {\n      }\n      @else-mixin {}\n    ",
                REJECTED,
                (5, 7, 5, 21),
                (27, 28, ""),
            ),
            (
                "\n      @if (true)\n      {}\n\n      @if (false) {\n      }\n    ",
                "\n      @if (true)\n      {}\n      @if (false) {\n      }\n    ",
                REJECTED,
                (5, 7, 6, 8),
                (27, 28, ""),
            ),
        ];
        assert_fix_and_edits(
            json!(["never", { "ignoreAtRules": ["else"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_never_ignore_at_rules_regex_string() {
        let pass = vec![
            "\n      @keyframes {}\n\n      @someelement-mixin();\n    ",
            "\n      @if true {}\n\n      @else {\n      }\n    ",
        ];
        let cases = vec![(
            "\n      @else {\n        color: pink;\n      }\n\n      @if true {}\n    ",
            "\n      @else {\n        color: pink;\n      }\n      @if true {}\n    ",
            REJECTED,
            (6, 7, 6, 18),
            (44, 45, ""),
        )];
        assert_fix_and_edits(json!(["never", { "ignoreAtRules": "/el/" }]), &pass, &cases);
    }

    #[test]
    fn stylelint_always_ignore_blockless_after_same_name_blockless() {
        let pass = [
            "@charset \"UTF-8\";\n\n@import url(x.css);\n@import url(y.css);",
            "a {\n\n  @extends .foo;\n  @extends .bar;\n\n  @include loop;\n  @include doo;\n}",
            "@charset \"UTF-8\";\n\n@import url(x.css); /* comment */\n@import url(y.css);",
        ];
        let cases = [
            (
                "@charset \"UTF-8\";\n@import url(x.css);\n@import url(y.css);",
                "@charset \"UTF-8\";\n\n@import url(x.css);\n@import url(y.css);",
                EXPECTED,
                (2, 1, 2, 20),
                (17, 18, "\n\n"),
            ),
            (
                "a {\n\n  @extends .foo;\n  @extends .bar;\n  @include loop;\n  @include doo;\n}",
                "a {\n\n  @extends .foo;\n  @extends .bar;\n\n  @include loop;\n  @include doo;\n}",
                EXPECTED,
                (5, 3, 5, 17),
                (38, 39, "\n\n"),
            ),
        ];
        assert_merged_always(
            json!(["always", { "ignore": ["blockless-after-same-name-blockless"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_always_except_blockless_after_same_name_blockless() {
        let pass = [
            "@charset \"UTF-8\";\n\n@import url(x.css);\n@import url(y.css);",
            "a {\n\n  @extends .foo;\n  @extends .bar;\n\n  @include loop;\n  @include doo;\n}",
            "@charset \"UTF-8\";\n\n@import url(x.css); /* comment */\n@import url(y.css);",
        ];
        let cases = [
            (
                "@charset \"UTF-8\";\n@import url(x.css);\n@import url(y.css);",
                "@charset \"UTF-8\";\n\n@import url(x.css);\n@import url(y.css);",
                EXPECTED,
                (2, 1, 2, 20),
                (17, 18, "\n\n"),
            ),
            (
                "a {\n\n  @extends .foo;\n  @extends .bar;\n  @include loop;\n  @include doo;\n}",
                "a {\n\n  @extends .foo;\n  @extends .bar;\n\n  @include loop;\n  @include doo;\n}",
                EXPECTED,
                (5, 3, 5, 17),
                (38, 39, "\n\n"),
            ),
        ];
        assert_merged_always(
            json!(["always", { "except": ["blockless-after-same-name-blockless"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_never_except_blockless_after_same_name_blockless() {
        let pass = [
            "@charset \"UTF-8\";\n@import url(x.css);\n\n@import url(y.css);",
            "a {\n  @extends .foo;\n\n  @extends .bar;\n  @include loop;\n\n  @include doo;\n}",
        ];
        let cases = [
            (
                "@charset \"UTF-8\";\n@import url(x.css);\n@import url(y.css);",
                "@charset \"UTF-8\";\n@import url(x.css);\n\n@import url(y.css);",
                EXPECTED,
                (3, 1, 3, 20),
                (37, 38, "\n\n"),
            ),
            (
                "a {\n  @extends .bar;\n  @include loop;\n  @include doo;\n}",
                "a {\n  @extends .bar;\n  @include loop;\n\n  @include doo;\n}",
                EXPECTED,
                (4, 3, 4, 16),
                (37, 38, "\n\n"),
            ),
        ];
        assert_merged_never(
            json!(["never", { "except": ["blockless-after-same-name-blockless"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_always_except_after_same_name() {
        let pass = vec![
            "@charset \"UTF-8\";\n\n@include x;\n@include y {}",
            "a {\n\n  @extends .foo;\n  @extends .bar;\n\n  @include y {}\n  @include x;\n}",
        ];
        let cases = vec![
            (
                "@charset \"UTF-8\";\n@include x;\n@include y {}",
                "@charset \"UTF-8\";\n\n@include x;\n@include y {}",
                EXPECTED,
                (2, 1, 2, 12),
                (17, 18, "\n\n"),
            ),
            (
                "a {\n\n  @extends .foo;\n  @extends .bar;\n  @include y {}\n  @include x;\n}",
                "a {\n\n  @extends .foo;\n  @extends .bar;\n\n  @include y {}\n  @include x;\n}",
                EXPECTED,
                (5, 3, 5, 16),
                (38, 39, "\n\n"),
            ),
        ];
        assert_fix_and_edits(
            json!(["always", { "except": ["after-same-name"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_never_except_after_same_name() {
        let pass = [
            "@charset \"UTF-8\";\n@include x;\n\n@include y {}",
            "a {\n  @extends .foo;\n\n  @extends .bar;\n  @include y {}\n\n  @include x;\n}",
        ];
        let cases = [
            (
                "@charset \"UTF-8\";\n@include x;\n@include y {}",
                "@charset \"UTF-8\";\n@include x;\n\n@include y {}",
                EXPECTED,
                (3, 1, 3, 14),
                (29, 30, "\n\n"),
            ),
            (
                "a {\n  @extends .bar;\n  @include x;\n  @include y {}\n}",
                "a {\n  @extends .bar;\n  @include x;\n\n  @include y {}\n}",
                EXPECTED,
                (4, 3, 4, 16),
                (34, 35, "\n\n"),
            ),
        ];
        assert_merged_never(
            json!(["never", { "except": ["after-same-name"] }]),
            &pass,
            &cases,
        );
    }

    #[test]
    fn stylelint_less_syntax() {
        let pass = vec![
            "\n        .someMixin() { margin: 0; }\n        span { .someMixin(); }\n      ",
            "\n        @myVariable: #f7f8f9;\n        span { background-color: @myVariable; }\n      ",
        ];
        Tester::new(RULE_NAME, json!("always"), &pass, &[])
            .with_custom_syntax("postcss-less")
            .with_compute_edit_info(true)
            .test();
    }

    // ---- Our own cases ---------------------------------------------------------------

    #[test]
    fn a_semicolon_after_a_block_is_not_part_of_the_reported_range() {
        let fail = vec![reject(
            "a {}\n@media {};",
            "a {}\n\n@media {};",
            EXPECTED,
            (2, 1, 2, 10),
        )];
        Tester::new(RULE_NAME, json!("always"), [], &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn a_blockless_at_rule_without_a_semicolon_ends_at_its_last_token() {
        let fail = vec![reject(
            "a {\n  color: red;\n  @include foo\n}",
            "a {\n  color: red;\n\n  @include foo\n}",
            EXPECTED,
            (3, 3, 3, 15),
        )];
        Tester::new(RULE_NAME, json!("always"), [], &fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn a_protocol_relative_url_does_not_hide_the_closing_brace() {
        let fail = vec![reject(
            "a { background: url(//cdn.example.com/a.png) }\n@media {}",
            "a { background: url(//cdn.example.com/a.png) }\n\n@media {}",
            EXPECTED,
            (2, 1, 2, 10),
        )];
        Tester::new(RULE_NAME, json!("always"), [], &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn a_page_selector_at_rule_is_checked() {
        let fail = vec![reject(
            "a {}\n@page :first {}",
            "a {}\n\n@page :first {}",
            EXPECTED,
            (2, 1, 2, 16),
        )];
        Tester::new(RULE_NAME, json!("always"), [], &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_content_at_rule_is_not_checked() {
        let pass = vec!["@mixin m {\n  a {}\n  @content;\n}"];
        Tester::new(RULE_NAME, json!("always"), &pass, &[])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn scss_line_comments_interpolation_and_non_ascii_text() {
        let pass = vec![
            "/* Привет мир 🎨 */\n\n@media (min-width: 700px) {}",
            "// комментарий\n\n@media #{$query} {}",
            "a {}\n@#{$interpolated} {}",
        ];
        let fail = vec![
            reject(
                "/* Привет */\n@media (min-width: 700px) {}",
                "/* Привет */\n\n@media (min-width: 700px) {}",
                EXPECTED,
                (2, 1, 2, 29),
            ),
            reject(
                "// комментарий\n@media #{$query} {}",
                "// комментарий\n\n@media #{$query} {}",
                EXPECTED,
                (2, 1, 2, 20),
            ),
        ];
        Tester::new(RULE_NAME, json!("always"), &pass, &fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn only_always_and_never_enable_the_rule() {
        for primary in [json!("sometimes"), json!(true), json!(1), json!(["always"])] {
            assert!(AtRuleEmptyLineBefore::from_configuration(Some(&primary), None).is_none());
        }
        assert!(AtRuleEmptyLineBefore::from_configuration(None, None).is_none());
        assert!(AtRuleEmptyLineBefore::from_configuration(Some(&json!("always")), None).is_some());
        assert!(AtRuleEmptyLineBefore::from_configuration(Some(&json!("never")), None).is_some());
    }

    #[test]
    fn secondary_options_are_read_into_their_own_switches() {
        let secondary = json!({
            "except": ["inside-block"],
            "ignore": ["after-comment"],
            "ignoreAtRules": ["else"],
        });
        let rule =
            AtRuleEmptyLineBefore::from_configuration(Some(&json!("never")), Some(&secondary))
                .unwrap();
        assert!(!rule.expect_empty_line);
        assert!(rule.except.has(Switches::INSIDE_BLOCK));
        assert!(!rule.except.has(Switches::AFTER_COMMENT));
        assert!(rule.ignore.has(Switches::AFTER_COMMENT));
        assert!(!rule.ignore.has(Switches::INSIDE_BLOCK));
        assert!(options_matches(&rule.ignore_at_rules, "else"));
    }

    // ---- Scanner ---------------------------------------------------------------------

    fn parse(source: &str) -> Vec<Child<'_>> {
        parse_children(source, 0, source.len())
    }

    #[test]
    fn a_stray_semicolon_belongs_to_the_leading_whitespace_of_the_next_node() {
        let source = "a {} ; @media {}";
        let children = parse(source);
        assert_eq!(children.len(), 2);
        let second = &children[1];
        assert_eq!(&source[second.before_start..second.start], " ; ");
    }

    #[test]
    fn a_double_slash_after_a_parenthesis_is_not_a_comment() {
        assert_eq!(parse("a { b: url(//x) }\n@media {}").len(), 2);
    }

    #[test]
    fn a_less_interpolated_selector_is_one_node() {
        assert_eq!(parse(".a-@{b} {}\n@media {}").len(), 2);
    }

    #[test]
    fn a_block_ends_before_the_semicolon_that_follows_it() {
        let children = parse("@media {};");
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].end, 9);
    }

    #[test]
    fn an_unterminated_statement_ends_before_trailing_whitespace() {
        let children = parse("@include foo \n");
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].end, 12);
    }

    #[test]
    fn an_empty_line_is_two_line_breaks_separated_only_by_blanks() {
        assert!(has_empty_line("\n\n"));
        assert!(has_empty_line("\r\n\r\n"));
        assert!(has_empty_line("\n \t\r\n"));
        assert!(!has_empty_line(""));
        assert!(!has_empty_line("\n  "));
        assert!(!has_empty_line("\n;\n"));
    }

    #[test]
    fn empty_lines_are_added_and_removed_around_the_indentation() {
        assert_eq!(add_empty_line("\n  ", "\n"), "\n\n  ");
        assert_eq!(add_empty_line(" ", "\r\n"), "\r\n\r\n ");
        assert_eq!(remove_empty_lines("\n\n  "), "\n  ");
        assert_eq!(remove_empty_lines(" "), " ");
    }

    #[test]
    fn the_newline_style_is_taken_from_the_first_line_break() {
        assert_eq!(detect_newline("a\r\nb\nc"), "\r\n");
        assert_eq!(detect_newline("a\nb\r\nc"), "\n");
        assert_eq!(detect_newline("abc"), "\n");
    }
}
