use crate::lint::standard::standard_selector_rule;
use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::AN_PLUS_B_OF_S_NOTATION_PSEUDO_CLASSES,
};
use oxc_css_parser::{
    Span,
    ast::{
        AttributeSelectorValue, ComplexSelector, ComplexSelectorChild, InterpolableIdent,
        SimpleSelector,
    },
};
use serde_json::Value;

/// Pseudo-elements that stand for a real element and may be followed by another
/// pseudo-element.
const ELEMENT_BACKED_PSEUDO_ELEMENTS: &[&str] =
    &["details-content", "file-selector-button", "part", "slotted"];

/// Pseudo-elements that may be compounded after a standard pseudo-element.
const SUB_PSEUDO_ELEMENTS: &[&str] = &["marker", "placeholder"];

const DIR_IDENTIFIERS: &[&str] = &["ltr", "rtl"];

crate::define_oxstyle_rule! {
    /// ### What it does
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-no-invalid>
    ///
    /// Reports selectors that are syntactically valid but break the structural
    /// rules of the Selectors specification: pseudo-elements inside `:not()`,
    /// `:has()`, `:nth-child()`, `:host()` and `::slotted()`, `:has()` inside
    /// `:has()`, combinators inside `:host()` and `::slotted()`, combinators or
    /// unexpected pseudo-elements after a pseudo-element, and `:dir()` arguments
    /// other than `ltr` or `rtl`.
    ///
    /// ### Why is this bad?
    ///
    /// Browsers drop the whole rule when a selector in its list is invalid, so the
    /// styles silently never apply.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    ///
    /// ```css
    /// :not(::before) {}
    /// .foo:has(.bar:has(.baz)) {}
    /// a::after .foo {}
    /// ::after::before {}
    /// :dir(foo) {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    ///
    /// ```css
    /// :not(.foo) {}
    /// ::before::marker {}
    /// ::part(foo)::before {}
    /// :dir(rtl) {}
    /// ```
    ///
    /// ### Known differences from stylelint
    ///
    /// Pseudo-classes and pseudo-elements inside arguments the parser exposes as
    /// raw tokens (`TokenSeq`), such as `:custom-fn(:not(::before))`, are not
    /// visited.
    "selector-no-invalid", correctness,
    short_description = "Disallow invalid selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorNoInvalid {}
}

#[must_use]
pub fn rejected_message(selector: &str, reason: &str) -> String {
    if reason.is_empty() {
        format!("Invalid selector \"{selector}\"")
    } else {
        format!("Invalid selector \"{selector}\", {reason}")
    }
}

/// A pseudo-class or pseudo-element reduced to what the checks need.
#[derive(Clone, Copy)]
struct Pseudo<'x> {
    is_element: bool,
    name: &'x str,
    has_arg: bool,
}

impl Pseudo<'_> {
    /// `:not()`, `::slotted()`, `::before`, as stylelint's `formatPseudoName`.
    fn formatted(&self) -> String {
        let colons = if self.is_element { "::" } else { ":" };
        let parens = if self.has_arg { "()" } else { "" };
        format!("{colons}{}{parens}", self.name.to_ascii_lowercase())
    }
}

fn literal_name<'x>(name: &InterpolableIdent<'x>) -> Option<&'x str> {
    match name {
        InterpolableIdent::Literal(ident) => Some(ident.name),
        _ => None,
    }
}

fn as_pseudo<'a>(node: &AstNode<'a>) -> Option<Pseudo<'a>> {
    match node.kind() {
        AstKind::PseudoClassSelector(pseudo) => Some(Pseudo {
            is_element: false,
            name: literal_name(&pseudo.name)?,
            has_arg: pseudo.arg.is_some(),
        }),
        AstKind::PseudoElementSelector(pseudo) => Some(Pseudo {
            is_element: true,
            name: literal_name(&pseudo.name)?,
            has_arg: pseudo.arg.is_some(),
        }),
        _ => None,
    }
}

