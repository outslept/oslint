use crate::context::LintContext;
use crate::diagnostic::Fix;
use crate::lint::semantic::{AstKind, AstNode};
use crate::lint::standard::standard_selector_rule;
use crate::rules::CssRule;
use crate::utils::is_js_whitespace;
use oxc_css_parser::{
    Span,
    ast::{
        ComplexSelector, ComplexSelectorChild, InterpolableIdent, PseudoClassSelector,
        PseudoClassSelectorArgKind, SimpleSelector,
    },
};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectorNotMode {
    Simple,
    Complex,
}

impl SelectorNotMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Simple => "simple",
            Self::Complex => "complex",
        }
    }
}

crate::define_oxstyle_rule! {
    /// Specify simple or complex notation for `:not()` pseudo-class selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-not-notation>
    ///
    /// ### What it does
    ///
    /// With `"simple"`, every `:not()` must contain a single simple selector, so
    /// `:not(a, div)` is reported and fixed to `:not(a):not(div)`. With `"complex"`,
    /// consecutive `:not()` calls in one compound selector are reported and merged,
    /// so `:not(a):not(div)` becomes `:not(a, div)`.
    ///
    /// ### Why is this bad?
    ///
    /// Selector lists inside `:not()` are not supported by older browsers, while
    /// chained `:not()` calls are verbose. The option picks one notation project-wide.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"simple"`:
    ///
    /// ```css
    /// :not(a, div) {}
    /// :not(a.foo) {}
    /// ```
    ///
    /// Examples of **correct** code for `"simple"`:
    ///
    /// ```css
    /// :not(a):not(div) {}
    /// :not(.foo) {}
    /// ```
    ///
    /// Examples of **incorrect** code for `"complex"`:
    ///
    /// ```css
    /// :not(a):not(div) {}
    /// ```
    ///
    /// Examples of **correct** code for `"complex"`:
    ///
    /// ```css
    /// :not(a, div) {}
    /// ```
    ///
    /// ### Known differences from stylelint
    ///
    /// The naive css-in-js form (`css\`...\``) is not supported, and `:not()` calls
    /// inside arguments the parser keeps as raw tokens (for example
    /// `:custom-fn(:not(a, b))`) are not visited.
    "selector-not-notation", style, fix = fix,
    short_description = "Specify simple or complex notation for :not() selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorNotNotation {
        mode: SelectorNotMode,
    }
}

pub fn expected_message(mode: &str) -> String {
    format!("Expected {mode} :not() pseudo-class notation")
}

/// What a check found: `None` means nothing to report, `Some(None)` a report
/// without a fix, `Some(Some((span, text)))` a report with a replacement for `span`.
type Verdict = Option<Option<(Span, String)>>;

impl CssRule for SelectorNotNotation {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let mode = match primary?.as_str()? {
            "simple" => SelectorNotMode::Simple,
            "complex" => SelectorNotMode::Complex,
            _ => return None,
        };
        Some(Self { mode })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::SelectorList(list) = node.kind() else {
            return;
        };
        let Some(own) = standard_selector_rule(ctx, node) else {
            return;
        };
        if list.span != own.span || !contains_not_call(ctx.slice(list.span)) {
            return;
        }

        // One fix per rule: every fix rewrites the same selector, so applying
        // several in one pass would overlap. The next pass picks up the rest.
        let mut fix_available = true;
        let mut found: Vec<(Span, Option<Fix>)> = Vec::new();
        let nodes = ctx.nodes();
        for pseudo_node in nodes.descendants(node.id()) {
            let AstKind::PseudoClassSelector(pseudo) = pseudo_node.kind() else {
                continue;
            };
            if !is_not(pseudo) {
                continue;
            }
            let verdict = match self.mode {
                SelectorNotMode::Simple => simple_verdict(pseudo, ctx),
                SelectorNotMode::Complex => {
                    complex_verdict(pseudo, nodes.parent_kind(pseudo_node.id()), ctx)
                }
            };
            let Some(edit) = verdict else {
                continue;
            };
            let (line, _) = ctx.line_index.line_col(ctx.source, pseudo.span.start);
            if ctx.disables.is_suppressed(Self::NAME, line) {
                continue;
            }
            let fix = match edit {
                Some((span, replacement)) if fix_available => {
                    fix_available = false;
                    Some(make_minimal_fix(ctx.slice(span), span, &replacement))
                }
                _ => None,
            };
            found.push((pseudo.span, fix));
        }

        let message = expected_message(self.mode.as_str());
        for (span, fix) in found {
            ctx.report_with_fix(Self::NAME, span, message.clone(), fix);
        }
    }
}

crate::impl_rule_runner!(SelectorNotNotation, run = [SelectorList]);

