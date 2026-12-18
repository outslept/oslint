//! Specifies a list of disallowed selectors (`selector-disallowed-list`).
//!
//! # Checked Constructs
//!
//! 1. **Rule selector lists (`splitList: false`, default)**: Matches the rule's
//!    full selector text (`getRuleSelector`) against the configured strings or
//!    regular expressions.
//! 2. **Individual selectors (`splitList: true`)**: Splits the selector list at
//!    top-level commas and checks each trimmed selector (`getStrippedSelectorSource`).
//! 3. **Non-standard exclusions**: Ignores non-standard preprocessor rules
//!    (`isStandardSyntaxRule`), rules inside blocks when
//!    `ignore: ["inside-block"]` is set, and keyframe rules when
//!    `ignore: ["keyframe-selectors"]` is set.

use oxc_css_parser::{Span, ast::QualifiedRule};
use regex::RegexBuilder;

use crate::{
    context::LintContext,
    utils::{is_standard_syntax_selector, secondary_bool, secondary_has_flag},
};

/// Formats the diagnostic message when a selector matches the disallowed list.
#[must_use]
pub fn reject_msg(selector: &str) -> String {
    format!("Disallowed selector \"{selector}\"")
}

/// Matcher for a single entry in the `selector-disallowed-list` primary option.
#[derive(Debug, Clone)]
enum SelectorMatcher {
    /// Exact substring or literal equality match (Stylelint `matchesStringOrRegExp` string semantics).
    Literal(String),
    /// Compiled regular expression pattern.
    Regex(regex::Regex),
}

impl SelectorMatcher {
    /// Parses a single JSON value into a `SelectorMatcher`.
    fn from_json(val: &serde_json::Value) -> Option<Self> {
        let s = val.as_str()?;
        if let Some((pattern, flags)) = parse_regex_literal(s) {
            let normalized = normalize_js_lookahead(&pattern);
            let mut builder = RegexBuilder::new(&normalized);
            if flags.contains('i') {
                builder.case_insensitive(true);
            }
            if flags.contains('m') {
                builder.multi_line(true);
            }
            if flags.contains('s') {
                builder.dot_matches_new_line(true);
            }
            let re = builder.build().ok()?;
            Some(Self::Regex(re))
        } else {
            Some(Self::Literal(s.to_owned()))
        }
    }

    /// Returns `true` if `selector` matches this matcher.
    fn is_match(&self, selector: &str) -> bool {
        match self {
            Self::Literal(lit) => selector == lit,
            Self::Regex(re) => re.is_match(selector),
        }
    }
}

/// Extracts `(pattern, flags)` if `s` is formatted as `/pattern/flags`.
fn parse_regex_literal(s: &str) -> Option<(String, String)> {
    if !s.starts_with('/') || s.len() < 2 {
        return None;
    }
    let last_slash = s.rfind('/')?;
    if last_slash == 0 {
        return None;
    }
    let flags = &s[last_slash + 1..];
    if !flags
        .chars()
        .all(|c| matches!(c, 'i' | 'm' | 's' | 'u' | 'g' | 'y' | 'd' | 'v'))
    {
        return None;
    }
    Some((s[1..last_slash].to_owned(), flags.to_owned()))
}

/// Rewrites common JS negative-lookahead idioms (such as `[,\s]?(?!\w).*$`)
/// into equivalent Rust `regex` syntax without look-around.
fn normalize_js_lookahead(pattern: &str) -> String {
    if let Some(prefix) = pattern.strip_suffix(r"[,\s]?(?!\w).*$") {
        format!(r"{prefix}(?:$|[^\w].*)")
    } else if let Some(prefix) = pattern.strip_suffix(r"(?!\w).*$") {
        format!(r"{prefix}(?:$|[^\w].*)")
    } else if let Some(prefix) = pattern.strip_suffix(r"(?!\w)") {
        format!(r"{prefix}(?:$|[^\w])")
    } else {
        pattern.to_owned()
    }
}

/// Parses the primary option into a list of `SelectorMatcher`s.
fn parse_matchers(primary: &serde_json::Value) -> Vec<SelectorMatcher> {
    match primary {
        serde_json::Value::String(_) => SelectorMatcher::from_json(primary).into_iter().collect(),
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(SelectorMatcher::from_json)
            .collect(),
        _ => Vec::new(),
    }
}