fn is_unforgiving(name: &str) -> bool {
    ["has", "host", "not", "slotted"]
        .iter()
        .chain(AN_PLUS_B_OF_S_NOTATION_PSEUDO_CLASSES.iter())
        .any(|known| known.eq_ignore_ascii_case(name))
}

fn in_list(list: &[&str], name: &str) -> bool {
    list.iter().any(|known| known.eq_ignore_ascii_case(name))
}

/// Pseudo-elements inside a functional pseudo-class nested in the container
/// are not the container's concern (stylelint's `walk.skip`).
fn has_argument_pseudo_element(ctx: &LintContext<'_>, container: &AstNode<'_>) -> bool {
    let nodes = ctx.nodes();
    let container_index = container.id().index();
    nodes.descendants(container.id()).any(|node| {
        matches!(node.kind(), AstKind::PseudoElementSelector(_))
            && !nodes.ancestors(node.id()).any(|ancestor| {
                ancestor.id().index() > container_index
                    && matches!(
                        ancestor.kind(),
                        AstKind::PseudoClassSelector(pseudo) if pseudo.arg.is_some()
                    )
            })
    })
}

fn has_nested_has(ctx: &LintContext<'_>, container: &AstNode<'_>) -> bool {
    ctx.nodes().descendants(container.id()).any(|node| {
        matches!(
            node.kind(),
            AstKind::PseudoClassSelector(pseudo)
                if literal_name(&pseudo.name).is_some_and(|name| name.eq_ignore_ascii_case("has"))
        )
    })
}

/// Only the first selector of the argument is inspected, like stylelint does.
fn has_argument_combinator(ctx: &LintContext<'_>, container: &AstNode<'_>) -> bool {
    let nodes = ctx.nodes();
    let Some(first) = nodes
        .descendants(container.id())
        .find(|node| matches!(node.kind(), AstKind::ComplexSelector(_)))
    else {
        return false;
    };
    nodes.descendants(first.id()).any(|node| {
        node.parent() == Some(first.id()) && matches!(node.kind(), AstKind::Combinator(_))
    })
}

fn unforgiving_reasons(ctx: &LintContext<'_>, selector: &AstNode<'_>) -> Vec<String> {
    let mut reasons = Vec::new();
    for node in ctx.nodes().descendants(selector.id()) {
        let Some(container) = as_pseudo(node) else {
            continue;
        };
        if !is_unforgiving(container.name) {
            continue;
        }
        if has_argument_pseudo_element(ctx, node) {
            reasons.push(format!(
                "pseudo-elements are invalid within \"{}\"",
                container.formatted()
            ));
        } else if container.name.eq_ignore_ascii_case("has") && has_nested_has(ctx, node) {
            reasons.push("\":has()\" is invalid within \":has()\"".to_string());
        } else if ["host", "slotted"]
            .iter()
            .any(|name| container.name.eq_ignore_ascii_case(name))
            && has_argument_combinator(ctx, node)
        {
            reasons.push(format!(
                "combinators are invalid within \"{}\"",
                container.formatted()
            ));
        }
    }
    reasons
}

enum Item<'x> {
    PseudoElement(Pseudo<'x>),
    Combinator,
    Nesting,
    Other,
}

/// css-tree keeps a selector flat, so compound selectors are flattened here to
/// see "the previous node" the same way stylelint does.
fn flatten<'x>(complex: &ComplexSelector<'x>) -> Vec<Item<'x>> {
    let mut items = Vec::new();
    for child in complex.children {
        match child {
            ComplexSelectorChild::Combinator(_) => items.push(Item::Combinator),
            ComplexSelectorChild::CompoundSelector(compound) => {
                for simple in compound.children {
                    items.push(match simple {
                        SimpleSelector::PseudoElement(pseudo) => Item::PseudoElement(Pseudo {
                            is_element: true,
                            name: literal_name(&pseudo.name).unwrap_or(""),
                            has_arg: pseudo.arg.is_some(),
                        }),
                        SimpleSelector::Nesting(_) => Item::Nesting,
                        _ => Item::Other,
                    });
                }
            }
        }
    }
    items
}

