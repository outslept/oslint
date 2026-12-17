//! Limits the number of pseudo-classes in a selector (`selector-max-pseudo-class`).
//!
//! # Checked Constructs
//!
//! 1. **Each complex selector in a standard style rule**: Walks all pseudo
//!    selectors, including those nested inside functional pseudo-classes and
//!    pseudo-elements (`:not(:first-child:lang(en))`, `::slotted(:hover)`),
//!    and counts every pseudo-class.
//! 2. **Pseudo-element exclusions**: Excludes CSS3 double-colon pseudo-elements
//!    (`::before`, `::after`, `::slotted(...)`, etc.) and CSS1/CSS2 legacy
//!    single-colon pseudo-elements (`:before`, `:after`, `:first-line`,
//!    `:first-letter`, matched case-insensitively) per
//!    `levelOneAndTwoPseudoElements`.
//! 3. **Non-standard exclusions**: Ignores keyframe blocks, Less detached
//!    rulesets, Less mixins, and selectors containing preprocessor
//!    interpolations (`#{...}`, `@{...}`) per `isStandardSyntaxRule`.

use oxc_css_parser::ast::QualifiedRule;

use crate::{
    context::LintContext,
    utils::{
        LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, find_matching_paren_escaped,
        for_each_non_interpolated_selector, in_set_ignore_case, skip_escape,
        skip_ident_with_escapes, skip_selector_attribute_brackets,
        strip_selector_comments_and_strings,
    },
};

/// Type alias for the [`R`] rule struct.
pub type SelectorMaxPseudoClass = R;

/// Formats the diagnostic message when a selector exceeds the maximum pseudo-class count.
#[must_use]
pub fn expected_message(selector: &str, max: u64) -> String {
    format!("Too many pseudo-classes in \"{selector}\", maximum {max}")
}

crate::define_oslint_rule! {
    /// Limits the number of pseudo-classes in each selector.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-max-pseudo-class>
    ///
    /// ### What it does
    ///
    /// Set to a non-negative integer. Legacy single-colon pseudo-elements such as
    /// `:before` do not count. Does not fix violations.
    ///
    /// Example: `a:hover {}` exceeds a maximum of `0`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, limit selectors to `2`
    /// pseudo-classes, so that selectors stay readable.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a:first-child:focus {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {}
    /// ```
    "selector-max-pseudo-class", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct R {
        /// Maximum allowed pseudo-classes per complex selector.
        max: u64,
    }
}

impl R {
    /// Constructs the rule from its primary configuration value.
    #[must_use]
    pub fn from_config(p: &serde_json::Value) -> Option<Self> {
        Some(Self { max: p.as_u64()? })
    }
}

impl crate::rules::CssRule for R {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        R::from_config(primary)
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

crate::impl_rule_runner!(R, run = [QualifiedRule]);

impl R {
    fn check_qualified_rule<'a>(
        &self,
        rule: &'a QualifiedRule<'a>,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if node.flags().in_keyframes() || node.flags().in_less_detached() {
            return;
        }
        let source = ctx.source;
        for_each_non_interpolated_selector(source, rule, |stripped_span, selector_str| {
            let c = count_pseudo_classes(selector_str);
            if c as u64 > self.max {
                ctx.report(
                    Self::NAME,
                    stripped_span,
                    expected_message(selector_str, self.max),
                );
            }
        });
    }
}

/// Counts pseudo-classes in `selector_str` after stripping comments and string literals.
fn count_pseudo_classes(selector_str: &str) -> usize {
    let stripped = strip_selector_comments_and_strings(selector_str);
    count_pseudo_classes_recursive(&stripped)
}

