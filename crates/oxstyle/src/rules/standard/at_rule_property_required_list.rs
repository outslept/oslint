//! Specifies a list of required properties or descriptors for an at-rule
//! (`at-rule-property-required-list`).
//!
//! # Checked Constructs
//!
//! Standard CSS at-rules with `{ ... }` blocks are inspected:
//!
//! 1. **Configured at-rules** (ASCII case-insensitive):
//!    - Each configured at-rule block (such as `@font-face` or `@page`) must
//!      contain all required property or descriptor declarations as direct
//!      children.
//!    - Declarations inside nested child blocks (e.g. `@top-left` inside
//!      `@page`) do not satisfy the parent at-rule's required list.
//!
//! 2. **Ignored at-rules**:
//!    - Blockless at-rules.
//!    - Non-standard preprocessor constructs (`isStandardSyntaxAtRule`): Less
//!      variable declarations (`@var: ...`), Less mixin calls (`@mixin()`),
//!      and SCSS/Less interpolated at-rule names (`@#{$var}`, `@{var}`).
//!
//! # Options
//!
//! The primary option is an object that maps an at-rule name to a property
//! name or a list of property names. Anything else disables the rule.

use memchr::memchr;
use serde_json::Value;

use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{
        find_matching_brace_bounded, scan::for_each_standard_at_rule,
        skip_comment_or_string_bounded, skip_ws_and_comments_bounded,
    },
};

crate::define_oxstyle_rule! {
    /// Specify a list of required properties for an at-rule.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/at-rule-property-required-list>
    ///
    /// ### What it does
    ///
    /// Enforces that configured at-rule blocks (such as `@font-face` or `@page`)
    /// directly contain all required property or descriptor declarations.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, require `font-display` in every
    /// `@font-face`, so that
    /// [text shows while fonts load](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/At-rules/@font-face/font-display).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @font-face {
    ///     font-family: 'foo';
    ///     src: url('./fonts/foo.woff2') format('woff2');
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @font-face {
    ///     font-display: swap;
    ///     font-family: 'foo';
    ///     font-style: normal;
    ///     src: url('./fonts/foo.woff2') format('woff2');
    /// }
    /// ```
    "at-rule-property-required-list", restriction,
    short_description = "Specify a list of required properties for an at-rule.";
    #[derive(Debug, Clone)]
    pub struct AtRulePropertyRequiredList {
        /// Lowercased at-rule names, each with its lowercased, de-duplicated
        /// required properties in configuration order.
        required_by_at_rule: Vec<(String, Vec<String>)>,
    }
}

#[inline]
#[must_use]
fn expected(at_rule: &str, property: &str) -> String {
    format!("Expected property or descriptor \"{property}\" for at-rule \"{at_rule}\"")
}

impl AtRulePropertyRequiredList {
    /// Looks up the required properties for `at_rule_name` (ASCII case-insensitively).
    #[inline]
    #[must_use]
    fn required_props_for(&self, at_rule_name: &str) -> Option<&[String]> {
        self.required_by_at_rule
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(at_rule_name))
            .map(|(_, props)| props.as_slice())
    }
}

impl CssRule for AtRulePropertyRequiredList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        Some(Self {
            required_by_at_rule: parse_required_map(primary?)?,
        })
    }

    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        !self.required_by_at_rule.is_empty() && memchr(b'@', ctx.source.as_bytes()).is_some()
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        let bytes = source.as_bytes();
        for_each_standard_at_rule(source, |at_rule| {
            if !at_rule.has_block {
                return;
            }
            let Some(required) = self.required_props_for(at_rule.name) else {
                return;
            };
            if required.is_empty() {
                return;
            }
            let Some((open, close)) = block_bounds(bytes, at_rule.span.end as usize) else {
                return;
            };
            let mut found = vec![false; required.len()];
            mark_direct_declarations(bytes, open + 1, close, required, &mut found);
            for (property, present) in required.iter().zip(&found) {
                if !*present {
                    ctx.report(
                        Self::NAME,
                        at_rule.span,
                        expected(at_rule.at_name, property),
                    );
                }
            }
        });
    }
}