crate::define_oxstyle_rule! {
    /// Disallows selectors that match configured strings or patterns.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-disallowed-list>
    ///
    /// ### What it does
    ///
    /// Set to a string, a `/regex/`, or a list of either. The default is to match the
    /// whole trimmed selector list; set `splitList: true` to match each selector separately.
    /// Use `ignore: ["inside-block"]` to skip rules inside blocks. Does not fix violations.
    ///
    /// Example: `a > .foo {}` is disallowed by the literal `"a > .foo"`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, disallow `/^\.js-/` and
    /// `/\[data-testid/` if your tests own those selectors; a library's classes, e.g.
    /// `/^\.foo-/`, to avoid overriding its internals.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a > .foo {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// .foo {}
    /// ```
    "selector-disallowed-list", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorDisallowedList {
        /// Configured disallowed selector matchers.
        disallowed: Vec<SelectorMatcher>,
        /// Whether to ignore rules nested inside any block (`ignore: ["inside-block"]`).
        ignore_inside_block: bool,
        /// Whether to ignore rules inside `@keyframes` (`ignore: ["keyframe-selectors"]`).
        ignore_keyframe_selectors: bool,
        /// Whether to check each comma-separated selector individually (`splitList: true`).
        split_list: bool,
    }
}

impl SelectorDisallowedList {
    /// Constructs the rule from primary and optional secondary configuration.
    #[must_use]
    pub fn from_config(
        primary: &serde_json::Value,
        secondary: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Self {
        Self {
            disallowed: parse_matchers(primary),
            ignore_inside_block: secondary_has_flag(secondary, "ignore", "inside-block"),
            ignore_keyframe_selectors: secondary_has_flag(
                secondary,
                "ignore",
                "keyframe-selectors",
            ),
            split_list: secondary_bool(secondary, "splitList").unwrap_or(false),
        }
    }

    /// Returns `true` if `selector` matches any configured disallowed matcher.
    fn is_disallowed(&self, selector: &str) -> bool {
        self.disallowed.iter().any(|m| m.is_match(selector))
    }
}

impl crate::rules::CssRule for SelectorDisallowedList {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(SelectorDisallowedList::from_config(primary, secondary_map))
    }

    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::QualifiedRule(rule) = node.kind() else {
            return;
        };
        self.check_qualified_rule(rule, node, ctx);
    }
}

crate::impl_rule_runner!(SelectorDisallowedList, run = [QualifiedRule]);

impl SelectorDisallowedList {
    fn check_qualified_rule<'a>(
        &self,
        rule: &'a QualifiedRule<'a>,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if node.flags().in_less_detached() {
            return;
        }
        if self.ignore_keyframe_selectors && node.flags().in_keyframes() {
            return;
        }
        if self.ignore_inside_block
            && crate::lint::standard::nearest_container_ancestor(ctx, node).is_some()
        {
            return;
        }

        let full_raw = ctx.slice(rule.selector.span);
        if full_raw.trim_end().ends_with(':') || !is_standard_syntax_selector(full_raw) {
            return;
        }

