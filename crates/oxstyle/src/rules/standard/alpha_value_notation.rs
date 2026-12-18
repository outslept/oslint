//! Enforces either number (`0.5`) or percentage (`50%`) notation for alpha
//! values (`alpha-value-notation`).
//!
//! # Checked Constructs
//!
//! Alpha values are inspected in two contexts:
//!
//! 1. **Dedicated alpha properties** (case-insensitive):
//!    `opacity`, `shape-image-threshold`, `fill-opacity`, `flood-opacity`,
//!    `stop-opacity`, `stroke-opacity`.
//!
//!    Every standalone numeric or percentage word **at any depth** of the
//!    declaration value is treated as an alpha value (Stylelint walks the whole
//!    value tree), so `var(--a, 0.5)` and `calc(0.5 + 0.1)` are checked too.
//!
//! 2. **Color functions** (case-insensitive): `color()`, `hsl()`, `hsla()`,
//!    `rgb()`, `rgba()`, `hwb()`, `lab()`, `lch()`, `oklab()`, `oklch()`, at any
//!    nesting depth.
//!
//!    Both CSS Color 3 legacy comma-separated syntax (the alpha channel is the
//!    4th argument of a 4-argument call) and CSS Color 4 modern syntax (the alpha
//!    channel is the first standalone word after the first top-level `/`) are
//!    supported, including relative color syntax such as
//!    `rgb(from rgb(127 127 127 / 25%) 0 0 0 / 50%)`.
//!
//! Both standard CSS declarations and SCSS `$variable: ...` declarations are
//! checked.
//!
//! # Fix formatting
//!
//! Converted numbers are formatted exactly like Stylelint does:
//! `Number(n.toPrecision(3)).toString()` (see [`format_js_number`]).
use memchr::memchr_iter;
use oxc_css_parser::Span;
use serde_json::Value;

use crate::{
    context::LintContext,
    diagnostic::Fix,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        OptionMatcher, decl_value_span, ident_span, options_matches, parse_option_matchers,
        sass_variable_value_span,
    },
};

crate::define_oxstyle_rule! {
    /// Specify percentage or number notation for alpha-values.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/alpha-value-notation>
    ///
    /// ### What it does
    ///
    /// Checks the alpha value of the alpha-only properties (`opacity`,
    /// `fill-opacity`, ...) and the alpha channel of the color functions
    /// (`rgb()`, `hsl()`, `color()`, ...) against the configured notation.
    /// Alpha values are checked at any nesting depth.
    ///
    /// ### Why is this bad?
    ///
    /// Mixing `0.5` and `50%` makes a code base harder to scan and to grep.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for the `"number"` option:
    /// ```css
    /// a { opacity: 50%; }
    /// a { color: rgb(0 0 0 / 50%); }
    /// ```
    ///
    /// Examples of **correct** code for the `"number"` option:
    /// ```css
    /// a { opacity: 0.5; }
    /// a { color: rgb(0 0 0 / 0.5); }
    /// ```
    "alpha-value-notation", style, fix = fix,
    short_description = "Specify percentage or number notation for alpha-values.";
    #[derive(Debug, Clone)]
    pub struct AlphaValueNotation {
        mode: AlphaMode,
        except_properties: Vec<OptionMatcher>,
    }
}

/// Alpha properties, matched case-insensitively against the whole property name.
const ALPHA_PROPS: [&str; 6] = [
    "opacity",
    "shape-image-threshold",
    "fill-opacity",
    "flood-opacity",
    "stop-opacity",
    "stroke-opacity",
];

/// Alpha functions. The prefilter matches these as a *suffix* before `(`
/// (Stylelint's regex has no word boundary), the walk matches them exactly.
const ALPHA_FUNCTION_NAMES: [&str; 10] = [
    "color", "hsl", "hsla", "rgb", "rgba", "hwb", "lab", "lch", "oklab", "oklch",
];

/// A legacy (comma separated) color function has the alpha as its 4th argument.
const LEGACY_ARGUMENT_COUNT: usize = 4;

/// The notation an alpha value is written in, and the notation the rule expects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AlphaMode {
    Number,
    Percentage,
}

impl AlphaMode {
    fn inverted(self) -> Self {
        match self {
            Self::Number => Self::Percentage,
            Self::Percentage => Self::Number,
        }
    }
}

/// Rule message without the `(alpha-value-notation)` suffix: the suffix is added
/// by the diagnostic layer, like for every other rule.
fn expected(unfixed: &str, fixed: &str) -> String {
    format!("Expected \"{unfixed}\" to be \"{fixed}\"")
}

// ---------------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------------

/// `exceptProperties`: a string, a regular expression, or a list of them.
fn except_properties(secondary: Option<&Value>) -> Vec<OptionMatcher> {
    parse_option_matchers(secondary.and_then(Value::as_object), "exceptProperties")
}
fn is_excepted(matchers: &[OptionMatcher], property: &str) -> bool {
    options_matches(matchers, property)
}

/// The source text of `span`, or `""` when the span is not a valid slice.
fn slice<'a>(ctx: &LintContext<'a>, span: Span) -> &'a str {
    ctx.source
        .get(span.start as usize..span.end as usize)
        .unwrap_or("")
}

// ---------------------------------------------------------------------------
// The rule
// ---------------------------------------------------------------------------

impl AlphaValueNotation {
    /// `[exceptProperties]` flips the expected notation for the listed properties.
    fn effective_mode(&self, property: &str) -> AlphaMode {
        if !self.except_properties.is_empty() && is_excepted(&self.except_properties, property) {
            self.mode.inverted()
        } else {
            self.mode
        }
    }

