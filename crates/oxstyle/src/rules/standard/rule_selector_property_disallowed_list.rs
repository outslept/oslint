//! Disallows configured properties for matching selectors (`rule-selector-property-disallowed-list`).
//!
//! # Checked Constructs
//!
//! 1. **Standard style rules (`isStandardSyntaxRule`)**: Matches the rule's
//!    raw selector string against the keys of the primary option object in
//!    configuration order, using the first matching entry (`selectors.find(...)`).
//! 2. **Direct declaration children (`declarationIsAChildOfRule`)**: Checks
//!    declarations belonging directly to the matched rule or nested inside
//!    at-rules (such as `@media` or `@supports`) within that rule, without
//!    leaking into nested style rules.
//! 3. **Non-standard syntax & keyframe exclusions**: Skips preprocessor
//!    rules with non-standard selectors (`%placeholder`, `.mixin()`,
//!    interpolations) and respects `ignore: ["keyframe-selectors"]`.

use crate::{
    context::LintContext,
    lint::{semantic::AstKind, standard::nearest_container_ancestor},
    utils::{OptionMatcher, ident_name, is_standard_syntax_selector, options_matches},
};
use oxc_css_parser::ast::{Declaration, QualifiedRule, SimpleBlock, Statement};

/// Formats the diagnostic message when a disallowed property is used for a matching selector.
#[must_use]
pub fn rejected_message(selector: &str, property: &str) -> String {
    format!("Disallowed property \"{property}\" for selector \"{selector}\"")
}

/// Strips a leading vendor prefix (e.g. `-webkit-`) from an identifier if present.
#[inline]
fn strip_vendor_prefix(s: &str) -> &str {
    if let Some(rest) = s.strip_prefix('-')
        && !rest.starts_with('-')
        && let Some(idx) = rest.find('-')
    {
        return &rest[idx + 1..];
    }
    s
}

/// Selector pattern matcher supporting exact strings, Rust regexes, and common
/// single-line negative-lookahead regexes used in Stylelint configurations.
#[derive(Debug, Clone)]
enum SelectorMatcher {
    /// Standard string or `/regex/` matcher.
    Standard(OptionMatcher),
    /// Matches any single-line selector that does not contain a match for the inner regex
    /// (`/^(?:(?!<inner>).)*$/` or `/^((?!<inner>).)*$/`).
    NotContaining { inner: regex::Regex, dot_all: bool },
    /// Matches any single-line selector that does not start with the inner regex
    /// (`/^(?!<inner>).*$/`).
    NotStartingWith { inner: regex::Regex, dot_all: bool },
}

impl SelectorMatcher {
    /// Parses a selector key string or `/regex/flags` literal.
    #[must_use]
    fn parse(raw: &str) -> Self {
        if let Some(rest) = raw.strip_prefix('/')
            && let Some(last_slash) = rest.rfind('/')
        {
            let pattern = &rest[..last_slash];
            let flags = &rest[last_slash + 1..];

            let inner_not_containing = pattern
                .strip_prefix("^((?!")
                .and_then(|s| s.strip_suffix(").)*$"))
                .or_else(|| {
                    pattern
                        .strip_prefix("^(?:(?!")
                        .and_then(|s| s.strip_suffix(").)*$"))
                });

            if let Some(inner_pat) = inner_not_containing
                && let Some(inner) = Self::compile_regex(inner_pat, flags)
            {
                return Self::NotContaining {
                    inner,
                    dot_all: flags.contains('s'),
                };
            }

            if let Some(inner_pat) = pattern
                .strip_prefix("^(?!")
                .and_then(|s| s.strip_suffix(").*$"))
                && let Some(inner) = Self::compile_regex(&format!("^(?:{inner_pat})"), flags)
            {
                return Self::NotStartingWith {
                    inner,
                    dot_all: flags.contains('s'),
                };
            }
        }

        Self::Standard(OptionMatcher::parse(raw))
    }

    /// Compiles a regex pattern with optional JS-style `i`, `m`, `s` flags.
    fn compile_regex(pattern: &str, flags: &str) -> Option<regex::Regex> {
        let mut flag_prefix = String::new();
        for ch in ['i', 'm', 's'] {
            if flags.contains(ch) {
                flag_prefix.push(ch);
            }
        }
        let full = if flag_prefix.is_empty() {
            pattern.to_string()
        } else {
            format!("(?{flag_prefix}){pattern}")
        };
        regex::Regex::new(&full).ok()
    }

    /// Returns `true` if `selector` matches this pattern.
    #[must_use]
    fn is_match(&self, selector: &str) -> bool {
        match self {
            Self::Standard(m) => m.is_match(selector),
            Self::NotContaining { inner, dot_all } => {
                (*dot_all || !selector.contains('\n')) && !inner.is_match(selector)
            }
            Self::NotStartingWith { inner, dot_all } => {
                (*dot_all || !selector.contains('\n')) && !inner.is_match(selector)
            }
        }
    }
}