        if self.split_list {
            for sel in rule.selector.selectors {
                let raw = ctx.slice(sel.span);
                let leading_ws = raw.len() - raw.trim_start().len();
                let trimmed = raw.trim();
                if self.is_disallowed(trimmed) {
                    let span = Span {
                        start: sel.span.start + leading_ws as u32,
                        end: sel.span.start + (leading_ws + trimmed.len()) as u32,
                    };
                    ctx.report(Self::NAME, span, reject_msg(trimmed));
                }
            }
        } else {
            let leading_ws = full_raw.len() - full_raw.trim_start().len();
            let trimmed = full_raw.trim();
            if self.is_disallowed(trimmed) {
                let span = Span {
                    start: rule.selector.span.start + leading_ws as u32,
                    end: rule.selector.span.start + (leading_ws + trimmed.len()) as u32,
                };
                ctx.report(Self::NAME, span, reject_msg(trimmed));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_start, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_array_of_string_and_regex() {
        let pass = vec![
            "a {}",
            ".foo {}",
            "a\n>\n.foo {}",
            ".bar > a > .foo {}",
            ".foo > a {}",
            ".data-auto {}",
            "a[href] {}",
        ];
        let fail = vec![
            reject("a > .foo {}", None, reject_msg("a > .foo"), (1, 1, 1, 9)),
            reject(
                "a[data-auto=\"1\"] {}",
                None,
                reject_msg("a[data-auto=\"1\"]"),
                (1, 1, 1, 17),
            ),
            reject(
                "a[data-auto] {}",
                None,
                reject_msg("a[data-auto]"),
                (1, 1, 1, 13),
            ),
            reject(
                ".foo, [data-auto=\"1\"] {}",
                None,
                reject_msg(".foo, [data-auto=\"1\"]"),
                (1, 1, 1, 22),
            ),
        ];
        Tester::new(
            "selector-disallowed-list",
            json!(["a > .foo", "/\\[data-.+\\]/"]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn stylelint_ignore_inside_block_and_split_list() {
        let pass = vec![
            "a.foo {}",
            "a\n>\n.foo {}",
            ".bar > a > .foo {}",
            ".bar { .foo {} }",
            ".fooo {}",
            "/* stylelint-disable-next-line selector-disallowed-list */\n.foo, /* stylelint-disable-next-line selector-disallowed-list */\n.foo,\n/* stylelint-disable-next-line selector-disallowed-list */\n.foo\n{}",
        ];
        let fail = vec![
            reject(".foo {}", None, reject_msg(".foo"), (1, 1, 1, 5)),
            reject(
                ".foo > .bar {}",
                None,
                reject_msg(".foo > .bar"),
                (1, 1, 1, 12),
            ),
            reject(".foo, .bar {}", None, reject_msg(".foo"), (1, 1, 1, 5)),
            reject(".bar, .foo {}", None, reject_msg(".foo"), (1, 7, 1, 11)),
            reject_warnings(
                "/* a comment */\n.foo, /* a comment */\n.foo,\n/* a comment */\n.foo\n{}",
                None,
                vec![
                    (reject_msg(".foo"), (2, 1, 2, 5)),
                    (reject_msg(".foo"), (3, 1, 3, 5)),
                    (reject_msg(".foo"), (5, 1, 5, 5)),
                ],
            ),
        ];
        Tester::new(
            "selector-disallowed-list",
            json!([
                "/^\\.(foo)[,\\s]?(?!\\w).*$/",
                { "ignore": ["inside-block"], "splitList": true }
            ]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn stylelint_regex_child_combinator() {
        let pass = vec![".bar {}", ".foo .bar {}", ".bar { --baz: 1px; }"];
        let fail = vec![
            reject(".foo>.bar {}", None, reject_msg(".foo>.bar"), (1, 1, 1, 10)),
            reject(
                ".foo > .bar {}",
                None,
                reject_msg(".foo > .bar"),
                (1, 1, 1, 12),
            ),
            reject(
                ".foo > /*comment*/.bar {}",
                None,
                reject_msg(".foo > /*comment*/.bar"),
                (1, 1, 1, 23),
            ),
            reject(
                ".foo:hover > .bar {}",
                None,
                reject_msg(".foo:hover > .bar"),
                (1, 1, 1, 18),
            ),
            reject(
                ".foo > a > .bar {}",
                None,
                reject_msg(".foo > a > .bar"),
                (1, 1, 1, 16),
            ),
            reject(
                "a > .foo > .bar {}",
                None,
                reject_msg("a > .foo > .bar"),
                (1, 1, 1, 16),
            ),
            reject(
                "a, .foo > .bar {}",
                None,
                reject_msg("a, .foo > .bar"),
                (1, 1, 1, 15),
            ),
        ];
        Tester::new(
            "selector-disallowed-list",
            json!("/\\.foo[^>]*>.*\\.bar/"),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn stylelint_selector_list_string() {
        let pass = vec![".foo > a {}", ".bar, a {}"];
        let fail = vec![reject_start(
            ".foo, .bar {}",
            None,
            reject_msg(".foo, .bar"),
            (1, 1),
        )];
        Tester::new(
            "selector-disallowed-list",
            json!([".foo, .bar"]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn stylelint_ignore_keyframe_selectors() {
        let pass = vec![
            "@keyframes fade-in {\n\tfrom {}\n}",
            "@keyframes fade-in {\n\tto {}\n}",
            "@keyframes fade-in {\n\tfrom, to {}\n}",
        ];
        let fail = vec![
            reject(".from {}", None, reject_msg(".from"), (1, 1, 1, 6)),
            reject(".to {}", None, reject_msg(".to"), (1, 1, 1, 4)),
        ];
        Tester::new(
            "selector-disallowed-list",
            json!([["/[A-Z]/i"], { "ignore": ["keyframe-selectors"] }]),
            &pass,
            &fail,
        )
        .test();

        let pass_split = vec![
            "@keyframes fade-in {\n\tfrom {}\n}",
            "@keyframes fade-in {\n\tfrom, to {}\n}",
        ];
        Tester::new(
            "selector-disallowed-list",
            json!(["/from/", { "ignore": ["keyframe-selectors"], "splitList": true }]),
            &pass_split,
            &[],
        )
        .test();
    }

    #[test]
    fn ignores_non_standard_and_inside_at_rule_blocks() {
        let pass = vec![
            "@media (min-width: 10px) { .foo {} }",
            ":root { --custom-set: {}; }",
        ];
        Tester::new(
            "selector-disallowed-list",
            json!(["/^\\.foo/", { "ignore": ["inside-block"] }]),
            &pass,
            &[],
        )
        .test();

        Tester::new(
            "selector-disallowed-list",
            json!(["/^\\.foo/", { "ignore": ["inside-block"] }]),
            [".foo-#{$bar} {}"],
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            "selector-disallowed-list",
            json!(["/^\\.foo/", { "ignore": ["inside-block"] }]),
            [".foo() {}"],
            &[],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
