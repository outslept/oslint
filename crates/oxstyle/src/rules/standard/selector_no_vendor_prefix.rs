//! Disallow vendor prefixes for selectors.
use crate::context::LintContext;
use crate::diagnostic::Fix;
use crate::lint::semantic::{AstKind, AstNode};
use crate::lint::standard::standard_selector_rule;
use crate::rules::CssRule;
use crate::utils::{
    OptionMatcher, is_autoprefixable_selector, options_matches, parse_option_matchers,
};
use oxc_css_parser::{Span, ast::InterpolableIdent};
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Disallow vendor prefixes for selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-no-vendor-prefix>
    ///
    /// ### What it does
    ///
    /// Reports pseudo-classes and pseudo-elements with a vendor prefix that
    /// Autoprefixer can add on its own, such as `::-moz-placeholder`. The
    /// `ignoreSelectors` secondary option matches the selector text including its
    /// colons, as a string or a `/regex/` pattern. Auto-fix removes the prefix of
    /// the first reported selector in a rule; other vendor-specific pseudos are
    /// left alone.
    ///
    /// ### Why is this bad?
    ///
    /// Prefixes are redundant when Autoprefixer is part of the build, and they
    /// clutter the source.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code:
    ///
    /// ```css
    /// input::-moz-placeholder { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code:
    ///
    /// ```css
    /// input::placeholder { color: pink; }
    /// ```
    "selector-no-vendor-prefix", restriction, fix = fix,
    short_description = "Disallow vendor prefixes for selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorNoVendorPrefix {
        ignore_selectors: Vec<OptionMatcher>,
    }
}

pub fn rejected_message(selector: &str) -> String {
    format!("Vendor-prefixed selector \"{selector}\"")
}

fn prefix_len(name: &str) -> Option<usize> {
    ["-webkit-", "-moz-", "-ms-", "-o-"]
        .into_iter()
        .find(|prefix| {
            name.get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        })
        .map(str::len)
}

struct Found {
    /// The colons and the name, without arguments.
    span: Span,
    prefix: Span,
    text: String,
}