fn is_invalid_sub_pseudo_element(first: &str, second: &str) -> bool {
    !in_list(ELEMENT_BACKED_PSEUDO_ELEMENTS, first) && !in_list(SUB_PSEUDO_ELEMENTS, second)
}

fn top_level_reason(complex: &ComplexSelector<'_>) -> Option<String> {
    let items = flatten(complex);
    if items.iter().any(|item| matches!(item, Item::Nesting)) {
        return None;
    }
    let mut last_pseudo_element: Option<Pseudo<'_>> = None;
    let mut previous: Option<&Item<'_>> = None;
    for item in &items {
        match item {
            Item::PseudoElement(node) => {
                if let Some(Item::PseudoElement(before)) = previous
                    && is_invalid_sub_pseudo_element(before.name, node.name)
                {
                    return Some(format!(
                        "\"{}\" is invalid after \"{}\"",
                        node.formatted(),
                        before.formatted()
                    ));
                }
                last_pseudo_element = Some(*node);
            }
            Item::Combinator => {
                if let Some(last) = last_pseudo_element {
                    return Some(format!(
                        "combinators are invalid after \"{}\"",
                        last.formatted()
                    ));
                }
            }
            _ => {}
        }
        previous = Some(item);
    }
    None
}

fn dir_reasons(ctx: &LintContext<'_>, selector: &AstNode<'_>) -> Vec<String> {
    let mut reasons = Vec::new();
    for node in ctx.nodes().descendants(selector.id()) {
        let AstKind::PseudoClassSelector(pseudo) = node.kind() else {
            continue;
        };
        let Some(name) = literal_name(&pseudo.name) else {
            continue;
        };
        if !name.eq_ignore_ascii_case("dir") {
            continue;
        }
        let valid = pseudo.arg.as_ref().is_some_and(|arg| {
            // The argument span may or may not include the parentheses.
            let text = ctx.slice(arg.span).trim();
            let text = text.strip_prefix('(').unwrap_or(text);
            let text = text.strip_suffix(')').unwrap_or(text).trim();
            in_list(DIR_IDENTIFIERS, text)
        });
        if !valid {
            reasons.push(format!(
                "expected \"ltr\" or \"rtl\" within \"{}\"",
                Pseudo {
                    is_element: false,
                    name,
                    has_arg: pseudo.arg.is_some(),
                }
                .formatted()
            ));
        }
    }
    reasons
}

fn push_raw(out: &mut Vec<(Span, String)>, selector: &str, span: Span, reason: &str) {
    out.push((span, rejected_message(selector, reason)));
}