    /// Checks one declaration value. Cheap checks first: property name, function
    /// prefilter, digit scan. The value is parsed only when something can match.
    fn check_value<'a>(&self, property: &str, value: Span, ctx: &mut LintContext<'a>) {
        let is_alpha_property = ALPHA_PROPS
            .iter()
            .any(|name| property.eq_ignore_ascii_case(name));
        let text = slice(ctx, value);
        if !is_alpha_property && !contains_alpha_function(text) {
            return;
        }
        if !text.bytes().any(|byte| byte.is_ascii_digit()) {
            return;
        }

        let mode = self.effective_mode(property);
        let nodes = parse_nodes(text);
        let mut violations: Vec<(usize, usize, String)> = Vec::new();

        for (index, node) in nodes.iter().enumerate() {
            if !matches!(node.kind, NodeKind::Word | NodeKind::Function) {
                continue;
            }
            let own = &text[node.start..node.end];
            if is_alpha_property && own.bytes().any(|byte| byte.is_ascii_digit()) {
                collect_violation(node, text, mode, &mut violations);
            }
            if node.kind == NodeKind::Function
                && ALPHA_FUNCTION_NAMES
                    .iter()
                    .any(|name| own.eq_ignore_ascii_case(name))
                && let Some(alpha) = find_alpha_in_function(&nodes, index)
            {
                collect_violation(&nodes[alpha], text, mode, &mut violations);
            }
        }

        for (start, end, fixed) in violations {
            let span = Span {
                start: value.start + start as u32,
                end: value.start + end as u32,
            };
            let message = expected(&text[start..end], &fixed);
            ctx.report_with_fix(Self::NAME, span, message, Fix::single(span, fixed));
        }
    }
}

impl CssRule for AlphaValueNotation {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let mode = match primary?.as_str()? {
            "number" => AlphaMode::Number,
            "percentage" => AlphaMode::Percentage,
            _ => return None,
        };
        Some(Self {
            mode,
            except_properties: except_properties(secondary),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        match node.kind() {
            AstKind::Declaration(decl) => {
                let Some(value) = decl_value_span(ctx.source, decl) else {
                    return;
                };
                let property = slice(ctx, ident_span(&decl.name));
                self.check_value(property, value, ctx);
            }
            AstKind::SassVariableDeclaration(decl) => {
                let Some(value) = sass_variable_value_span(ctx.source, decl) else {
                    return;
                };
                // The name includes the leading `$`, like PostCSS's `decl.prop`.
                let property = slice(
                    ctx,
                    Span {
                        start: decl.span.start,
                        end: decl.name.span.end,
                    },
                );
                self.check_value(property, value, ctx);
            }
            _ => {}
        }
    }
}

crate::impl_rule_runner!(
    AlphaValueNotation,
    run = [Declaration, SassVariableDeclaration]
);

// ---------------------------------------------------------------------------
// Prefilter and alpha lookup
// ---------------------------------------------------------------------------

/// `/(?:color|hsla?|rgba?|hwb|lab|lch|oklab|oklch)\(/i`: the name is a suffix of
/// whatever precedes a `(`, with no word boundary (`xcolor(` matches).
fn contains_alpha_function(text: &str) -> bool {
    let bytes = text.as_bytes();
    memchr_iter(b'(', bytes).any(|open| {
        let head = &bytes[..open];
        ALPHA_FUNCTION_NAMES.iter().any(|name| {
            head.len() >= name.len()
                && head[head.len() - name.len()..].eq_ignore_ascii_case(name.as_bytes())
        })
    })
}

/// The alpha node of a color function, looking at its direct children only.
///
/// - legacy syntax (any comma): the 4th word/function when there are exactly four;
/// - modern syntax: the first word after the first `/`.
fn find_alpha_in_function(nodes: &[Node], function: usize) -> Option<usize> {
    let children = || direct_children(nodes, function);

    if children().any(|child| nodes[child].kind == NodeKind::Div(b',')) {
        let arguments = || {
            children()
                .filter(|&child| matches!(nodes[child].kind, NodeKind::Word | NodeKind::Function))
        };
        return if arguments().count() == LEGACY_ARGUMENT_COUNT {
            arguments().nth(LEGACY_ARGUMENT_COUNT - 1)
        } else {
            None
        };
    }

    children()
        .skip_while(|&child| nodes[child].kind != NodeKind::Div(b'/'))
        .skip(1)
        .find(|&child| nodes[child].kind == NodeKind::Word)
}

/// Records a violation when `node` is a number/percentage in the wrong notation.
fn collect_violation(
    node: &Node,
    text: &str,
    mode: AlphaMode,
    violations: &mut Vec<(usize, usize, String)>,
) {
    if let Some(fixed) = convert(&text[node.start..node.end], mode) {
        violations.push((node.start, node.end, fixed));
    }
}
// ---------------------------------------------------------------------------
// A minimal `postcss-value-parser` model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NodeKind {
    Word,
    Function,
    /// `/`, `,` or `:`.
    Div(u8),
    Quoted,
    Comment,
}

/// A node of the value, stored in pre-order in one flat vector.
#[derive(Debug, Clone, Copy)]
struct Node {
    kind: NodeKind,
    start: usize,
    /// End of the node's own text: the whole word, or the function *name*.
    end: usize,
    /// Number of nodes nested inside this function (always `0` for other kinds).
    descendants: usize,
}

fn leaf(kind: NodeKind, start: usize, end: usize) -> Node {
    Node {
        kind,
        start,
        end,
        descendants: 0,
    }
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0C)
}

/// Parses `text` into pre-order nodes. Iterative (no recursion), single pass;
/// never panics on unbalanced input.
fn parse_nodes(text: &str) -> Vec<Node> {
    let bytes = text.as_bytes();
    let mut nodes: Vec<Node> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        let byte = bytes[i];
        match byte {
            _ if is_space(byte) => i += 1,
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let end = text[i + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |offset| i + 2 + offset + 2);
                nodes.push(leaf(NodeKind::Comment, i, end));
                i = end;
            }
            b'/' | b',' | b':' => {
                nodes.push(leaf(NodeKind::Div(byte), i, i + 1));
                i += 1;
            }
            b'"' | b'\'' => {
                let end = skip_string(bytes, i);
                nodes.push(leaf(NodeKind::Quoted, i, end));
                i = end;
            }
            b'(' => {
                // A bare parenthesis is a function with an empty name.
                open.push(nodes.len());
                nodes.push(leaf(NodeKind::Function, i, i));
                i += 1;
            }
            b')' => {
                if let Some(index) = open.pop() {
                    nodes[index].descendants = nodes.len() - index - 1;
                }
                i += 1;
            }
            _ => {
                let end = word_end(bytes, i);
                if bytes.get(end) == Some(&b'(') {
                    let function = nodes.len();
                    nodes.push(leaf(NodeKind::Function, i, end));
                    if text[i..end].eq_ignore_ascii_case("url")
                        && !starts_with_quote(bytes, end + 1)
                    {
                        // An unquoted `url()` body is opaque.
                        i = skip_url_body(bytes, end + 1);
                    } else {
                        open.push(function);
                        i = end + 1;
                    }
                } else {
                    nodes.push(leaf(NodeKind::Word, i, end));
                    i = end;
                }
            }
        }
    }

    while let Some(index) = open.pop() {
        nodes[index].descendants = nodes.len() - index - 1;
    }
    nodes
}