crate::impl_rule_runner!(AtRulePropertyRequiredList, run_once);

/// Parses `{ "at-rule": "prop" | ["prop", ...] }`. Returns `None` for any other shape.
fn parse_required_map(primary: &Value) -> Option<Vec<(String, Vec<String>)>> {
    let object = primary.as_object()?;
    let mut map: Vec<(String, Vec<String>)> = Vec::with_capacity(object.len());
    for (key, value) in object {
        let key = key.to_lowercase();
        let index = if let Some(index) = map.iter().position(|(existing, _)| *existing == key) {
            index
        } else {
            map.push((key, Vec::new()));
            map.len() - 1
        };
        let props = &mut map[index].1;
        match value {
            Value::String(name) => push_unique(props, name),
            Value::Array(items) => {
                for item in items {
                    push_unique(props, item.as_str()?);
                }
            }
            _ => return None,
        }
    }
    Some(map)
}

fn push_unique(props: &mut Vec<String>, raw: &str) {
    let lowered = raw.to_lowercase();
    if !props.contains(&lowered) {
        props.push(lowered);
    }
}

/// Returns the positions of `{` and its matching `}` for the at-rule whose
/// keyword ends at `from`.
#[must_use]
fn block_bounds(bytes: &[u8], from: usize) -> Option<(usize, usize)> {
    let open = header_end(bytes, from);
    if bytes.get(open) != Some(&b'{') {
        return None;
    }
    let close = find_matching_brace_bounded(bytes, open, bytes.len())?;
    Some((open, close))
}

/// Finds the end of an at-rule header: the position of `{`, `;`, `}` or EOF.
/// Interpolations (`#{...}`, `@{...}`) do not end the header.
#[must_use]
fn header_end(bytes: &[u8], mut pos: usize) -> usize {
    let len = bytes.len();
    let mut paren_depth: u32 = 0;
    while pos < len {
        if let Some(next) = skip_comment_or_string_bounded(bytes, pos, 0, len) {
            pos = next;
            continue;
        }
        match bytes[pos] {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b'{' if paren_depth == 0 => {
                if pos > 0 && matches!(bytes[pos - 1], b'#' | b'@') {
                    pos = find_matching_brace_bounded(bytes, pos, len).map_or(len, |c| c + 1);
                    continue;
                }
                return pos;
            }
            b';' | b'}' if paren_depth == 0 => return pos,
            _ => {}
        }
        pos += 1;
    }
    len
}

/// Marks in `found` every required property that is declared as a direct
/// child inside `start..end` (the inside of a block). Nested blocks are skipped.
fn mark_direct_declarations(
    bytes: &[u8],
    start: usize,
    end: usize,
    required: &[String],
    found: &mut [bool],
) {
    let mut pos = start;
    let mut statement_start = start;
    let mut colon: Option<usize> = None;
    let mut paren_depth: u32 = 0;
    while pos < end {
        if let Some(next) = skip_comment_or_string_bounded(bytes, pos, 0, end) {
            pos = next;
            continue;
        }
        match bytes[pos] {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b'{' if paren_depth == 0 => {
                let after = find_matching_brace_bounded(bytes, pos, end).map_or(end, |c| c + 1);
                let is_interpolation = pos > start && matches!(bytes[pos - 1], b'#' | b'@');
                pos = after;
                if !is_interpolation {
                    statement_start = pos;
                    colon = None;
                }
                continue;
            }
            b':' if paren_depth == 0 && colon.is_none() => colon = Some(pos),
            b';' if paren_depth == 0 => {
                mark_statement(bytes, statement_start, colon, required, found);
                statement_start = pos + 1;
                colon = None;
            }
            _ => {}
        }
        pos += 1;
    }
    mark_statement(bytes, statement_start, colon, required, found);
}

fn mark_statement(
    bytes: &[u8],
    start: usize,
    colon: Option<usize>,
    required: &[String],
    found: &mut [bool],
) {
    let Some(colon) = colon else { return };
    let Some(property) = property_name(bytes, start, colon) else {
        return;
    };
    if let Some(index) = required
        .iter()
        .position(|name| name.as_bytes().eq_ignore_ascii_case(property))
    {
        found[index] = true;
    }
}