/// Parses the original selector text for syntax errors PostCSS reports when the
/// parser rejected the selector or dropped it after an empty pseudo-class argument.
fn raw_selector_errors(selector: &str, base: u32) -> Vec<(Span, String)> {
    let mut out = Vec::new();
    let bytes = selector.as_bytes();
    let len = bytes.len();
    let full = Span {
        start: base,
        end: base + len as u32,
    };
    let at = |index: usize, length: usize| Span {
        start: base + index as u32,
        end: base + (index + length) as u32,
    };

    let trimmed_start = selector.len() - selector.trim_start().len();
    if bytes.get(trimmed_start) == Some(&b',') {
        push_raw(
            &mut out,
            selector,
            at(trimmed_start, 1),
            "selector is expected",
        );
    }

    // Unmatched closing parenthesis outside strings/brackets.
    let mut depth = 0isize;
    let mut i = 0usize;
    let mut quote: Option<u8> = None;
    while i < len {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'(' => depth += 1,
            b')' => {
                if depth == 0 {
                    push_raw(&mut out, selector, at(i, 1), "unexpected input");
                } else {
                    depth -= 1;
                }
            }
            _ => {}
        }
        i += 1;
    }

    // Attribute name starting with a digit: `[0foo]`.
    let mut i = 0usize;
    while i < len {
        if bytes[i] == b'[' {
            let mut j = i + 1;
            while j < len && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < len && bytes[j].is_ascii_digit() {
                push_raw(&mut out, selector, at(j, 1), "identifier is expected");
                break;
            }
        }
        i += 1;
    }

    // Doubled class dot: `.foo..bar`.
    if let Some(index) = selector.find("..") {
        push_raw(
            &mut out,
            selector,
            at(index + 1, 1),
            "identifier is expected",
        );
    }

    // `:nth-child(2n+)` trailing operator before `)`.
    let lower = selector.to_ascii_lowercase();
    if let Some(open) = lower.find(":nth-child(") {
        let arg_start = open + ":nth-child(".len();
        if let Some(close_rel) = lower[arg_start..].find(')') {
            let close = arg_start + close_rel;
            let arg = lower[arg_start..close].trim_end();
            if arg.ends_with('+') || arg.ends_with('-') {
                push_raw(&mut out, selector, at(close, 1), "integer is expected");
            }
        }
    }

    // Empty `:dir()` argument: the parser rejects it, so report it here.
    if let Some(open) = lower.find(":dir(") {
        if let Some(close_rel) = lower[open + 5..].find(')') {
            let close = open + 5 + close_rel;
            if lower[open + 5..close].trim().is_empty() {
                push_raw(
                    &mut out,
                    selector,
                    full,
                    "expected \"ltr\" or \"rtl\" within \":dir()\"",
                );
            }
        }
    }

    // Combinators inside `::slotted(...)` and after it.
    if let Some(open) = lower.find("::slotted(") {
        let arg_start = open + "::slotted(".len();
        let mut depth = 1isize;
        let mut close = arg_start;
        while close < len && depth > 0 {
            match bytes[close] {
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            if depth > 0 {
                close += 1;
            }
        }
        if depth == 0 && close < len {
            let arg = selector[arg_start..close].trim();
            if arg
                .bytes()
                .any(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'+' | b'~'))
            {
                push_raw(
                    &mut out,
                    selector,
                    full,
                    "combinators are invalid within \"::slotted()\"",
                );
            }
            let rest = &selector[close + 1..];
            let rest_trim = rest.trim_start();
            if rest_trim.len() < rest.len() || rest_trim.starts_with(['>', '+', '~']) {
                if !rest_trim.is_empty() {
                    push_raw(
                        &mut out,
                        selector,
                        full,
                        "combinators are invalid after \"::slotted()\"",
                    );
                }
            }
        }
    }

    out
}

impl CssRule for SelectorNoInvalid {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self {})
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::SelectorList(list) = node.kind() else {
            return;
        };
        if node.flags().in_keyframes() {
            return;
        }
        let Some(own) = standard_selector_rule(ctx, node) else {
            return;
        };
        if list.span != own.span {
            return;
        }

        let mut found = Vec::new();
        let full_selector = ctx.slice(list.span);
        let raw_errors = raw_selector_errors(full_selector, list.span.start);
        if !raw_errors.is_empty() {
            for (span, message) in raw_errors {
                ctx.report(Self::NAME, span, message);
            }
            return;
        }
        for child in ctx.nodes().descendants(node.id()) {
            if let AstKind::AttributeSelector(attr) = child.kind()
                && let Some(AttributeSelectorValue::TokenSeq(tokens)) = &attr.value
            {
                let span = Span {
                    start: tokens.span.start,
                    end: tokens.span.end.min(tokens.span.start + 1),
                };
                found.push((
                    span,
                    rejected_message(full_selector, "identifier is expected"),
                ));
                continue;
            }
            if child.parent() != Some(node.id()) {
                continue;
            }
            let AstKind::ComplexSelector(complex) = child.kind() else {
                continue;
            };
            let source = ctx.slice(complex.span);
            if !source.contains(':') {
                continue;
            }
            let mut reasons = unforgiving_reasons(ctx, child);
            reasons.extend(top_level_reason(complex));
            reasons.extend(dir_reasons(ctx, child));
            for reason in reasons {
                found.push((complex.span, rejected_message(source, &reason)));
            }
        }
        for (span, message) in found {
            ctx.report(Self::NAME, span, message);
        }
    }
}