/// End of the word starting at `start`. The first byte is never a delimiter
/// (the caller handles those), so this always advances.
fn word_end(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = (i + 2).min(bytes.len()),
            b' ' | b'\t' | b'\n' | b'\r' | 0x0C | b'"' | b'\'' | b'(' | b')' | b'/' | b','
            | b':' => break,
            _ => i += 1,
        }
    }
    i
}

/// Index just after the string starting at `start` (or the end when unclosed).
fn skip_string(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            byte if byte == quote => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

fn starts_with_quote(bytes: &[u8], from: usize) -> bool {
    bytes
        .get(from..)
        .and_then(|rest| rest.iter().find(|&&byte| !is_space(byte)))
        .is_some_and(|&byte| byte == b'"' || byte == b'\'')
}

/// Index just after the `)` closing an unquoted `url(`, or the end when unclosed.
fn skip_url_body(bytes: &[u8], from: usize) -> usize {
    let mut i = from;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b')' => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

/// Direct children of the function node at `parent`, in order.
fn direct_children(nodes: &[Node], parent: usize) -> impl Iterator<Item = usize> + '_ {
    let end = parent + 1 + nodes[parent].descendants;
    let mut next = parent + 1;
    std::iter::from_fn(move || {
        if next >= end {
            return None;
        }
        let current = next;
        next += 1 + nodes[current].descendants;
        Some(current)
    })
}

// ---------------------------------------------------------------------------
// Numbers
// ---------------------------------------------------------------------------

/// A number followed by nothing (`Number`) or by `%` (`Percentage`).
fn parse_notation(raw: &str) -> Option<(f64, AlphaMode)> {
    let (number, unit) = parse_css_number(raw)?;
    match unit {
        "" => Some((number, AlphaMode::Number)),
        "%" => Some((number, AlphaMode::Percentage)),
        _ => None,
    }
}

/// Splits `text` into its leading CSS number and the remaining unit.
/// `1.` is not a number: the dot needs a digit after it.
fn parse_css_number(text: &str) -> Option<(f64, &str)> {
    let bytes = text.as_bytes();
    let digit_at = |index: usize| bytes.get(index).is_some_and(u8::is_ascii_digit);
    let mut i = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));

    let integer_start = i;
    while digit_at(i) {
        i += 1;
    }
    let mut digits = i - integer_start;
    if bytes.get(i) == Some(&b'.') && digit_at(i + 1) {
        i += 1;
        let fraction_start = i;
        while digit_at(i) {
            i += 1;
        }
        digits += i - fraction_start;
    }
    if digits == 0 {
        return None;
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(bytes.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        if digit_at(j) {
            while digit_at(j) {
                j += 1;
            }
            i = j;
        }
    }
    let number = text[..i].parse::<f64>().ok()?;
    Some((number, &text[i..]))
}

