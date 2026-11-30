//! Disallows deprecated selectors (`selector-no-deprecated`).
//!
//! # Checked Constructs
//!
//! 1. **Deprecated pseudo-classes and pseudo-elements**: Scans selector lists
//!    (including nested functional pseudos) for deprecated pseudo-classes
//!    (`DEPRECATED_PSEUDO_CLASSES`) and pseudo-elements (`DEPRECATED_PSEUDO_ELEMENTS`).
//!    When a modern replacement exists (`:focus-ring` → `:focus-visible`,
//!    `:matches` / `:-webkit-any` / `:-moz-any` → `:is`, `:top-layer` / `:popup-open`
//!    → `:open`, `:user-error` → `:user-invalid`, `::content` → `::slotted`),
//!    reports `messages.expected` with an automatic fix; otherwise reports
//!    `messages.rejected`.
//! 2. **Deprecated HTML and SVG type selectors**: Walks selector ASTs (including
//!    functional pseudo arguments except `::part(...)`) for case-insensitive
//!    deprecated HTML type selectors (`DEPRECATED_HTML_TYPE_SELECTORS`) and
//!    case-sensitive deprecated SVG type selectors (`DEPRECATED_SVG_TYPE_SELECTORS`).
//! 3. **Non-standard exclusions**: Skips non-standard preprocessor rules via
//!    `is_standard_syntax_rule` and interpolated type selectors.

use oxc_css_parser::{
    Span,
    ast::{InterpolableIdent, QualifiedRule, SimpleSelector, TypeSelector, UnknownQualifiedRule},
};

use super::selector_type_no_unknown::walk_selectors;
use crate::{
    context::LintContext,
    fix::Fix,
    rules::Rule,
    utils::{
        DEPRECATED_HTML_TYPE_SELECTORS, DEPRECATED_PSEUDO_CLASSES, DEPRECATED_PSEUDO_ELEMENTS,
        DEPRECATED_SVG_TYPE_SELECTORS, OptionMatcher, in_set_ignore_case, is_standard_syntax_rule,
        options_matches, parse_option_matchers, selector_pseudos_nested,
    },
};

/// Formats the diagnostic message when a deprecated selector has a modern replacement.
#[must_use]
pub fn expected_message(unfixed: &str, fixed: &str) -> String {
    format!("Expected \"{unfixed}\" to be \"{fixed}\"")
}

/// Formats the diagnostic message when a deprecated selector has no direct replacement.
#[must_use]
pub fn rejected_message(selector: &str) -> String {
    format!("Deprecated selector \"{selector}\"")
}

/// Maps a lowercase deprecated pseudo-class name to its modern replacement, if any.
fn class_remap(name: &str) -> Option<&'static str> {
    match name {
        "focus-ring" => Some("focus-visible"),
        "matches" | "-webkit-any" | "-moz-any" => Some("is"),
        "top-layer" | "popup-open" => Some("open"),
        "user-error" => Some("user-invalid"),
        _ => None,
    }
}

/// Maps a lowercase deprecated pseudo-element name to its modern replacement, if any.
fn element_remap(name: &str) -> Option<&'static str> {
    match name {
        "content" => Some("slotted"),
        _ => None,
    }
}

crate::define_stx_lint! {
    /// Disallows deprecated CSS type selectors, pseudo-classes, and pseudo-elements.
    ///
    /// Set to `true`. `ignoreSelectors` accepts names without leading colons or
    /// `/regex/` patterns. Auto-fix replaces only pseudos with a known replacement;
    /// deprecated type selectors and other pseudos are reported without edits.
    ///
    /// Example: `a:focus-ring {}` is fixed to `a:focus-visible {}`.
    "selector-no-deprecated", restriction, fix = conditional;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorNoDeprecated {
        /// Selector/pseudo name matchers configured via `ignoreSelectors`.
        ignore: Vec<OptionMatcher>,
    }
}

impl SelectorNoDeprecated {
    /// Constructs the rule from optional secondary configuration.
    #[must_use]
    pub fn new(s: Option<&serde_json::Map<String, serde_json::Value>>) -> Self {
        Self {
            ignore: parse_option_matchers(s, "ignoreSelectors"),
        }
    }