crate::impl_rule_runner!(SelectorNoInvalid, run = [SelectorList]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{FailCase, Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorNoInvalid::NAME;

    const DIR_REASON: &str = "expected \"ltr\" or \"rtl\" within \":dir()\"";

    #[test]
    fn default_css() {
        let pass = [
            "a {}",
            ".foo {}",
            "a, b {}",
            "a > b {}",
            "a + b {}",
            "a ~ b {}",
            "[foo] {}",
            "[foo=\"bar\"] {}",
            ":hover {}",
            ":nth-child(2n+1) {}",
            ":not(.foo) {}",
            ":is(a, b) {}",
            ":has(> a) {}",
            "::before {}",
            "& a {}",
            "&:hover {}",
            ":dir(ltr) {}",
            ":dir(rtl) {}",
            ":dir(rtl), :lang(en) {}",
            "@keyframes foo { from {} 50% {} to {} }",
            ":nth-child(2n of .foo) {}",
            ":host {}",
            ":host(.foo) {}",
            ":host-context(::before) {}",
            "::slotted(.foo) {}",
            "::before::marker {}",
            "::part(foo)::before {}",
        ];

        let fail = vec![
            reject(
                "a ) b {}",
                None,
                rejected_message("a ) b", "unexpected input"),
                (1, 3, 1, 4),
            ),
            reject(
                ", a {}",
                None,
                rejected_message(", a", "selector is expected"),
                (1, 1, 1, 2),
            ),
            reject(
                ":nth-child(2n+) {}",
                None,
                rejected_message(":nth-child(2n+)", "integer is expected"),
                (1, 15, 1, 16),
            ),
            reject(
                "[0foo] {}",
                None,
                rejected_message("[0foo]", "identifier is expected"),
                (1, 2, 1, 3),
            ),
            reject(
                "[foo==bar] {}",
                None,
                rejected_message("[foo==bar]", "identifier is expected"),
                (1, 6, 1, 7),
            ),
            reject(
                ".foo..bar {}",
                None,
                rejected_message(".foo..bar", "identifier is expected"),
                (1, 6, 1, 7),
            ),
            reject(
                ":dir() {}",
                None,
                rejected_message(":dir()", "expected \"ltr\" or \"rtl\" within \":dir()\""),
                (1, 1, 1, 7),
            ),
            reject(
                "::slotted(a .foo) {}",
                None,
                rejected_message(
                    "::slotted(a .foo)",
                    "combinators are invalid within \"::slotted()\"",
                ),
                (1, 1, 1, 18),
            ),
            reject(
                "::slotted(> a) {}",
                None,
                rejected_message(
                    "::slotted(> a)",
                    "combinators are invalid within \"::slotted()\"",
                ),
                (1, 1, 1, 15),
            ),
            reject_warnings(
                "::slotted(a .foo) .foo {}",
                None,
                vec![
                    (
                        rejected_message(
                            "::slotted(a .foo) .foo",
                            "combinators are invalid within \"::slotted()\"",
                        ),
                        (1, 1, 1, 23),
                    ),
                    (
                        rejected_message(
                            "::slotted(a .foo) .foo",
                            "combinators are invalid after \"::slotted()\"",
                        ),
                        (1, 1, 1, 23),
                    ),
                ],
            ),
            reject(
                ":dir(foo) {}",
                None,
                rejected_message(":dir(foo)", "expected \"ltr\" or \"rtl\" within \":dir()\""),
                (1, 1, 1, 10),
            ),
            reject_warnings(
                ":dir(foo), :DIR(bar) {}",
                None,
                vec![
                    (
                        rejected_message(
                            ":dir(foo)",
                            "expected \"ltr\" or \"rtl\" within \":dir()\"",
                        ),
                        (1, 1, 1, 10),
                    ),
                    (
                        rejected_message(
                            ":DIR(bar)",
                            "expected \"ltr\" or \"rtl\" within \":dir()\"",
                        ),
                        (1, 12, 1, 21),
                    ),
                ],
            ),
            reject(
                ":not(::before) {}",
                None,
                rejected_message(
                    ":not(::before)",
                    "pseudo-elements are invalid within \":not()\"",
                ),
                (1, 1, 1, 15),
            ),
            reject(
                ".foo:has(::before) {}",
                None,
                rejected_message(
                    ".foo:has(::before)",
                    "pseudo-elements are invalid within \":has()\"",
                ),
                (1, 1, 1, 19),
            ),
            reject(
                ":nth-child(2n of ::before) {}",
                None,
                rejected_message(
                    ":nth-child(2n of ::before)",
                    "pseudo-elements are invalid within \":nth-child()\"",
                ),
                (1, 1, 1, 27),
            ),
            reject(
                ":host(::before) {}",
                None,
                rejected_message(
                    ":host(::before)",
                    "pseudo-elements are invalid within \":host()\"",
                ),
                (1, 1, 1, 16),
            ),
            reject(
                "::slotted(::before) {}",
                None,
                rejected_message(
                    "::slotted(::before)",
                    "pseudo-elements are invalid within \"::slotted()\"",
                ),
                (1, 1, 1, 20),
            ),
            reject(
                ".foo:has(.bar:has(.baz)) {}",
                None,
                rejected_message(
                    ".foo:has(.bar:has(.baz))",
                    "\":has()\" is invalid within \":has()\"",
                ),
                (1, 1, 1, 25),
            ),
            reject(
                ":host(a .foo) {}",
                None,
                rejected_message(
                    ":host(a .foo)",
                    "combinators are invalid within \":host()\"",
                ),
                (1, 1, 1, 14),
            ),
            reject(
                "a::after .foo {}",
                None,
                rejected_message("a::after .foo", "combinators are invalid after \"::after\""),
                (1, 1, 1, 14),
            ),
            reject(
                "::slotted(a) .foo {}",
                None,
                rejected_message(
                    "::slotted(a) .foo",
                    "combinators are invalid after \"::slotted()\"",
                ),
                (1, 1, 1, 18),
            ),
            reject(
                "::after::before {}",
                None,
                rejected_message(
                    "::after::before",
                    "\"::before\" is invalid after \"::after\"",
                ),
                (1, 1, 1, 16),
            ),
            reject(
                ":is(:not(::before)) {}",
                None,
                rejected_message(
                    ":is(:not(::before))",
                    "pseudo-elements are invalid within \":not()\"",
                ),
                (1, 1, 1, 20),
            ),
            reject(
                ".foo:has(:where(.bar:has(.baz))) {}",
                None,
                rejected_message(
                    ".foo:has(:where(.bar:has(.baz)))",
                    "\":has()\" is invalid within \":has()\"",
                ),
                (1, 1, 1, 33),
            ),
            reject(
                ":NOT(::BEFORE) {}",
                None,
                rejected_message(
                    ":NOT(::BEFORE)",
                    "pseudo-elements are invalid within \":not()\"",
                ),
                (1, 1, 1, 15),
            ),
        ];

        Tester::new(RULE_NAME, json!(true), pass, fail).test();
    }

    #[test]
    fn scss_syntax() {
        Tester::new(
            RULE_NAME,
            json!(true),
            ["#{$foo} {}", "%foo {}"],
            Vec::<FailCase>::new(),
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn pseudo_element_inside_nested_functional_pseudo_class_is_not_the_containers_concern() {
        Tester::new(
            RULE_NAME,
            json!(true),
            [":not(:is(::before)) {}"],
            Vec::<FailCase>::new(),
        )
        .test();
    }

    #[test]
    fn nesting_selector_disables_the_pseudo_element_structure_check() {
        Tester::new(
            RULE_NAME,
            json!(true),
            ["a::before & {}"],
            Vec::<FailCase>::new(),
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn less_conditional_rule_is_checked() {
        Tester::new(
            RULE_NAME,
            json!(true),
            Vec::<&str>::new(),
            [reject(
                ":dir(foo) when (@mode = huge) {}",
                None,
                rejected_message(":dir(foo)", "expected \"ltr\" or \"rtl\" within \":dir()\""),
                (1, 1, 1, 10),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