/// Returns the property identifier in `start..end` (the text before `:`), or
/// `None` when the statement does not look like `name :`.
#[must_use]
fn property_name(bytes: &[u8], start: usize, end: usize) -> Option<&[u8]> {
    let start = skip_ws_and_comments_bounded(bytes, start, end);
    if start >= end || bytes[start] == b'@' {
        return None;
    }
    let mut prop_end = start;
    while prop_end < end {
        let b = bytes[prop_end];
        if b.is_ascii_whitespace()
            || (b == b'/' && prop_end + 1 < end && matches!(bytes[prop_end + 1], b'*' | b'/'))
        {
            break;
        }
        prop_end += 1;
    }
    if prop_end == start || skip_ws_and_comments_bounded(bytes, prop_end, end) != end {
        return None;
    }
    Some(&bytes[start..prop_end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    fn font_face_and_page() -> Value {
        json!({
            "font-face": ["font-display", "font-family"],
            "page": "margin"
        })
    }

    #[test]
    fn stylelint_font_face_and_page_required_props() {
        let pass = vec![
            "@font-face { font-display: auto; font-family: 'Arvo'; }",
            "@font-face { font-display: auto; font-family: 'Arvo'; src: url('abc'); /* IE9 */ }",
            "@FONT-FACE { FONT-DISPLAY: AUTO; FONT-FAMILY: 'ARVO'; }",
            "@page { padding: 0.5cm; margin: 1cm; }",
            "@counter-style counter { system: cyclic; }",
            "@mixin invalid-at-rule { @content; }",
        ];
        let fail = vec![
            reject(
                "@font-face { font-display: auto; }",
                None,
                expected("@font-face", "font-family"),
                (1, 1, 1, 11),
            ),
            reject(
                "@FONT-FACE { FONT-DISPLAY: AUTO; }",
                None,
                expected("@FONT-FACE", "font-family"),
                (1, 1, 1, 11),
            ),
            reject(
                "@font-face { font-family: 'Arvo'; font-weight: normal }",
                None,
                expected("@font-face", "font-display"),
                (1, 1, 1, 11),
            ),
            reject(
                "@page { padding: 0.5cm }",
                None,
                expected("@page", "margin"),
                (1, 1, 1, 6),
            ),
        ];
        Tester::new(
            AtRulePropertyRequiredList::NAME,
            font_face_and_page(),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn missing_properties_are_reported_in_configured_order() {
        let fail = vec![reject_warnings(
            "@font-face {}",
            None,
            vec![
                (expected("@font-face", "font-display"), (1, 1, 1, 11)),
                (expected("@font-face", "font-family"), (1, 1, 1, 11)),
            ],
        )];
        Tester::new(
            AtRulePropertyRequiredList::NAME,
            font_face_and_page(),
            [],
            &fail,
        )
        .test();
    }

    #[test]
    fn declarations_of_nested_blocks_do_not_satisfy_the_parent() {
        let fail = vec![reject(
            "@page { @top-left { margin: 1cm; } }",
            None,
            expected("@page", "margin"),
            (1, 1, 1, 6),
        )];
        Tester::new(
            AtRulePropertyRequiredList::NAME,
            font_face_and_page(),
            [],
            &fail,
        )
        .test();
    }

    #[test]
    fn an_at_rule_nested_in_another_at_rule_is_checked() {
        let pass = vec![
            "@media screen { @font-face { font-display: swap; font-family: 'Arvo'; } }",
            "/* Привет — мир */ @font-face { font-display: swap; font-family: 'Привет'; }",
        ];
        let fail = vec![reject(
            "@media screen { @font-face { font-display: swap; } }",
            None,
            expected("@font-face", "font-family"),
            (1, 17, 1, 27),
        )];
        Tester::new(
            AtRulePropertyRequiredList::NAME,
            font_face_and_page(),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn blockless_at_rules_are_ignored() {
        let pass = vec!["@font-face;", "@page;"];
        Tester::new(
            AtRulePropertyRequiredList::NAME,
            font_face_and_page(),
            &pass,
            &[],
        )
        .test();
    }

    #[test]
    fn a_last_declaration_without_semicolon_and_comments_before_the_colon_count() {
        let pass = vec![
            "@font-face { font-family: 'Arvo'; font-display: swap }",
            "@font-face { font-display /* comment */ : auto; font-family: 'Arvo'; }",
        ];
        Tester::new(
            AtRulePropertyRequiredList::NAME,
            font_face_and_page(),
            &pass,
            &[],
        )
        .test();
    }

    #[test]
    fn names_in_the_config_are_matched_ignoring_case() {
        let pass = vec![
            "@font-face { font-display: swap; }",
            "@Font-Face { Font-Display: swap }",
        ];
        let fail = vec![reject(
            "@font-face { font-family: a }",
            None,
            expected("@font-face", "font-display"),
            (1, 1, 1, 11),
        )];
        Tester::new(
            AtRulePropertyRequiredList::NAME,
            json!({ "FONT-FACE": ["FONT-DISPLAY"] }),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn duplicate_required_properties_are_reported_once() {
        let fail = vec![reject(
            "@page { padding: 0 }",
            None,
            expected("@page", "margin"),
            (1, 1, 1, 6),
        )];
        Tester::new(
            AtRulePropertyRequiredList::NAME,
            json!({ "page": ["margin", "margin", "MARGIN"] }),
            [],
            &fail,
        )
        .test();
    }

    #[test]
    fn an_empty_list_requires_nothing() {
        let pass = vec!["@page {}", "@page { padding: 0 }"];
        Tester::new(
            AtRulePropertyRequiredList::NAME,
            json!({ "page": [] }),
            &pass,
            &[],
        )
        .test();
    }

    #[test]
    fn invalid_options_disable_the_rule() {
        let build =
            |primary: Value| AtRulePropertyRequiredList::from_configuration(Some(&primary), None);
        assert!(build(json!({ "page": "margin" })).is_some());
        assert!(build(json!({ "page": ["margin", "size"] })).is_some());
        assert!(build(json!({})).is_some());
        assert!(build(json!(true)).is_none());
        assert!(build(json!(["page"])).is_none());
        assert!(build(json!({ "page": 1 })).is_none());
        assert!(build(json!({ "page": ["margin", 1] })).is_none());
        assert!(AtRulePropertyRequiredList::from_configuration(None, None).is_none());
    }

    #[test]
    fn preprocessor_non_standard_at_rules_are_ignored_in_scss() {
        let pass = vec![
            "@#{$font-face} { font-display: auto; }",
            "@font-#{$face} { font-display: auto; }",
            "@font-face // comment with ; and { before block\n{ font-display: auto; font-family: 'Arvo'; }",
        ];
        let fail = vec![reject(
            "@font-face // comment with ; and { before block\n{ font-display: auto; }",
            None,
            expected("@font-face", "font-family"),
            (1, 1, 1, 11),
        )];
        Tester::new(
            AtRulePropertyRequiredList::NAME,
            font_face_and_page(),
            &pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn interpolation_does_not_hide_declarations_or_end_the_prelude() {
        let pass = vec![
            "@page { margin: #{$x}; }",
            "@page #{$name} { margin: 1cm; }",
        ];
        Tester::new(
            AtRulePropertyRequiredList::NAME,
            font_face_and_page(),
            &pass,
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn a_nested_rule_with_a_pseudo_class_is_not_a_declaration() {
        let fail = vec![reject(
            "@page { a:hover { margin: 1px } }",
            None,
            expected("@page", "margin"),
            (1, 1, 1, 6),
        )];
        Tester::new(
            AtRulePropertyRequiredList::NAME,
            font_face_and_page(),
            [],
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn preprocessor_non_standard_at_rules_are_ignored_in_less() {
        let pass = vec![
            "@font-face: { font-display: auto; };",
            "@font-face();",
            "@{font-face} { font-display: auto; }",
        ];
        Tester::new(
            AtRulePropertyRequiredList::NAME,
            font_face_and_page(),
            &pass,
            &[],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