    /// Scans `selector` for deprecated pseudo-classes and pseudo-elements.
    fn check_selector(&self, selector: Span, ctx: &mut LintContext<'_>) {
        let raw = ctx.slice(selector);
        for (vs, ve, ns, ne, is_el) in selector_pseudos_nested(raw) {
            let value = &raw[vs..ve];
            let name = &raw[ns..ne];
            let lower = name.to_ascii_lowercase();
            if options_matches(&self.ignore, name) {
                continue;
            }
            let span = Span {
                start: selector.start + vs as u32,
                end: selector.start + ve as u32,
            };
            if is_el {
                if !DEPRECATED_PSEUDO_ELEMENTS.contains(&lower.as_str()) {
                    continue;
                }
                if let Some(remap) = element_remap(&lower) {
                    let mapped = format!("::{remap}");
                    ctx.report_with_fix(
                        Rule::name(self),
                        span,
                        expected_message(value, &mapped),
                        Fix::single(span, mapped),
                    );
                } else {
                    ctx.report(Rule::name(self), span, rejected_message(value));
                }
            } else {
                if !DEPRECATED_PSEUDO_CLASSES.contains(&lower.as_str()) {
                    continue;
                }
                if let Some(remap) = class_remap(&lower) {
                    let mapped = format!(":{remap}");
                    ctx.report_with_fix(
                        Rule::name(self),
                        span,
                        expected_message(value, &mapped),
                        Fix::single(span, mapped),
                    );
                } else {
                    ctx.report(Rule::name(self), span, rejected_message(value));
                }
            }
        }
    }
}