impl CssRule for SelectorNoVendorPrefix {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then(|| Self {
            ignore_selectors: parse_option_matchers(
                secondary.and_then(Value::as_object),
                "ignoreSelectors",
            ),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::SelectorList(own) = node.kind() else {
            return;
        };
        if !ctx.slice(own.span).contains('-') {
            return;
        }
        // Lists nested in `:not()` and the like are covered by the walk below.
        let Some(list) = standard_selector_rule(ctx, node) else {
            return;
        };
        if list.span != own.span {
            return;
        }

        let mut found = Vec::new();
        for inner in ctx.nodes().descendants(node.id()) {
            let (start, colons, name) = match inner.kind() {
                AstKind::PseudoClassSelector(pseudo) => (pseudo.span.start, 1, &pseudo.name),
                AstKind::PseudoElementSelector(pseudo) => (pseudo.span.start, 2, &pseudo.name),
                _ => continue,
            };
            let InterpolableIdent::Literal(ident) = name else {
                continue;
            };
            let Some(len) = prefix_len(ident.span.slice(ctx.source)) else {
                continue;
            };
            let span = Span {
                start,
                end: ident.span.end,
            };
            let text = ctx.slice(span);
            if !is_autoprefixable_selector(text) || options_matches(&self.ignore_selectors, text) {
                continue;
            }
            found.push(Found {
                span,
                prefix: Span {
                    start: start + colons,
                    end: start + colons + len as u32,
                },
                text: text.to_string(),
            });
        }

        // One fix per rule, as in stylelint. A suppressed selector must not take
        // it, because its report is dropped anyway.
        let mut fix_available = true;
        for item in found {
            let (line, _) = ctx.line_index.line_col(ctx.source, item.span.start);
            if ctx.disables.is_suppressed(Self::NAME, line) {
                continue;
            }
            let fix = fix_available.then(|| Fix::single(item.prefix, String::new()));
            fix_available = false;
            ctx.report_with_fix(Self::NAME, item.span, rejected_message(&item.text), fix);
        }
    }
}

crate::impl_rule_runner!(SelectorNoVendorPrefix, run = [SelectorList]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorNoVendorPrefix::NAME;

    fn rejected(selector: &str) -> String {
        rejected_message(selector)
    }

    #[test]
    fn default_config() {
        let pass = [
            ":fullscreen a {}",
            "input::placeholder { color: pink; }",
            "a::before {}",
            "a:hover {}",
            concat!(
                "/* stylelint-disable-next-line selector-no-vendor-prefix */\n",
                ":-ms-fullscreen, /* stylelint-disable-next-line selector-no-vendor-prefix */\n",
                ":-ms-fullscreen,\n",
                "/* stylelint-disable-next-line selector-no-vendor-prefix */\n",
                ":-ms-fullscreen\n",
                "{}"
            ),
        ];
        let fail = [
            reject(
                ":-webkit-full-screen a {}",
                Some(":full-screen a {}"),
                rejected(":-webkit-full-screen"),
                (1, 1, 1, 21),
            )
            .with_edit_info(0, (1, 9, "")),
            reject(
                ":-wEbKiT-fUlL-sCrEeN a {}",
                Some(":fUlL-sCrEeN a {}"),
                rejected(":-wEbKiT-fUlL-sCrEeN"),
                (1, 1, 1, 21),
            )
            .with_edit_info(0, (1, 9, "")),
            reject(
                ":-WEBKIT-FULL-SCREEN a {}",
                Some(":FULL-SCREEN a {}"),
                rejected(":-WEBKIT-FULL-SCREEN"),
                (1, 1, 1, 21),
            )
            .with_edit_info(0, (1, 9, "")),
            reject(
                "body, :-ms-fullscreen a {}",
                Some("body, :fullscreen a {}"),
                rejected(":-ms-fullscreen"),
                (1, 7, 1, 22),
            )
            .with_edit_info(0, (7, 11, "")),
            reject(
                "input::-moz-placeholder, input::placeholder { color: pink; }",
                Some("input::placeholder, input::placeholder { color: pink; }"),
                rejected("::-moz-placeholder"),
                (1, 6, 1, 24),
            )
            .with_edit_info(0, (7, 12, "")),
            reject(
                "input::-moz-placeholder { color: pink; }",
                Some("input::placeholder { color: pink; }"),
                rejected("::-moz-placeholder"),
                (1, 6, 1, 24),
            )
            .with_edit_info(0, (7, 12, "")),
            reject(
                "input::-webkit-input-placeholder { color: pink; }",
                Some("input::input-placeholder { color: pink; }"),
                rejected("::-webkit-input-placeholder"),
                (1, 6, 1, 33),
            )
            .with_edit_info(0, (7, 15, "")),
            reject(
                "input::-ms-clear + input::-moz-placeholder {}",
                Some("input::-ms-clear + input::placeholder {}"),
                rejected("::-moz-placeholder"),
                (1, 25, 1, 43),
            )
            .with_edit_info(0, (26, 31, "")),
            reject_warnings(
                concat!(
                    "/* a comment */\n",
                    ":-ms-fullscreen, /* a comment */\n",
                    ":-ms-fullscreen,\n",
                    "/* a comment */\n",
                    ":-ms-fullscreen\n",
                    "{}"
                ),
                Some(concat!(
                    "/* a comment */\n",
                    ":fullscreen, /* a comment */\n",
                    ":fullscreen,\n",
                    "/* a comment */\n",
                    ":fullscreen\n",
                    "{}"
                )),
                vec![
                    (rejected(":-ms-fullscreen"), (2, 1, 2, 16)),
                    (rejected(":-ms-fullscreen"), (3, 1, 3, 16)),
                    (rejected(":-ms-fullscreen"), (5, 1, 5, 16)),
                ],
            )
            .with_edit_info(0, (17, 21, "")),
        ];
        Tester::new(RULE_NAME, json!(true), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn ignore_selectors() {
        let config = json!([
            true,
            {
                "ignoreSelectors": [
                    "::-webkit-input-placeholder",
                    "/-moz-.*/",
                    "/-screen$/"
                ]
            }
        ]);
        let pass = [
            "input::-webkit-input-placeholder { color: pink; }",
            "input::-moz-placeholder { color: pink; }",
            ":-webkit-full-screen a {}",
        ];
        let fail = [reject(
            "input::-ms-input-placeholder { color: pink; }",
            Some("input::input-placeholder { color: pink; }"),
            rejected("::-ms-input-placeholder"),
            (1, 6, 1, 29),
        )
        .with_edit_info(0, (7, 11, ""))];
        Tester::new(RULE_NAME, config, pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn nested_selector_is_checked() {
        Tester::new(
            RULE_NAME,
            json!(true),
            ["a:not(::placeholder) {}"],
            [reject(
                "a:not(::-moz-placeholder) {}",
                None,
                rejected("::-moz-placeholder"),
                (1, 7, 1, 25),
            )],
        )
        .test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!(true),
            ["input::placeholder when (@mode = huge) {}"],
            [reject(
                "input::-moz-placeholder when (@mode = huge) {}",
                None,
                rejected("::-moz-placeholder"),
                (1, 6, 1, 24),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
