use crate::lint::standard::standard_selector_rule;
use crate::{
    context::LintContext,
    diagnostic::Fix,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        DEPRECATED_HTML_TYPE_SELECTORS, DEPRECATED_PSEUDO_CLASSES, DEPRECATED_PSEUDO_ELEMENTS,
        DEPRECATED_SVG_TYPE_SELECTORS, OptionMatcher, in_set_ignore_case, options_matches,
        parse_option_matchers,
    },
};
use oxc_css_parser::{Span, ast::InterpolableIdent};
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Disallow deprecated selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-no-deprecated>
    ///
    /// ### What it does
    ///
    /// Reports deprecated pseudo-classes, pseudo-elements and HTML/SVG type
    /// selectors. HTML type selectors are matched case-insensitively, SVG ones
    /// case-sensitively. Pseudos that have a modern replacement are fixed
    /// (`:focus-ring` to `:focus-visible`, `:matches` / `:-webkit-any` /
    /// `:-moz-any` to `:is`, `:top-layer` / `:popup-open` to `:open`,
    /// `:user-error` to `:user-invalid`, `::content` to `::slotted`); the rest
    /// are reported without a fix. The `ignoreSelectors` option takes names
    /// without leading colons, or `/regex/` patterns.
    ///
    /// ### Why is this bad?
    ///
    /// Deprecated selectors may stop working in browsers, and several of them
    /// already have standard replacements.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    ///
    /// ```css
    /// a:focus-ring {}
    /// a::content {}
    /// acronym {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    ///
    /// ```css
    /// a:focus-visible {}
    /// a::slotted {}
    /// abbr {}
    /// ```
    ///
    /// ### Known differences from stylelint
    ///
    /// Only selectors the parser exposes as selector nodes are checked.
    /// Arguments of non-selector functional pseudo-classes (`:contains(popup)`)
    /// and preludes the parser could not read as a selector are not inspected.
    "selector-no-deprecated", restriction, fix = conditional,
    short_description = "Disallow deprecated selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorNoDeprecated {
        ignore: Vec<OptionMatcher>,
    }
}

#[must_use]
pub fn expected_message(unfixed: &str, fixed: &str) -> String {
    format!("Expected \"{unfixed}\" to be \"{fixed}\"")
}

#[must_use]
pub fn rejected_message(selector: &str) -> String {
    format!("Deprecated selector \"{selector}\"")
}

fn class_remap(name: &str) -> Option<&'static str> {
    match name {
        "focus-ring" => Some("focus-visible"),
        "matches" | "-webkit-any" | "-moz-any" => Some("is"),
        "top-layer" | "popup-open" => Some("open"),
        "user-error" => Some("user-invalid"),
        _ => None,
    }
}

fn element_remap(name: &str) -> Option<&'static str> {
    match name {
        "content" => Some("slotted"),
        _ => None,
    }
}

impl SelectorNoDeprecated {
    fn check_pseudo<'a>(
        &self,
        node: &AstNode<'a>,
        pseudo_span: Span,
        name: &InterpolableIdent<'a>,
        is_element: bool,
        ctx: &mut LintContext<'a>,
    ) {
        // Interpolated names (`:#{$x}`) are not standard syntax.
        let InterpolableIdent::Literal(ident) = name else {
            return;
        };
        let text: &str = ident.name;
        let lower = text.to_ascii_lowercase();
        let (deprecated, remap, colons) = if is_element {
            (
                DEPRECATED_PSEUDO_ELEMENTS.contains(&lower.as_str()),
                element_remap(&lower),
                "::",
            )
        } else {
            (
                DEPRECATED_PSEUDO_CLASSES.contains(&lower.as_str()),
                class_remap(&lower),
                ":",
            )
        };
        if !deprecated
            || options_matches(&self.ignore, text)
            || standard_selector_rule(ctx, node).is_none()
        {
            return;
        }
        // The reported range is the colon(s) and the name; arguments are excluded.
        let span = Span {
            start: pseudo_span.start,
            end: ident.span.end,
        };
        let value = ctx.slice(span).to_owned();
        match remap {
            Some(remap) => {
                let mapped = format!("{colons}{remap}");
                let message = expected_message(&value, &mapped);
                ctx.report_with_fix(Self::NAME, span, message, Some(Fix::single(span, mapped)));
            }
            None => ctx.report(Self::NAME, span, rejected_message(&value)),
        }
    }

    fn check_type<'a>(
        &self,
        node: &AstNode<'a>,
        name: &InterpolableIdent<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        let InterpolableIdent::Literal(ident) = name else {
            return;
        };
        let text: &str = ident.name;
        let deprecated = in_set_ignore_case(DEPRECATED_HTML_TYPE_SELECTORS, text)
            || DEPRECATED_SVG_TYPE_SELECTORS.contains(&text);
        if !deprecated
            || options_matches(&self.ignore, text)
            || standard_selector_rule(ctx, node).is_none()
        {
            return;
        }
        ctx.report(
            Self::NAME,
            ident.span,
            rejected_message(ident.span.slice(ctx.source)),
        );
    }
}