impl Rule for SelectorNoDeprecated {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(
        &self,
        ast: &'a oxc_css_parser::ast::Stylesheet<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if !ast.statements.is_empty() {
            return;
        }
        let bytes = ctx.source.as_bytes();
        let mut i = 0;
        let mut sel_start = 0;
        let mut depth = 0usize;
        while i < bytes.len() {
            match bytes[i] {
                b'{' => {
                    if depth == 0 {
                        self.check_selector(
                            Span {
                                start: sel_start as u32,
                                end: i as u32,
                            },
                            ctx,
                        );
                    }
                    depth += 1;
                }
                b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        sel_start = i + 1;
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if !is_standard_syntax_rule(ctx.source, rule) {
            return;
        }

        self.check_selector(rule.selector.span, ctx);
        walk_selectors(ctx.source, &rule.selector, |node, at| {
            let SimpleSelector::Type(TypeSelector::TagName(tag)) = node else {
                return;
            };
            let InterpolableIdent::Literal(ident) = &tag.name.name else {
                return;
            };
            let name = ident.name;
            if (in_set_ignore_case(DEPRECATED_HTML_TYPE_SELECTORS, name)
                || DEPRECATED_SVG_TYPE_SELECTORS.contains(&name))
                && !options_matches(&self.ignore, name)
            {
                ctx.report(
                    Rule::name(self),
                    at.span(ident.span.start, ident.span.end),
                    rejected_message(ident.raw),
                );
            }
        });
    }

    fn check_unknown_qualified_rule<'a>(
        &self,
        rule: &'a UnknownQualifiedRule<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        self.check_selector(rule.prelude.span, ctx);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{expected_message as expected, rejected_message as rejected};
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = super::SelectorNoDeprecated::NAME;

    #[test]
    fn default_config() {
        let pass = [
            "abbr {}",
            "circle {}",
            "a:hover {}",
            "a::first-line {}",
            "::backdrop {}",
            "a:nth-child(1) .user-error {}",
            ":fullscreen {}",
            "@font-face {}",
            "svg hatchpath {}",
            "::part(acronym) {}",
        ];
        let fail = [
            reject("a:drop {}", None, rejected(":drop"), (1, 2, 1, 7)),
            reject(
                "a:focus-ring {}",
                "a:focus-visible {}",
                expected(":focus-ring", ":focus-visible"),
                (1, 2, 1, 13),
            )
            .with_edit_info(0, (8, 12, "visible")),
            reject(
                "a:focus-ring, /* foo */ b {}",
                "a:focus-visible, /* foo */ b {}",
                expected(":focus-ring", ":focus-visible"),
                (1, 2, 1, 13),
            )
            .with_edit_info(0, (8, 12, "visible")),
            reject("a:DROP {}", None, rejected(":DROP"), (1, 2, 1, 7)),
            reject("a::shadow {}", None, rejected("::shadow"), (1, 2, 1, 10)),
            reject("a::SHAdOW {}", None, rejected("::SHAdOW"), (1, 2, 1, 10)),
            reject(
                "a::content {}",
                "a::slotted {}",
                expected("::content", "::slotted"),
                (1, 2, 1, 11),
            )
            .with_edit_info(0, (3, 10, "slotted")),
            reject_warnings(
                ":matches(a) {}\n:top-layer::backdrop {}\n:drop(valid) {}",
                ":is(a) {}\n:open::backdrop {}\n:drop(valid) {}",
                vec![
                    (expected(":matches", ":is"), (1, 1, 1, 9)),
                    (expected(":top-layer", ":open"), (2, 1, 2, 11)),
                    (rejected(":drop"), (3, 1, 3, 6)),
                ],
            )
            .with_edit_info(0, (1, 7, "i"))
            .with_edit_info(1, (16, 25, "open")),
            reject("popup {}", None, rejected("popup"), (1, 1, 1, 6)),
            reject("POPUP {}", None, rejected("POPUP"), (1, 1, 1, 6)),
            reject("abbr, popup {}", None, rejected("popup"), (1, 7, 1, 12)),
            reject_warnings(
                ":contains(popup) {}",
                None,
                vec![
                    (rejected(":contains"), (1, 1, 1, 10)),
                    (rejected("popup"), (1, 11, 1, 16)),
                ],
            ),
            reject_warnings(
                "shadow:fullscreen-ancestor {}",
                None,
                vec![
                    (rejected(":fullscreen-ancestor"), (1, 7, 1, 27)),
                    (rejected("shadow"), (1, 1, 1, 7)),
                ],
            ),
            reject(
                "svg hatchPath {}",
                None,
                rejected("hatchPath"),
                (1, 5, 1, 14),
            ),
            reject(
                "svg animateColor {}",
                None,
                rejected("animateColor"),
                (1, 5, 1, 17),
            ),
            reject(
                "svg color-profile {}",
                None,
                rejected("color-profile"),
                (1, 5, 1, 18),
            ),
            reject(
                ":is(), :matches() {}",
                ":is(), :is() {}",
                expected(":matches", ":is"),
                (1, 8, 1, 16),
            )
            .with_edit_info(0, (8, 14, "i")),
            reject_warnings(
                ":-webkit-any() {}\n:-moz-any() {}",
                ":is() {}\n:is() {}",
                vec![
                    (expected(":-webkit-any", ":is"), (1, 1, 1, 13)),
                    (expected(":-moz-any", ":is"), (2, 1, 2, 10)),
                ],
            )
            .with_edit_info(0, (1, 12, "is"))
            .with_edit_info(1, (19, 27, "is")),
            reject("acronym {}", None, rejected("acronym"), (1, 1, 1, 8)),
        ];
        Tester::new(NAME, json!(true), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn ignore_selectors_option() {
        let pass = [":contains(a) {}", "svg hkern, vkern {}"];
        let fail = [reject(
            "noframes {}",
            None,
            rejected("noframes"),
            (1, 1, 1, 9),
        )];
        Tester::new(
            NAME,
            json!([true, { "ignoreSelectors": ["contains", "/ern/"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn deprecated_type_selectors_extra() {
        let pass = [
            "svg hatchpath {}",
            "::part(acronym) {}",
            ".popup, [popup] {}",
            "svg hkern {}",
        ];
        let fail = [
            reject(
                "abbr, POPUP {}",
                None,
                "Deprecated selector \"POPUP\"",
                (1, 7, 1, 12),
            ),
            reject(
                "svg hatchPath {}",
                None,
                "Deprecated selector \"hatchPath\"",
                (1, 5, 1, 14),
            ),
            reject(
                "a:is(acronym) {}",
                None,
                "Deprecated selector \"acronym\"",
                (1, 6, 1, 13),
            ),
        ];
        Tester::new(
            NAME,
            json!([true, {"ignoreSelectors": ["/kern$/"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }
}