// Mirrors stylelint's `/:not\(/i` prefilter.
fn contains_not_call(selector: &str) -> bool {
    selector
        .as_bytes()
        .windows(5)
        .any(|window| window.eq_ignore_ascii_case(b":not("))
}

fn is_not(pseudo: &PseudoClassSelector<'_>) -> bool {
    matches!(
        &pseudo.name,
        InterpolableIdent::Literal(ident) if ident.name.eq_ignore_ascii_case("not")
    )
}

/// The items of a `:not(...)` argument list. An empty item (`:not()`,
/// `:not(a ,)`) has no selector, so it is counted separately: the parser
/// recovers from those and drops the empty slot.
struct NotArgs<'n, 'a> {
    selectors: &'n [ComplexSelector<'a>],
    empties: usize,
}

impl NotArgs<'_, '_> {
    fn len(&self) -> usize {
        self.selectors.len() + self.empties
    }
}

fn not_args<'n, 'a>(pseudo: &'n PseudoClassSelector<'a>) -> NotArgs<'n, 'a> {
    match pseudo.arg.as_ref().map(|arg| &arg.kind) {
        Some(PseudoClassSelectorArgKind::SelectorList(list)) => NotArgs {
            selectors: list.selectors,
            empties: (list.comma_spans.len() + 1).saturating_sub(list.selectors.len()),
        },
        _ => NotArgs {
            selectors: &[],
            empties: 1,
        },
    }
}

// postcss-selector-parser counts combinators as nodes too.
fn node_count(selector: &ComplexSelector<'_>) -> usize {
    selector
        .children
        .iter()
        .map(|child| match child {
            ComplexSelectorChild::CompoundSelector(compound) => compound.children.len(),
            ComplexSelectorChild::Combinator(_) => 1,
        })
        .sum()
}

fn is_simple_selector(selector: &SimpleSelector<'_>) -> bool {
    match selector {
        // `:before`, `:after`, `:first-line` and `:first-letter` are pseudo-elements
        // for postcss-selector-parser even with a single colon.
        SimpleSelector::PseudoClass(pseudo) => {
            !is_not(pseudo)
                && !matches!(
                    &pseudo.name,
                    InterpolableIdent::Literal(ident)
                        if ["before", "after", "first-line", "first-letter"]
                            .iter()
                            .any(|name| ident.name.eq_ignore_ascii_case(name))
                )
        }
        SimpleSelector::PseudoElement(_) | SimpleSelector::Nesting(_) => false,
        _ => true,
    }
}

fn is_simple(selector: &ComplexSelector<'_>) -> bool {
    if node_count(selector) != 1 {
        return false;
    }
    match selector.children.first() {
        Some(ComplexSelectorChild::CompoundSelector(compound)) => {
            compound.children.first().is_some_and(is_simple_selector)
        }
        _ => false,
    }
}

fn simple_verdict(pseudo: &PseudoClassSelector<'_>, ctx: &LintContext<'_>) -> Verdict {
    let args = not_args(pseudo);
    if args.len() == 1 && args.selectors.first().is_none_or(is_simple) {
        return None;
    }
    // An empty item can always be dropped; otherwise every item must be a
    // single node to be split into its own `:not()`.
    let fixable = args.len() > 1
        && (args.empties > 0
            || args
                .selectors
                .iter()
                .all(|selector| node_count(selector) <= 1));
    if !fixable {
        return Some(None);
    }
    let head = ctx.slice_range(pseudo.span.start, pseudo.name.span().end);
    let mut replacement: String = args
        .selectors
        .iter()
        .map(|selector| {
            let text = ctx.slice(selector.span).trim_matches(is_js_whitespace);
            format!("{head}({text})")
        })
        .collect();
    if replacement.is_empty() {
        replacement = format!("{head}()");
    }
    Some(Some((pseudo.span, replacement)))
}

fn complex_verdict<'a>(
    pseudo: &PseudoClassSelector<'a>,
    parent: Option<AstKind<'a>>,
    ctx: &LintContext<'a>,
) -> Verdict {
    let Some(AstKind::CompoundSelector(compound)) = parent else {
        return None;
    };
    let siblings = compound.children;
    let index = siblings.iter().position(
        |sibling| matches!(sibling, SimpleSelector::PseudoClass(other) if other.span == pseudo.span),
    )?;
    let not_at = |at: usize| -> Option<&PseudoClassSelector<'a>> {
        match siblings.get(at) {
            Some(SimpleSelector::PseudoClass(other)) if is_not(other) => Some(other),
            _ => None,
        }
    };
    if index == 0 || not_at(index - 1).is_none() {
        return None;
    }

    let mut first = index - 1;
    while first > 0 && not_at(first - 1).is_some() {
        first -= 1;
    }
    let mut last = index;
    while not_at(last + 1).is_some() {
        last += 1;
    }

    let chain: Vec<&PseudoClassSelector<'a>> = (first..=last).filter_map(not_at).collect();
    let (Some(head_pseudo), Some(tail_pseudo)) = (chain.first(), chain.last()) else {
        return None;
    };
    let items: Vec<&str> = chain
        .iter()
        .flat_map(|chained| not_args(chained).selectors)
        .map(|selector| ctx.slice(selector.span).trim_matches(is_js_whitespace))
        .collect();
    let head = ctx.slice_range(head_pseudo.span.start, head_pseudo.name.span().end);
    let span = Span {
        start: head_pseudo.span.start,
        end: tail_pseudo.span.end,
    };
    Some(Some((span, format!("{head}({})", items.join(", ")))))
}