impl CssRule for SelectorNoDeprecated {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then(|| Self {
            ignore: parse_option_matchers(secondary.and_then(Value::as_object), "ignoreSelectors"),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        match node.kind() {
            AstKind::PseudoClassSelector(pseudo) => {
                self.check_pseudo(node, pseudo.span, &pseudo.name, false, ctx);
            }
            AstKind::PseudoElementSelector(pseudo) => {
                self.check_pseudo(node, pseudo.span, &pseudo.name, true, ctx);
            }
            AstKind::TagNameSelector(tag) => {
                self.check_type(node, &tag.name.name, ctx);
            }
            _ => {}
        }
    }
}

crate::impl_rule_runner!(
    SelectorNoDeprecated,
    run = [PseudoClassSelector, PseudoElementSelector, TagNameSelector]
);

#[cfg(test)]
mod tests {
    use super::*;
    use super::{expected_message as expected, rejected_message as rejected};
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorNoDeprecated::NAME;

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
            // stylelint also reports `popup` here; the parser keeps the
            // argument of `:contains()` as raw tokens, so only the pseudo-class
            // is visible.
            reject(
                ":contains(popup) {}",
                None,
                rejected(":contains"),
                (1, 1, 1, 10),
            ),
            reject_warnings(
                "shadow:fullscreen-ancestor {}",
                None,
                vec![
                    (rejected("shadow"), (1, 1, 1, 7)),
                    (rejected(":fullscreen-ancestor"), (1, 7, 1, 27)),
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
            reject("acronym {}", None, rejected("acronym"), (1, 1, 1, 8)),
        ];
        Tester::new(RULE_NAME, json!(true), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn an_empty_pseudo_class_argument_hides_the_selector_differs_from_stylelint() {
        // Stylelint reports `:matches` in the first two inputs (`:is()`, `:matches()` and
        // `:-webkit-any()` parse there) and both `-any` pseudo-classes in the third.
        // The parser rejects an empty pseudo-class argument. A prelude that follows such an
        // argument and is followed by another `:` is not parsed as selectors, so no selector
        // rule sees it (`selector-class-pattern` ignores `.Foo` in `a:is(), .Foo {}`). The
        // third input is a `CssSyntaxError` (`KNOWN_PARSE_FAILURES`).
        let pass = [
            ":is(), :matches() {}",
            "a:matches() {}",
            ":-webkit-any() {}\n:-moz-any() {}",
        ];
        Tester::new(RULE_NAME, json!(true), pass, [])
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
            RULE_NAME,
            json!([true, { "ignoreSelectors": ["contains", "/ern/"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn deprecated_type_selectors_in_functional_pseudo_classes() {
        let pass = [
            "svg hatchpath {}",
            "::part(acronym) {}",
            ".popup, [popup] {}",
            "svg hkern {}",
        ];
        let fail = [
            reject("abbr, POPUP {}", None, rejected("POPUP"), (1, 7, 1, 12)),
            reject(
                "svg hatchPath {}",
                None,
                rejected("hatchPath"),
                (1, 5, 1, 14),
            ),
            reject("a:is(acronym) {}", None, rejected("acronym"), (1, 6, 1, 13)),
        ];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreSelectors": ["/kern$/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn less_conditional_rule() {
        let pass = ["a:hover when (@mode = huge) {}"];
        let fail = [
            reject(
                "a:drop when (@mode = huge) {}",
                None,
                rejected(":drop"),
                (1, 2, 1, 7),
            ),
            reject(
                "popup when (@mode = huge) {}",
                None,
                rejected("popup"),
                (1, 1, 1, 6),
            ),
        ];
        Tester::new(RULE_NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-less")
            .test();
    }
}