crate::define_oxstyle_rule! {
    /// Disallow configured properties for matching selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/rule-selector-property-disallowed-list>
    ///
    /// ### What it does
    ///
    /// Set the primary option to an object mapping selector patterns to a
    /// property pattern or array of patterns. Both use exact strings or
    /// slash-delimited regexes. Only the first match against the full selector
    /// text applies. The restriction reaches nested at-rules but does not carry
    /// over to nested style rules. The secondary `ignore: ["keyframe-selectors"]`
    /// option skips rules inside `@keyframes`.
    ///
    /// With `{"a": ["color"]}`, this declaration is reported:
    ///
    /// ```css
    /// a { color: red; }
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, disallow `/^margin/` on `/^\.c-/`,
    /// so that components don't set their own outer spacing; `/^(margin|padding)/` on
    /// `/^(h[1-6]|p)$/` to limit element styles to typography.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: red; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { background: red; }
    /// ```
    "rule-selector-property-disallowed-list", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct RuleSelectorPropertyDisallowedList {
        /// Ordered pairs of `(selector_matcher, disallowed_property_matchers)`.
        entries: Vec<(SelectorMatcher, Vec<OptionMatcher>)>,
        /// Whether rules inside `@keyframes` (`ignore: ["keyframe-selectors"]`) are skipped.
        ignore_keyframe_selectors: bool,
    }
}

impl RuleSelectorPropertyDisallowedList {
    /// Creates a new rule instance from the configuration value.
    /// Creates a new rule instance from the configuration value.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Option<Self> {
        let (primary_obj, secondary_obj) = match primary {
            serde_json::Value::Object(map) => (map, None),
            serde_json::Value::Array(items) => (items.first()?.as_object()?, items.get(1)),
            _ => return None,
        };
        let mut raw_entries: Vec<_> = primary_obj.iter().collect();
        raw_entries.sort_by_key(|(key, _)| key.starts_with('/'));

        let mut entries = Vec::with_capacity(raw_entries.len());
        for (key, value) in raw_entries {
            let mut props = Vec::new();
            match value {
                serde_json::Value::String(s) => props.push(OptionMatcher::parse(s)),
                serde_json::Value::Array(items) => {
                    for item in items {
                        if let Some(s) = item.as_str() {
                            props.push(OptionMatcher::parse(s));
                        }
                    }
                }
                _ => {}
            }
            entries.push((SelectorMatcher::parse(key), props));
        }
        let ignore_keyframe_selectors = secondary_obj
            .and_then(|sec| sec.get("ignore"))
            .and_then(serde_json::Value::as_array)
            .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("keyframe-selectors")));
        Some(Self {
            entries,
            ignore_keyframe_selectors,
        })
    }

    /// Recursively checks declarations that are direct children of the matched rule
    /// or inside nested at-rules (`declarationIsAChildOfRule`), without crossing
    /// into nested style rules.
    fn check_block<'a>(
        &self,
        block: &'a SimpleBlock<'a>,
        selector: &str,
        props: &[OptionMatcher],
        ctx: &mut LintContext<'a>,
    ) {
        for statement in block.statements {
            match statement {
                Statement::Declaration(Declaration { name, .. }) => {
                    if let Some(prop) = ident_name(name)
                        && options_matches(props, prop)
                    {
                        ctx.report(Self::NAME, name.span(), rejected_message(selector, prop));
                    }
                }
                Statement::AtRule(at_rule) => {
                    if let Some(inner) = &at_rule.block {
                        self.check_block(inner, selector, props, ctx);
                    }
                }
                _ => {}
            }
        }
    }

    /// Checks a rule's selector and body if it is a standard CSS style rule.
    fn check_rule<'a>(
        &self,
        selector: &str,
        block: &'a SimpleBlock<'a>,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if selector.trim_end().ends_with(':') || !is_standard_syntax_selector(selector) {
            return;
        }

        if self.ignore_keyframe_selectors
            && matches!(
                nearest_container_ancestor(ctx, node),
                Some(AstKind::AtRule(at_rule))
                    if strip_vendor_prefix(at_rule.name.name).eq_ignore_ascii_case("keyframes")
            )
        {
            return;
        }

        if let Some((_, props)) = self
            .entries
            .iter()
            .find(|(matcher, _)| matcher.is_match(selector))
        {
            self.check_block(block, selector, props, ctx);
        }
    }
}