/// Recursively counts pseudo-classes in `s`, excluding `::*` pseudo-elements and
/// legacy single-colon pseudo-elements (`:before`, `:after`, `:first-line`, `:first-letter`).
fn count_pseudo_classes_recursive(s: &str) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut count = 0;
    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if b == b'[' {
            i = skip_selector_attribute_brackets(s, i);
            continue;
        }
        if b == b':' {
            let colon_start = i;
            while i < len && bytes[i] == b':' {
                i += 1;
            }
            let colon_count = i - colon_start;
            let name_start = i;
            i = skip_ident_with_escapes(s, name_start);
            let name = &s[name_start..i];
            if colon_count == 1
                && !name.is_empty()
                && !in_set_ignore_case(LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, name)
            {
                count += 1;
            }
            if i < len && bytes[i] == b'(' {
                let args_start = i + 1;
                let close_idx = find_matching_paren_escaped(s, i);
                let inner = &s[args_start..close_idx];
                i = (close_idx + 1).min(len);
                count += count_pseudo_classes_recursive(inner);
            }
            continue;
        }
        i += 1;
    }
    count
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::expected_message as expected;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = super::R::NAME;

    #[test]
    fn max_0() {
        let pass = [
            "",
            "a {}",
            "@import \"foo.css\";",
            "a {}",
            ".foo { .bar { .baz {} } }",
            "a:before {}",
            "a::before {}",
            "/* stylelint-disable-next-line selector-max-pseudo-class */\na:first-child, /* stylelint-disable-next-line selector-max-pseudo-class */\na:first-child,\n/* stylelint-disable-next-line selector-max-pseudo-class */\na:first-child\n{}",
        ];
        let fail = [
            reject(":global {}", None, expected(":global", 0), (1, 1, 1, 8)),
            reject(
                "a:first-child {}",
                None,
                expected("a:first-child", 0),
                (1, 1, 1, 14),
            ),
            reject(
                "a,\na:first-child {}",
                None,
                expected("a:first-child", 0),
                (2, 1, 2, 14),
            ),
        ];
        Tester::new(NAME, json!([0]), pass, fail).test();
    }

    #[test]
    fn scss_max_0() {
        let fail = [
            reject(
                "a { &:hover {}}",
                None,
                expected("&:hover", 0),
                (1, 5, 1, 12),
            ),
            reject(
                ":global { @include test {} }",
                None,
                expected(":global", 0),
                (1, 1, 1, 8),
            ),
            reject(
                "a:first-child { @include test {} }",
                None,
                expected("a:first-child", 0),
                (1, 1, 1, 14),
            ),
            reject(
                "a,\na:first-child { @include test {} }",
                None,
                expected("a:first-child", 0),
                (2, 1, 2, 14),
            ),
            reject(
                "@include test { a { &:hover {}} }",
                None,
                expected("&:hover", 0),
                (1, 21, 1, 28),
            ),
            reject_warnings(
                "/* a comment */\na:first-child, /* a comment */\na:first-child,\n/* a comment */\na:first-child\n{}",
                None,
                vec![
                    (expected("a:first-child", 0), (2, 1, 2, 14)),
                    (expected("a:first-child", 0), (3, 1, 3, 14)),
                    (expected("a:first-child", 0), (5, 1, 5, 14)),
                ],
            ),
        ];
        Tester::new(NAME, json!([0]), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn max_1() {
        let pass = [
            "a:first-child {}",
            ".foo .bar:first-child {}",
            ".foo > .bar:first-child {}",
            "a::before:hover {}",
            ".foo:hover, \n.bar:hover {}",
        ];
        let fail = [
            reject(
                "a:first:focus {}",
                None,
                expected("a:first:focus", 1),
                (1, 1, 1, 14),
            ),
            reject(
                "a:not(:first-child) {}",
                None,
                expected("a:not(:first-child)", 1),
                (1, 1, 1, 20),
            ),
            reject(
                "a::before:first:focus {}",
                None,
                expected("a::before:first:focus", 1),
                (1, 1, 1, 22),
            ),
            reject(
                ".foo .bar:first-child:hover {}",
                None,
                expected(".foo .bar:first-child:hover", 1),
                (1, 1, 1, 28),
            ),
            reject(
                ".foo > bar:nth-child(2):focus {}",
                None,
                expected(".foo > bar:nth-child(2):focus", 1),
                (1, 1, 1, 30),
            ),
            reject(
                "input[type=file]:first-of-type:focus {}",
                None,
                expected("input[type=file]:first-of-type:focus", 1),
                (1, 1, 1, 37),
            ),
            reject(
                "a:not(:first-child:lang(en)) {}",
                None,
                expected("a:not(:first-child:lang(en))", 1),
                (1, 1, 1, 29),
            ),
        ];
        Tester::new(NAME, json!([1]), pass, fail).test();
    }

    #[test]
    fn scss_max_1() {
        let pass = [".foo:last-child { .bar:first-child { .baz:visited {} } }"];
        Tester::new(NAME, json!([1]), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn max_2() {
        let pass = ["a:first:hover {}"];
        let fail = [reject(
            "input:first-of-type:read-only:hover {}",
            None,
            expected("input:first-of-type:read-only:hover", 2),
            (1, 1, 1, 36),
        )];
        Tester::new(NAME, json!([2]), pass, fail).test();
    }

    #[test]
    fn extra_edge_cases() {
        let pass = [
            "a:BEFORE {}",
            "a:After {}",
            "a:first-line {}",
            "a:first-letter {}",
            "a[href=\"http://example.com\"] {}",
            "a\\:hover {}",
        ];
        let fail = [reject(
            "::slotted(a:hover) {}",
            None,
            expected("::slotted(a:hover)", 0),
            (1, 1, 1, 19),
        )];
        Tester::new(NAME, json!([0]), pass, fail).test();
    }
}