// Narrows a replacement to the bytes that actually differ, so edit infos stay
// minimal. Cut points are moved back to char boundaries.
fn make_minimal_fix(old: &str, span: Span, new: &str) -> Fix {
    let mut prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !(old.is_char_boundary(prefix) && new.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let max_suffix = old.len().min(new.len()) - prefix;
    let mut suffix = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(max_suffix)
        .take_while(|(a, b)| a == b)
        .count();
    while !(old.is_char_boundary(old.len() - suffix) && new.is_char_boundary(new.len() - suffix)) {
        suffix -= 1;
    }
    Fix::single(
        Span {
            start: span.start + prefix as u32,
            end: span.end - suffix as u32,
        },
        new[prefix..new.len() - suffix].to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{FailCase, Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorNotNotation::NAME;

    // Cases marked "disabled" below contain an empty `:not()` argument or an
    // empty slot in its list. The parser reports a fatal syntax error
    // ("simple selector is expected") for them, so no rule ever runs on them.
    // stylelint reports (and fixes) these selectors. Re-enable the cases if the
    // parser starts accepting such input.

    #[test]
    fn simple() {
        let pass = [
            // Disabled: fatal parse error, the rule never runs.
            // ":not() {}",
            ":not( a ) {}",
            ":nOt(a) {}",
            ":not(*) {}",
            ":not(:link) {}",
            ":not(.foo) {}",
            ":not([title]) {}",
            "/* stylelint-disable-next-line selector-not-notation */\n:not(a, div), /* stylelint-disable-next-line selector-not-notation */\n:not(a, div),\n/* stylelint-disable-next-line selector-not-notation */\n:not(a, div)\n{}",
        ];
        let msg = expected_message("simple");
        let fail = [
            // Disabled: fatal parse error, the rule never runs.
            // reject(":not(:not()) {}", None, &msg, (1, 1, 1, 13)),
            reject(":not(::before) {}", None, &msg, (1, 1, 1, 15)),
            reject(":not(:first-line) {}", None, &msg, (1, 1, 1, 18)),
            reject(
                ":not(a, div) {}",
                Some(":not(a):not(div) {}"),
                &msg,
                (1, 1, 1, 13),
            )
            .with_edit_info(0, (6, 8, "):not(")),
            reject(
                "p, :not(a, div) {}",
                Some("p, :not(a):not(div) {}"),
                &msg,
                (1, 4, 1, 16),
            )
            .with_edit_info(0, (9, 11, "):not(")),
            reject(
                "p, img:not(a\n, div) {}",
                Some("p, img:not(a):not(div) {}"),
                &msg,
                (1, 7, 2, 7),
            )
            .with_edit_info(0, (12, 15, "):not(")),
            reject(
                ":not(.bar, .baz, .foo) {}",
                Some(":not(.bar):not(.baz):not(.foo) {}"),
                &msg,
                (1, 1, 1, 23),
            )
            .with_edit_info(0, (9, 17, "):not(.baz):not(")),
            reject(
                ":not(.bar, .baz, .foo) .qux {}",
                Some(":not(.bar):not(.baz):not(.foo) .qux {}"),
                &msg,
                (1, 1, 1, 23),
            )
            .with_edit_info(0, (9, 17, "):not(.baz):not(")),
            reject(
                ":not(.bar, .baz) .qux :not(.foo) {}",
                Some(":not(.bar):not(.baz) .qux :not(.foo) {}"),
                &msg,
                (1, 1, 1, 17),
            )
            .with_edit_info(0, (9, 11, "):not(")),
            reject(
                ":not(.foo) .qux :not(.bar, .baz) {}",
                Some(":not(.foo) .qux :not(.bar):not(.baz) {}"),
                &msg,
                (1, 17, 1, 33),
            )
            .with_edit_info(0, (25, 27, "):not(")),
            // Disabled: fatal parse error, the rule never runs.
            // reject(":not(a ,) {}", Some(":not(a) {}"), &msg, (1, 1, 1, 10))
            //     .with_edit_info(0, (6, 8, "")),
            // reject(":not(, a) {}", Some(":not(a) {}"), &msg, (1, 1, 1, 10))
            //     .with_edit_info(0, (5, 7, "")),
            // reject(":not(,) {}", Some(":not() {}"), &msg, (1, 1, 1, 8))
            //     .with_edit_info(0, (5, 6, "")),
            reject(":not(a.foo) {}", None, &msg, (1, 1, 1, 12)),
            reject_warnings(
                "/* a comment */\n:not(a, div), /* a comment */\n:not(a, div),\n/* a comment */\n:not(a, div)\n{}",
                Some(
                    "/* a comment */\n:not(a):not(div), /* a comment */\n:not(a):not(div),\n/* a comment */\n:not(a):not(div)\n{}",
                ),
                vec![
                    (msg.clone(), (2, 1, 2, 13)),
                    (msg.clone(), (3, 1, 3, 13)),
                    (msg.clone(), (5, 1, 5, 13)),
                ],
            )
            .with_edit_info(0, (22, 24, "):not(")),
        ];
        Tester::new(RULE_NAME, json!("simple"), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn simple_nested_not_reports_both_levels() {
        let msg = expected_message("simple");
        Tester::new(
            RULE_NAME,
            json!("simple"),
            Vec::<&str>::new(),
            [reject_warnings(
                ":not(:not(a, b)) {}",
                Some(":not(:not(a):not(b)) {}"),
                vec![(msg.clone(), (1, 1, 1, 17)), (msg.clone(), (1, 6, 1, 16))],
            )
            .with_edit_info(1, (11, 13, "):not("))],
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn simple_nested_not_is_not_simple() {
        let msg = expected_message("simple");
        Tester::new(
            RULE_NAME,
            json!("simple"),
            Vec::<&str>::new(),
            [reject(":not(:not(a)) {}", None, &msg, (1, 1, 1, 14))],
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn simple_is_unfixable_when_an_item_is_compound_and_none_is_empty() {
        let msg = expected_message("simple");
        Tester::new(
            RULE_NAME,
            json!("simple"),
            Vec::<&str>::new(),
            [reject(":not(a.b, c) {}", None, &msg, (1, 1, 1, 13))],
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn simple_less_conditional_rule_is_checked() {
        let msg = expected_message("simple");
        Tester::new(
            RULE_NAME,
            json!("simple"),
            Vec::<&str>::new(),
            [reject(
                "a:not(b, c) when (@mode = huge) {}",
                None,
                &msg,
                (1, 2, 1, 12),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn complex() {
        let pass = [
            // Disabled: fatal parse error, the rule never runs.
            // ":not()::after {}",
            ":not(a, div) {}",
            ":not(a.foo) {}",
            ":not(a).foo:not(:empty) {}",
            ":not(a) :not(b) {}",
            ":not(a), :not(b) {}",
        ];
        let msg = expected_message("complex");
        let fail = [
            reject(
                ":not( .foo ,:hover ):not(a,div) {}",
                Some(":not(.foo, :hover, a, div) {}"),
                &msg,
                (1, 21, 1, 32),
            )
            .with_edit_info(0, (5, 27, ".foo, :hover, a, ")),
            // Disabled: fatal parse error, the rule never runs.
            // reject(":not():not(a) {}", Some(":not(a) {}"), &msg, (1, 7, 1, 14))
            //     .with_edit_info(0, (5, 11, "")),
            // reject(":not(a):not() {}", Some(":not(a) {}"), &msg, (1, 8, 1, 14))
            //     .with_edit_info(0, (7, 13, "")),
            // reject(":not():not() {}", Some(":not() {}"), &msg, (1, 7, 1, 13))
            //     .with_edit_info(0, (6, 12, "")),
            reject_warnings(
                ":not(.foo):not(.bar):not(.baz) {}",
                Some(":not(.foo, .bar, .baz) {}"),
                vec![(msg.clone(), (1, 11, 1, 21)), (msg.clone(), (1, 21, 1, 31))],
            )
            .with_edit_info(0, (9, 25, ", .bar, ")),
            reject_warnings(
                ":not(:not(a):not(b)):not(c):not(d) {}",
                Some(":not(:not(a, b), c, d) {}"),
                vec![
                    (msg.clone(), (1, 13, 1, 20)),
                    (msg.clone(), (1, 21, 1, 28)),
                    (msg.clone(), (1, 28, 1, 35)),
                ],
            )
            .with_edit_info(0, (11, 17, ", ")),
        ];
        Tester::new(RULE_NAME, json!("complex"), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn complex_ignores_not_calls_split_by_other_selectors() {
        Tester::new(
            RULE_NAME,
            json!("complex"),
            ["a:not(:hover):focus:not(:enabled) {}"],
            Vec::<FailCase>::new(),
        )
        .test();
    }
}