impl crate::rules::CssRule for RuleSelectorPropertyDisallowedList {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        RuleSelectorPropertyDisallowedList::from_config(primary)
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

crate::impl_rule_runner!(RuleSelectorPropertyDisallowedList, run = [QualifiedRule]);

impl RuleSelectorPropertyDisallowedList {
    fn check_qualified_rule<'a>(
        &self,
        rule: &'a QualifiedRule<'a>,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        let selector = ctx.slice(rule.selector.span);
        self.check_rule(selector, &rule.block, node, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_default_config() {
        let pass = vec![
            "a { background: red; }",
            "a { padding-top: 0px; }",
            "a { background-color: red; }",
            "a { b { color: red; } }",
            "b { & a { color: red; } }",
            "a[href=\"#\"] { color: red; }",
            "html.foo { color: red; }",
            "html[data-foo] { color: red; }",
        ];
        let fail = vec![
            reject(
                "a { color: red; }",
                None,
                rejected_message("a", "color"),
                (1, 5, 1, 10),
            ),
            reject(
                "a { background: red; color: red; }",
                None,
                rejected_message("a", "color"),
                (1, 22, 1, 27),
            ),
            reject(
                "a { @media screen { color: red; } }",
                None,
                rejected_message("a", "color"),
                (1, 21, 1, 26),
            ),
            reject(
                "a { margin-top: 0px; }",
                None,
                rejected_message("a", "margin-top"),
                (1, 5, 1, 15),
            ),
            reject_warnings(
                "a { color: red; margin-top: 0px; }",
                None,
                vec![
                    (rejected_message("a", "color"), (1, 5, 1, 10)),
                    (rejected_message("a", "margin-top"), (1, 17, 1, 27)),
                ],
            ),
            reject(
                "[data-foo] { font-size: 1rem; }",
                None,
                rejected_message("[data-foo]", "font-size"),
                (1, 14, 1, 23),
            ),
            reject(
                "html[data-foo] { font-size: 1px; }",
                None,
                rejected_message("html[data-foo]", "font-size"),
                (1, 18, 1, 27),
            ),
            reject(
                "b { a { color: red; } }",
                None,
                rejected_message("a", "color"),
                (1, 9, 1, 14),
            ),
            reject(
                "a { b { width: 100% } color: red; }",
                None,
                rejected_message("a", "color"),
                (1, 23, 1, 28),
            ),
        ];
        Tester::new(
            "rule-selector-property-disallowed-list",
            json!({"a": ["color", "/margin/"], "/foo/": "/size/"}),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn stylelint_single_string_property() {
        let fail = vec![reject(
            "a { color: red; }",
            None,
            rejected_message("a", "color"),
            (1, 5, 1, 10),
        )];
        Tester::new(
            "rule-selector-property-disallowed-list",
            json!({"a": "color"}),
            [],
            &fail,
        )
        .test();
    }

    #[test]
    fn stylelint_negative_lookahead_selector_regex() {
        let pass = vec![
            ".foo input { color: red; }",
            ".foo { & input { color: red; } }",
            "input .foo { color: red; }",
        ];
        let fail = vec![
            reject(
                ".foo form { color: red; }",
                None,
                rejected_message(".foo form", "color"),
                (1, 13, 1, 18),
            ),
            reject(
                ".search { & form { color: red; } }",
                None,
                rejected_message("& form", "color"),
                (1, 20, 1, 25),
            ),
            reject(
                "input { & .foo { color: red; } }",
                None,
                rejected_message("& .foo", "color"),
                (1, 18, 1, 23),
            ),
        ];
        Tester::new(
            "rule-selector-property-disallowed-list",
            json!({"/^((?!input).)*$/": "color"}),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn stylelint_ignore_keyframe_selectors() {
        let pass = vec!["@keyframes fade-in {\n\tfrom {\n\t\topacity: 0;\n\t}\n}"];
        Tester::new(
            "rule-selector-property-disallowed-list",
            json!([{ "/^[a-z]+$/": ["opacity"] }, { "ignore": ["keyframe-selectors"] }]),
            &pass,
            &[],
        )
        .test();
    }

    #[test]
    fn first_matching_selector_and_non_standard_rules() {
        // Only the first matching selector key ("a") applies, not "/^a/"
        let pass = vec!["a { font-size: 16px; }"];
        let fail = vec![reject(
            "a { color: red; }",
            None,
            rejected_message("a", "color"),
            (1, 5, 1, 10),
        )];
        Tester::new(
            "rule-selector-property-disallowed-list",
            json!({"a": "color", "/^a/": "font-size"}),
            &pass,
            &fail,
        )
        .test();

        // Non-standard SCSS and Less rules are skipped
        Tester::new(
            "rule-selector-property-disallowed-list",
            json!({"/foo/": "color"}),
            ["%foo { color: red; }", ".foo-#{$bar} { color: red; }"],
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            "rule-selector-property-disallowed-list",
            json!({"/foo/": "color"}),
            [".foo() { color: red; }"],
            &[],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