/// Rewrites `raw` in the `target` notation: `Number((n * 100).toPrecision(3))%` for
/// percentages, `Number((n / 100).toPrecision(3))` for numbers.
///
/// `None` when `raw` is not a plain number or percentage, or is already written
/// in the `target` notation.
fn convert(raw: &str, target: AlphaMode) -> Option<String> {
    let (number, notation) = parse_notation(raw)?;
    if notation == target {
        return None;
    }
    Some(match target {
        AlphaMode::Number => format_js_number(number / 100.0),
        AlphaMode::Percentage => format!("{}%", format_js_number(number * 100.0)),
    })
}
/// `Number(value.toPrecision(3)).toString()`.
///
/// Rounds to three significant digits, ties away from zero (the exact decimal
/// expansion is used, so only true ties round up), then prints like
/// `Number.prototype.toString`: plain notation for exponents in `-7 < e < 21`.
fn format_js_number(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if value == 0.0 {
        return "0".to_string();
    }

    let sign = if value < 0.0 { "-" } else { "" };
    let expanded = format!("{:.25e}", value.abs());
    let (mantissa, exponent) = expanded.split_once('e').unwrap_or((expanded.as_str(), "0"));
    let mut exponent: i32 = exponent.parse().unwrap_or(0);

    let mut digits = mantissa
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|byte| u32::from(byte - b'0'));
    let [first, second, third, fourth] = std::array::from_fn(|_| digits.next().unwrap_or(0));
    let mut significant = first * 100 + second * 10 + third;
    if fourth >= 5 {
        significant += 1;
        if significant == 1000 {
            significant = 100;
            exponent += 1;
        }
    }

    let mut digits = significant.to_string();
    digits.truncate(digits.trim_end_matches('0').len());
    let count = digits.len() as i32;
    let point = exponent + 1;

    let body = if count <= point && point <= 21 {
        format!("{digits}{}", "0".repeat((point - count) as usize))
    } else if 0 < point && point <= 21 {
        format!(
            "{}.{}",
            &digits[..point as usize],
            &digits[point as usize..]
        )
    } else if -6 < point && point <= 0 {
        format!("0.{}{digits}", "0".repeat((-point) as usize))
    } else {
        let power = point - 1;
        let power_sign = if power < 0 { '-' } else { '+' };
        if count == 1 {
            format!("{digits}e{power_sign}{}", power.abs())
        } else {
            format!(
                "{}.{}e{power_sign}{}",
                &digits[..1],
                &digits[1..],
                power.abs()
            )
        }
    };
    format!("{sign}{body}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_edit, reject_edit_warnings, reject_warnings};
    use serde_json::json;

    // ------------------------------------------------------------------
    // Alpha-value notation cases
    // ------------------------------------------------------------------

    /// Stylelint multi-line case (`stripIndent`), number notation.
    const GRADIENT_PERCENT: &str = "a {\n\tbackground-image: linear-gradient(\n\t\tto right,\n\t\thwb(270 60% 70% / 10%)\n\t\tlch(56.29% 19.86 236.62 / 40%)\n\t);\n}";
    const GRADIENT_NUMBER_FIXED: &str = "a {\n\tbackground-image: linear-gradient(\n\t\tto right,\n\t\thwb(270 60% 70% / 0.1)\n\t\tlch(56.29% 19.86 236.62 / 0.4)\n\t);\n}";
    /// Stylelint multi-line case (`stripIndent`), percentage notation.
    const GRADIENT_NUMBER: &str = "a {\n\tbackground-image: linear-gradient(\n\t\tto right,\n\t\thwb(270 60% 70% / 0.1)\n\t\tlch(56.29% 19.86 236.62 / 0.40)\n\t);\n}";
    const GRADIENT_PERCENT_FIXED: &str = "a {\n\tbackground-image: linear-gradient(\n\t\tto right,\n\t\thwb(270 60% 70% / 10%)\n\t\tlch(56.29% 19.86 236.62 / 40%)\n\t);\n}";

    #[test]
    fn stylelint_number() {
        let pass = [
            "a { opacity: 0.1 }",
            "a { shape-image-threshold: .5 }",
            "a { OPACITY: /*comment*/0.1 }",
            "a { opacity: var(--alpha) }",
            "a { color: rgb(0, 0, 0) }",
            "a { color: rgb(0 0 0) }",
            "a { color: rgba(0, 0, 0, 0.5) }",
            "a { color: rgb(0 0 0 / 0.5) }",
            "a { color: hsl(198deg 28% 50% / .50) }",
            "a { color: hsla(30, 100%, 50%, .6) }",
            "a { color: RGB(0 0 0 / 0.5) }",
            "a { color: hsla(var(--hue), var(--sat), var(--sat), var(--alpha)) }",
            "a { color: hsl(var(--hsl) / 0.5) }",
            "a { color: lch(56.29% 19.86 10 / var(--alpha)) }",
            "a { color: oklch(56.29% 19.86 10 / var(--alpha)) }",
            "a { color: rgba(0, 0, 0, 0.5/*comment*/) }",
            "a { color: rgb(0 0 0 / /*comment*/0.5) }",
            "a { color: color(display-p3 0 0 0 / 0.5) }",
            "a { color: color(display-p3 0 0 0) }",
            // Relative color syntax
            "a { color: rgb(from blue 0 0 0 / 0.5) }",
            "a { color: hsl(from blue 198deg 28% 50% / .50) }",
            "a { color: RGB(from blue 0 0 0 / 0.5) }",
            "a { color: hsl(from blue var(--hsl) / 0.5) }",
            "a { color: lch(from rgb(0 0 0) 56.29% 19.86 10 / var(--alpha)) }",
            "a { color: oklch(from #fff 56.29% 19.86 10 / var(--alpha)) }",
            "a { color: rgb(from blue 0 0 0 / /*comment*/0.5) }",
            "a { color: color(from blue display-p3 0 0 0 / 0.5) }",
        ];
        let fail = [
            reject(
                "a { opacity: 10% }",
                "a { opacity: 0.1 }",
                expected("10%", "0.1"),
                (1, 14, 1, 17),
            ),
            reject(
                "a { shape-image-threshold: 50% }",
                "a { shape-image-threshold: 0.5 }",
                expected("50%", "0.5"),
                (1, 28, 1, 31),
            ),
            reject(
                "feDropShadow { flood-opacity: 50% }",
                "feDropShadow { flood-opacity: 0.5 }",
                expected("50%", "0.5"),
                (1, 31, 1, 34),
            ),
            reject(
                "a { color: rgba(0, 0, 0, 50%) }",
                "a { color: rgba(0, 0, 0, 0.5) }",
                expected("50%", "0.5"),
                (1, 26, 1, 29),
            ),
            reject(
                "a { color: rgb(0 0 0 / 50%) }",
                "a { color: rgb(0 0 0 / 0.5) }",
                expected("50%", "0.5"),
                (1, 24, 1, 27),
            ),
            reject(
                "a { color: HSL(198DEG 28% 50% / 10%) }",
                "a { color: HSL(198DEG 28% 50% / 0.1) }",
                expected("10%", "0.1"),
                (1, 33, 1, 36),
            ),
            reject(
                "a { color: rgba(0, 0, 0, 50%/*comment*/) }",
                "a { color: rgba(0, 0, 0, 0.5/*comment*/) }",
                expected("50%", "0.5"),
                (1, 26, 1, 29),
            ),
            reject(
                "a { color: hsl(var(--hsl) / 50%) }",
                "a { color: hsl(var(--hsl) / 0.5) }",
                expected("50%", "0.5"),
                (1, 29, 1, 32),
            ),
            reject(
                "a { color: hsl(var(--hsl) / /* comment*/ 50%) }",
                "a { color: hsl(var(--hsl) / /* comment*/ 0.5) }",
                expected("50%", "0.5"),
                (1, 42, 1, 45),
            ),
            reject_warnings(
                GRADIENT_PERCENT,
                GRADIENT_NUMBER_FIXED,
                vec![
                    (expected("10%", "0.1"), (4, 21, 4, 24)),
                    (expected("40%", "0.4"), (5, 29, 5, 32)),
                ],
            ),
            // Floating-point conversions.
            reject(
                "a { opacity: 14% }",
                "a { opacity: 0.14 }",
                expected("14%", "0.14"),
                (1, 14, 1, 17),
            ),
            reject(
                "a { opacity: 0.3% }",
                "a { opacity: 0.003 }",
                expected("0.3%", "0.003"),
                (1, 14, 1, 18),
            ),
            reject_warnings(
                "a { color: rgb(from rgb(127 127 127 / 25%) 0 0 0 / 50%) }",
                "a { color: rgb(from rgb(127 127 127 / 0.25) 0 0 0 / 0.5) }",
                vec![
                    (expected("50%", "0.5"), (1, 52, 1, 55)),
                    (expected("25%", "0.25"), (1, 39, 1, 42)),
                ],
            ),
            reject(
                "a { color: color(display-p3 0 0 0 / 50%) }",
                "a { color: color(display-p3 0 0 0 / 0.5) }",
                expected("50%", "0.5"),
                (1, 37, 1, 40),
            ),
        ];
        Tester::new(AlphaValueNotation::NAME, json!("number"), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_percentage() {
        let pass = [
            "a { opacity: 10% }",
            "a { shape-image-threshold: 50% }",
            "a { OPACITY: /*comment*/10% }",
            "a { color: rgba(0, 0, 0, 50%) }",
            "a { color: RGB(0 0 0 / 50%) }",
            "a { color: lch(56.29% 19.86 10 / var(--alpha)) }",
            "a { color: color(display-p3 0 0 0) }",
            "a { color: color(display-p3 0 0 0 / 50%) }",
        ];
        let fail = [
            reject(
                "a { opacity: 0.1 }",
                "a { opacity: 10% }",
                expected("0.1", "10%"),
                (1, 14, 1, 17),
            ),
            reject(
                "a { color: rgba(0, 0, 0, .5) }",
                "a { color: rgba(0, 0, 0, 50%) }",
                expected(".5", "50%"),
                (1, 26, 1, 28),
            ),
            reject(
                "a { color: HSL(198DEG 28% 50% / 0.1) }",
                "a { color: HSL(198DEG 28% 50% / 10%) }",
                expected("0.1", "10%"),
                (1, 33, 1, 36),
            ),
            reject_warnings(
                GRADIENT_NUMBER,
                GRADIENT_PERCENT_FIXED,
                vec![
                    (expected("0.1", "10%"), (4, 21, 4, 24)),
                    (expected("0.40", "40%"), (5, 29, 5, 33)),
                ],
            ),
            reject(
                "a { opacity: 0.14 }",
                "a { opacity: 14% }",
                expected("0.14", "14%"),
                (1, 14, 1, 18),
            ),
            reject(
                "a { opacity: 0.003 }",
                "a { opacity: 0.3% }",
                expected("0.003", "0.3%"),
                (1, 14, 1, 19),
            ),
        ];
        Tester::new(AlphaValueNotation::NAME, json!("percentage"), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_number_with_except_properties() {
        let pass = [
            "a { opacity: 50% }",
            "a { shape-image-threshold: .5 }",
            "a { color: rgb(0 0 0 / 0.5) }",
        ];
        let fail = [
            reject(
                "a { opacity: 0.1 }",
                "a { opacity: 10% }",
                expected("0.1", "10%"),
                (1, 14, 1, 17),
            ),
            reject(
                "a { color: rgba(0, 0, 0, 50%) }",
                "a { color: rgba(0, 0, 0, 0.5) }",
                expected("50%", "0.5"),
                (1, 26, 1, 29),
            ),
            reject_warnings(
                "a { color: rgba(0, 0, 0, 50%); background-color: rgba(0, 0, 0, 70%); }",
                "a { color: rgba(0, 0, 0, 0.5); background-color: rgba(0, 0, 0, 0.7); }",
                vec![
                    (expected("50%", "0.5"), (1, 26, 1, 29)),
                    (expected("70%", "0.7"), (1, 64, 1, 67)),
                ],
            ),
        ];
        Tester::new(
            AlphaValueNotation::NAME,
            json!(["number", { "exceptProperties": ["opacity"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_percentage_with_except_properties() {
        let pass = [
            "a { opacity: 0.5 }",
            "a { shape-image-threshold: 50% }",
            "a { color: rgb(0 0 0 / 50%) }",
        ];
        let fail = [
            reject(
                "a { opacity: 10%; }",
                "a { opacity: 0.1; }",
                expected("10%", "0.1"),
                (1, 14, 1, 17),
            ),
            reject(
                "a { color: rgba(0, 0, 0, 0.5) }",
                "a { color: rgba(0, 0, 0, 50%) }",
                expected("0.5", "50%"),
                (1, 26, 1, 29),
            ),
            reject_warnings(
                "a { color: rgba(0, 0, 0, 0.5); background-color: rgba(0, 0, 0, 0.7); }",
                "a { color: rgba(0, 0, 0, 50%); background-color: rgba(0, 0, 0, 70%); }",
                vec![
                    (expected("0.5", "50%"), (1, 26, 1, 29)),
                    (expected("0.7", "70%"), (1, 64, 1, 67)),
                ],
            ),
        ];
        Tester::new(
            AlphaValueNotation::NAME,
            json!(["percentage", { "exceptProperties": ["opacity"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_scss_number() {
        Tester::new(
            AlphaValueNotation::NAME,
            json!("number"),
            [
                "$a: rgb(0, 0, 0);",
                "$a: rgb(0 0 0);",
                "$a: rgba(0, 0, 0, 0.5);",
                "$a: rgb(0 0 0 / 0.5);",
                "a { color: rgb(0 0 0 / $a) }",
            ],
            [reject(
                "$a: rgb(0 0 0 / 50%);",
                "$a: rgb(0 0 0 / 0.5);",
                expected("50%", "0.5"),
                (1, 17, 1, 20),
            )],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_scss_percentage() {
        Tester::new(
            AlphaValueNotation::NAME,
            json!("percentage"),
            [
                "$a: rgba(0, 0, 0, 50%);",
                "$a: rgb(0 0 0 / 50%);",
                "$a: 50%; a { color: rgb(0 0 0 / $a) }",
                "$a: 0.5; a { color: rgb(0 0 0 / $a) }",
            ],
            [reject(
                "$a: rgb(0 0 0 / 0.5);",
                "$a: rgb(0 0 0 / 50%);",
                expected("0.5", "50%"),
                (1, 17, 1, 20),
            )],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_compute_edit_info_number() {
        Tester::new(
            AlphaValueNotation::NAME,
            json!("number"),
            [],
            [
                reject_edit(
                    "a { opacity: 10%; }",
                    expected("10%", "0.1"),
                    (1, 14, 1, 17),
                    (13, 16, "0.1"),
                ),
                reject_edit(
                    "a { shape-image-threshold: 50% };",
                    expected("50%", "0.5"),
                    (1, 28, 1, 31),
                    (27, 30, "0.5"),
                ),
                reject_edit(
                    "feDropShadow { flood-opacity: 50% }",
                    expected("50%", "0.5"),
                    (1, 31, 1, 34),
                    (30, 33, "0.5"),
                ),
                reject_edit(
                    "a { color: rgba(0, 0, 0, 50%) }",
                    expected("50%", "0.5"),
                    (1, 26, 1, 29),
                    (25, 28, "0.5"),
                ),
                reject_edit_warnings(
                    "a { color: rgba(0, 0, 0, 50%); background-color: rgba(0, 0, 0, 70%); }",
                    vec![
                        (
                            expected("50%", "0.5"),
                            (1, 26, 1, 29),
                            Some((25, 28, "0.5")),
                        ),
                        (
                            expected("70%", "0.7"),
                            (1, 64, 1, 67),
                            Some((63, 66, "0.7")),
                        ),
                    ],
                ),
                reject_edit_warnings(
                    "a { opacity: 10%; shape-image-threshold: 50%; }",
                    vec![
                        (
                            expected("10%", "0.1"),
                            (1, 14, 1, 17),
                            Some((13, 16, "0.1")),
                        ),
                        (
                            expected("50%", "0.5"),
                            (1, 42, 1, 45),
                            Some((41, 44, "0.5")),
                        ),
                    ],
                ),
                reject_edit(
                    "@keyframes name { color: rgba(0, 0, 0, 45%); }",
                    expected("45%", "0.45"),
                    (1, 40, 1, 43),
                    (39, 42, "0.45"),
                ),
                reject_edit(
                    "a { color: red; opacity: 30%; }",
                    expected("30%", "0.3"),
                    (1, 26, 1, 29),
                    (25, 28, "0.3"),
                ),
            ],
        )
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn stylelint_compute_edit_info_percentage() {
        Tester::new(
            AlphaValueNotation::NAME,
            json!("percentage"),
            [],
            [
                reject_edit(
                    "a { opacity: 0.1; }",
                    expected("0.1", "10%"),
                    (1, 14, 1, 17),
                    (13, 16, "10%"),
                ),
                reject_edit(
                    "a { shape-image-threshold: 0.5 }",
                    expected("0.5", "50%"),
                    (1, 28, 1, 31),
                    (27, 30, "50%"),
                ),
                reject_edit(
                    "feDropShadow { flood-opacity: 0.5 }",
                    expected("0.5", "50%"),
                    (1, 31, 1, 34),
                    (30, 33, "50%"),
                ),
                reject_edit(
                    "a { color: rgba(0, 0, 0, 0.5) }",
                    expected("0.5", "50%"),
                    (1, 26, 1, 29),
                    (25, 28, "50%"),
                ),
                reject_edit_warnings(
                    "a { color: rgba(0, 0, 0, 0.5); background-color: rgba(0, 0, 0, 0.7); }",
                    vec![
                        (
                            expected("0.5", "50%"),
                            (1, 26, 1, 29),
                            Some((25, 28, "50%")),
                        ),
                        (
                            expected("0.7", "70%"),
                            (1, 64, 1, 67),
                            Some((63, 66, "70%")),
                        ),
                    ],
                ),
                reject_edit_warnings(
                    "a { opacity: 0.1; shape-image-threshold: 0.5; }",
                    vec![
                        (
                            expected("0.1", "10%"),
                            (1, 14, 1, 17),
                            Some((13, 16, "10%")),
                        ),
                        (
                            expected("0.5", "50%"),
                            (1, 42, 1, 45),
                            Some((41, 44, "50%")),
                        ),
                    ],
                ),
                reject_edit(
                    "a { color: red; opacity: 0.3; }",
                    expected("0.3", "30%"),
                    (1, 26, 1, 29),
                    (25, 28, "30%"),
                ),
            ],
        )
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn every_alpha_property_and_function_name() {
        let pass = [
            "a { fill-opacity: 0.1 }",
            "a { flood-opacity: 0.1 }",
            "a { stop-opacity: 0.1 }",
            "a { stroke-opacity: 0.1 }",
            "a { opacity: 1 }",
            "a { color: hsl(0 0% 0% / 0.1) }",
            "a { color: hsla(0, 0%, 0%, 0.1) }",
            "a { color: hwb(0 0% 0% / 0.1) }",
            "a { color: lab(0% 0 0 / 0.1) }",
            "a { color: lch(0% 0 0 / 0.1) }",
            "a { color: oklab(0% 0 0 / 0.1) }",
            "a { color: oklch(0% 0 0 / 0.1) }",
        ];
        let fail = [
            reject(
                "a { fill-opacity: 50% }",
                "a { fill-opacity: 0.5 }",
                expected("50%", "0.5"),
                (1, 19, 1, 22),
            ),
            reject(
                "a { FLOOD-OPACITY: 50% }",
                "a { FLOOD-OPACITY: 0.5 }",
                expected("50%", "0.5"),
                (1, 20, 1, 23),
            ),
            reject(
                "a { stop-opacity: 50% }",
                "a { stop-opacity: 0.5 }",
                expected("50%", "0.5"),
                (1, 19, 1, 22),
            ),
            reject(
                "a { stroke-opacity: 50% }",
                "a { stroke-opacity: 0.5 }",
                expected("50%", "0.5"),
                (1, 21, 1, 24),
            ),
            reject(
                "a { color: hsla(0, 0%, 0%, 10%) }",
                "a { color: hsla(0, 0%, 0%, 0.1) }",
                expected("10%", "0.1"),
                (1, 28, 1, 31),
            ),
            reject(
                "a { color: hsl(0 0% 0% / 10%) }",
                "a { color: hsl(0 0% 0% / 0.1) }",
                expected("10%", "0.1"),
                (1, 26, 1, 29),
            ),
            reject(
                "a { color: hwb(0 0% 0% / 10%) }",
                "a { color: hwb(0 0% 0% / 0.1) }",
                expected("10%", "0.1"),
                (1, 26, 1, 29),
            ),
            reject(
                "a { color: lab(0% 0 0 / 10%) }",
                "a { color: lab(0% 0 0 / 0.1) }",
                expected("10%", "0.1"),
                (1, 25, 1, 28),
            ),
            reject(
                "a { color: lch(0% 0 0 / 10%) }",
                "a { color: lch(0% 0 0 / 0.1) }",
                expected("10%", "0.1"),
                (1, 25, 1, 28),
            ),
            reject(
                "a { color: oklab(0% 0 0 / 10%) }",
                "a { color: oklab(0% 0 0 / 0.1) }",
                expected("10%", "0.1"),
                (1, 27, 1, 30),
            ),
            reject(
                "a { color: oklch(0% 0 0 / 10%) }",
                "a { color: oklch(0% 0 0 / 0.1) }",
                expected("10%", "0.1"),
                (1, 27, 1, 30),
            ),
            reject_warnings(
                "a { background-image: linear-gradient(to right, hwb(0 0% 0% / 10%) 20%, lch(0% 0 0 / 50%) 50%); }",
                "a { background-image: linear-gradient(to right, hwb(0 0% 0% / 0.1) 20%, lch(0% 0 0 / 0.5) 50%); }",
                vec![
                    (expected("10%", "0.1"), (1, 63, 1, 66)),
                    (expected("50%", "0.5"), (1, 86, 1, 89)),
                ],
            ),
        ];
        Tester::new(AlphaValueNotation::NAME, json!("number"), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn percentage_every_alpha_property() {
        let pass = [
            "a { opacity: 100% }",
            "a { fill-opacity: 10% }",
            "a { color: hsla(0, 0%, 0%, 10%) }",
            "a { color: rgb(from rgb(127 127 127 / 25%) 0 0 0 / 50%) }",
        ];
        let fail = [
            reject(
                "a { opacity: .5 }",
                "a { opacity: 50% }",
                expected(".5", "50%"),
                (1, 14, 1, 16),
            ),
            reject(
                "a { fill-opacity: 0.5 }",
                "a { fill-opacity: 50% }",
                expected("0.5", "50%"),
                (1, 19, 1, 22),
            ),
            reject_warnings(
                "a { color: rgb(from rgb(127 127 127 / 0.25) 0 0 0 / 0.5) }",
                "a { color: rgb(from rgb(127 127 127 / 25%) 0 0 0 / 50%) }",
                vec![
                    (expected("0.5", "50%"), (1, 53, 1, 56)),
                    (expected("0.25", "25%"), (1, 39, 1, 43)),
                ],
            ),
        ];
        Tester::new(AlphaValueNotation::NAME, json!("percentage"), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn fix_uses_three_significant_digits() {
        Tester::new(
            AlphaValueNotation::NAME,
            json!("number"),
            [],
            [
                reject(
                    "a { opacity: 33.33% }",
                    "a { opacity: 0.333 }",
                    expected("33.33%", "0.333"),
                    (1, 14, 1, 20),
                ),
                reject(
                    "a { opacity: 99.99% }",
                    "a { opacity: 1 }",
                    expected("99.99%", "1"),
                    (1, 14, 1, 20),
                ),
                reject(
                    "a { opacity: 100% }",
                    "a { opacity: 1 }",
                    expected("100%", "1"),
                    (1, 14, 1, 18),
                ),
                reject(
                    "a { opacity: 0% }",
                    "a { opacity: 0 }",
                    expected("0%", "0"),
                    (1, 14, 1, 16),
                ),
                reject(
                    "a { opacity: 10.50% }",
                    "a { opacity: 0.105 }",
                    expected("10.50%", "0.105"),
                    (1, 14, 1, 20),
                ),
            ],
        )
        .with_fix(true)
        .test();
        Tester::new(
            AlphaValueNotation::NAME,
            json!("percentage"),
            [],
            [
                reject(
                    "a { opacity: 0.1234 }",
                    "a { opacity: 12.3% }",
                    expected("0.1234", "12.3%"),
                    (1, 14, 1, 20),
                ),
                reject(
                    "a { opacity: 0.1050 }",
                    "a { opacity: 10.5% }",
                    expected("0.1050", "10.5%"),
                    (1, 14, 1, 20),
                ),
                reject(
                    "a { opacity: 1 }",
                    "a { opacity: 100% }",
                    expected("1", "100%"),
                    (1, 14, 1, 15),
                ),
                reject(
                    "a { opacity: 0 }",
                    "a { opacity: 0% }",
                    expected("0", "0%"),
                    (1, 14, 1, 15),
                ),
                reject(
                    "a { opacity: -0.5 }",
                    "a { opacity: -50% }",
                    expected("-0.5", "-50%"),
                    (1, 14, 1, 18),
                ),
            ],
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn nested_alpha_values_are_checked_at_any_depth() {
        Tester::new(
            AlphaValueNotation::NAME,
            json!("percentage"),
            [],
            [
                reject(
                    "a { opacity: var(--a, 0.5) }",
                    "a { opacity: var(--a, 50%) }",
                    expected("0.5", "50%"),
                    (1, 23, 1, 26),
                ),
                reject_warnings(
                    "a { opacity: calc(0.5 + 0.1) }",
                    "a { opacity: calc(50% + 10%) }",
                    vec![
                        (expected("0.5", "50%"), (1, 19, 1, 22)),
                        (expected("0.1", "10%"), (1, 25, 1, 28)),
                    ],
                ),
            ],
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn values_outside_the_rule_are_ignored() {
        Tester::new(
            AlphaValueNotation::NAME,
            json!("number"),
            [
                "a { color: red }",
                "a { width: 10% }",
                "a { opacity: 10px }",
                "a { width: calc(10% + 5px) }",
                "a { background: linear-gradient(to right, red 10%, blue 90%) }",
                "a { color: xrgb(0 0 0 / 50%) }",
                "a { color: rgb(0 0 0 / calc(50%)) }",
                "a { content: \"rgb(0 0 0 / 50%)\" }",
                "a { color: rgba(0, 0, 0, 50%, 1); }",
            ],
            [],
        )
        .with_fix(true)
        .test();
        Tester::new(
            AlphaValueNotation::NAME,
            json!("percentage"),
            [
                "a { opacity: 10px }",
                "a { color: xrgb(0 0 0 / 0.5) }",
                "a { color: rgba(0, 0, 0, 0.5, 1); }",
                "a { opacity: 1.foo; }",
                "a { opacity: 1.; }",
            ],
            [],
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn important_and_custom_properties() {
        Tester::new(
            AlphaValueNotation::NAME,
            json!("number"),
            [],
            [
                reject(
                    "a { opacity: 10% !important }",
                    "a { opacity: 0.1 !important }",
                    expected("10%", "0.1"),
                    (1, 14, 1, 17),
                ),
                reject(
                    "a { --x: rgb(0 0 0 / 50%) }",
                    "a { --x: rgb(0 0 0 / 0.5) }",
                    expected("50%", "0.5"),
                    (1, 22, 1, 25),
                ),
            ],
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn except_properties_matching() {
        // Case-sensitive match: `OPACITY` is an alpha property but is not
        // matched by `"opacity"`, so the primary mode applies.
        Tester::new(
            AlphaValueNotation::NAME,
            json!(["number", { "exceptProperties": ["opacity"] }]),
            ["a { opacity: 50% }"],
            [reject(
                "a { OPACITY: 50% }",
                "a { OPACITY: 0.5 }",
                expected("50%", "0.5"),
                (1, 14, 1, 17),
            )],
        )
        .with_fix(true)
        .test();
        // A single string is accepted in place of an array.
        Tester::new(
            AlphaValueNotation::NAME,
            json!(["number", { "exceptProperties": "opacity" }]),
            ["a { opacity: 50% }"],
            [reject(
                "a { opacity: 0.5 }",
                "a { opacity: 50% }",
                expected("0.5", "50%"),
                (1, 14, 1, 17),
            )],
        )
        .with_fix(true)
        .test();
        // Regex form.
        Tester::new(
            AlphaValueNotation::NAME,
            json!(["number", { "exceptProperties": ["/opacity/"] }]),
            ["a { opacity: 50% }", "a { fill-opacity: 50% }"],
            [
                reject(
                    "a { opacity: 0.5 }",
                    "a { opacity: 50% }",
                    expected("0.5", "50%"),
                    (1, 14, 1, 17),
                ),
                reject(
                    "a { fill-opacity: 0.5 }",
                    "a { fill-opacity: 50% }",
                    expected("0.5", "50%"),
                    (1, 19, 1, 22),
                ),
            ],
        )
        .with_fix(true)
        .test();
        // The inversion also applies to color functions of the matched property.
        Tester::new(
            AlphaValueNotation::NAME,
            json!(["number", { "exceptProperties": ["color"] }]),
            ["a { color: rgb(0 0 0 / 50%) }"],
            [reject(
                "a { color: rgb(0 0 0 / 0.5) }",
                "a { color: rgb(0 0 0 / 50%) }",
                expected("0.5", "50%"),
                (1, 24, 1, 27),
            )],
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_variables_and_interpolation() {
        Tester::new(
            AlphaValueNotation::NAME,
            json!("number"),
            [
                "a { opacity: $a }",
                "a { color: rgba(0, 0, 0, $a) }",
                "a { color: rgb(0 0 0 / #{$a}) }",
            ],
            [reject(
                "a { #{$prop}: rgb(0 0 0 / 50%); }",
                "a { #{$prop}: rgb(0 0 0 / 0.5); }",
                expected("50%", "0.5"),
                (1, 27, 1, 30),
            )],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    // ------------------------------------------------------------------
    // Helpers
    // ------------------------------------------------------------------

    #[test]
    fn js_number_formatting_matches_to_precision_3() {
        for (input, want) in [
            (0.0, "0"),
            (-0.0, "0"),
            (14.000_000_000_000_002, "14"),
            (0.3, "0.3"),
            (0.003, "0.003"),
            (12.34, "12.3"),
            // Exact tie: ECMAScript picks the larger `n`.
            (12.25, "12.3"),
            // Not a tie: the double is slightly below 12.35.
            (12.35, "12.3"),
            (999.5, "1000"),
            (0.9999, "1"),
            (123_456.0, "123000"),
            (0.000_001_234, "0.00000123"),
            (1.234e-7, "1.23e-7"),
            (1e-7, "1e-7"),
            (1e20, "100000000000000000000"),
            (1e21, "1e+21"),
            (1.5e21, "1.5e+21"),
            (-0.5, "-0.5"),
            (100.0, "100"),
            (10.5, "10.5"),
        ] {
            assert_eq!(format_js_number(input), want, "input {input:e}");
        }
        assert_eq!(format_js_number(f64::INFINITY), "Infinity");
        assert_eq!(format_js_number(f64::NEG_INFINITY), "-Infinity");
    }

    #[test]
    fn conversions_follow_the_stylelint_helpers() {
        assert_eq!(
            convert("0.14", AlphaMode::Percentage).as_deref(),
            Some("14%")
        );
        assert_eq!(convert(".5", AlphaMode::Percentage).as_deref(), Some("50%"));
        assert_eq!(
            convert("+.5", AlphaMode::Percentage).as_deref(),
            Some("50%")
        );
        assert_eq!(convert("1.", AlphaMode::Percentage).as_deref(), None);
        assert_eq!(
            convert("10.50%", AlphaMode::Number).as_deref(),
            Some("0.105")
        );
        assert_eq!(convert("0.3%", AlphaMode::Number).as_deref(), Some("0.003"));
        assert_eq!(convert("50", AlphaMode::Number).as_deref(), None);
        assert_eq!(convert("1.%", AlphaMode::Number).as_deref(), None);
    }

    #[test]
    fn alpha_function_prefilter_mirrors_the_stylelint_regex() {
        for (value, want) in [
            ("rgb(0 0 0)", true),
            ("RGBA(0, 0, 0, 1)", true),
            ("foo-hsl(0)", true),
            // No word boundary before the name, exactly like the regex.
            ("xcolor(1)", true),
            ("rg(1)", false),
            ("rgb", false),
            ("(", false),
            ("rgb (0)", false),
            ("calc(1 + 2)", false),
        ] {
            assert_eq!(contains_alpha_function(value), want, "{value}");
        }
    }

    #[test]
    fn primary_option_parsing() {
        let mode = |primary: serde_json::Value| {
            AlphaValueNotation::from_configuration(Some(&primary), None).map(|rule| rule.mode)
        };
        assert_eq!(mode(json!("number")), Some(AlphaMode::Number));
        assert_eq!(mode(json!("percentage")), Some(AlphaMode::Percentage));
        assert_eq!(mode(json!("invalid")), None);
        assert_eq!(mode(json!(true)), None);
        assert_eq!(mode(json!(null)), None);

        // A missing primary option disables the rule.
        assert!(AlphaValueNotation::from_configuration(None, None).is_none());

        let rule = AlphaValueNotation::from_configuration(
            Some(&json!("number")),
            Some(&json!({ "exceptProperties": ["opacity", "/^fill/"] })),
        )
        .expect("a valid configuration");
        assert_eq!(rule.except_properties.len(), 2);
    }
}
