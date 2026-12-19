//! Disallows unspaced `+` and `-` operators within CSS math functions (`function-calc-no-unspaced-operator`).
//!

//!
//! # Checked Constructs
//!
//! 1. **CSS math functions**: Checks binary `+` and `-` operations inside CSS
//!    math functions (`calc()`, `calc-size()`, `min()`, `max()`, `clamp()`,
//!    `sin()`, `cos()`, `tan()`, `asin()`, `acos()`, `atan()`, `atan2()`,
//!    `pow()`, `sqrt()`, `hypot()`, `log()`, `exp()`, `abs()`, `sign()`,
//!    `mod()`, `rem()`, `round()`) and nested parenthesized sub-expressions.
//! 2. **Missing or non-normalized whitespace**: Requires a single space (or a
//!    newline with optional indentation) on both sides of binary `+` and `-`
//!    operators, including when an operator is lexically attached to a
//!    dimension unit (`1px-2px`, `1px- 2px`), identifier (`g-+2`), or signed
//!    numeric literal (`1px +2px`, `2px+1px`).
//! 3. **Ignored constructs**: Ignores unary signs (`+1px`, `-1px`, `1px + -1px`),
//!    multiplicative operators (`*` and `/`), non-math functions (such as
//!    `var()`, `url()`, `rem-calc()`, or custom `--*()` functions), simple
//!    blocks with square or curly brackets (`[...]`, `{...}`), preprocessor
//!    variables (`$x`, `@x`), and SCSS interpolations (`#{...}`).

use std::{borrow::Cow, sync::LazyLock};

use oxc_css_parser::{Span, ast::Declaration};
use regex::Regex;

use crate::{
    context::LintContext,
    diagnostic::Fix,
    utils::{ValueToken, ValueTokenKind, is_math_function, is_only_whitespace, tokenize_value},
};

const NAME: &str = FunctionCalcNoUnspacedOperator::NAME;

crate::define_oxstyle_rule! {
    /// Requires whitespace around binary `+` and `-` operators in CSS math functions.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/function-calc-no-unspaced-operator>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `true`. This applies to functions such as
    /// `calc()` and `min()`. Unary signs and the `*` and `/` operators are not
    /// checked. Auto-fix inserts the missing space.
    ///
    /// ```css
    /// a { width: calc(100% -10px); } /* fixes to calc(100% - 10px) */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid declarations that browsers ignore. In `calc()`, `+` and `-`
    /// without surrounding whitespace are
    /// [parsed as signed numbers](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Values/calc-sum#description),
    /// which invalidates the whole declaration.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { top: calc(1px+2px); }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { top: calc(1px + 2px); }
    /// ```
    "function-calc-no-unspaced-operator", correctness,
    fix = fix,
    recommended = true,
    short_description = "Disallow an unspaced operator within calc functions";

    #[derive(Debug, Default, Clone)]
    pub struct FunctionCalcNoUnspacedOperator;
}

/// Formats the diagnostic message when a single space is required before `operator`.
#[inline]
#[must_use]
pub fn expected_before_message(operator: &str) -> String {
    format!("Expected single space before \"{operator}\" operator")
}

/// Formats the diagnostic message when a single space is required after `operator`.
#[inline]
#[must_use]
pub fn expected_after_message(operator: &str) -> String {
    format!("Expected single space after \"{operator}\" operator")
}

impl crate::rules::CssRule for FunctionCalcNoUnspacedOperator {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        Some(FunctionCalcNoUnspacedOperator)
    }
    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        self.check_declaration(decl, ctx);
    }
}

crate::impl_rule_runner!(FunctionCalcNoUnspacedOperator, run = [Declaration]);

impl FunctionCalcNoUnspacedOperator {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let span = Span {
            start: decl.colon_span.end,
            end: decl
                .important
                .as_ref()
                .map_or(decl.span.end, |imp| imp.span.start),
        };
        let value = ctx.slice(span);
        if !value.contains('(') || !value.contains(['+', '-']) {
            return;
        }

        let masked = mask_value(value, span, ctx);
        let mut tokens = tokenize_value(
            &masked,
            Span {
                start: 0,
                end: span.end - span.start,
            },
        )
        .into_iter()
        .peekable();

        let mut groups: Vec<Group> = Vec::new();
        let mut terms = Vec::new();

        while let Some(token) = tokens.next() {
            let mut start = span.start + token.span.start;
            let end = span.start + token.span.end;
            let in_math = groups.last().is_some_and(|group| group.math);
            let in_url = groups.last().is_some_and(|group| group.url);
            let function =
                (token.kind == ValueTokenKind::Function).then(|| token.raw.trim_end_matches('('));
            let close = match token.raw {
                "(" => Some(")"),
                "[" => Some("]"),
                "{" => Some("}"),
                "#" if tokens
                    .next_if(|next| next.raw == "{" && next.span.start == token.span.end)
                    .is_some() =>
                {
                    Some("}")
                }
                _ if function.is_some() => Some(")"),
                _ => None,
            };

            if let Some(close) = close {
                let function = if function == Some("-") {
                    if in_math {
                        terms.push(Term {
                            span: Span {
                                start,
                                end: start + 1,
                            },
                            kind: TermKind::Operator,
                        });
                    }
                    start += 1;
                    None
                } else {
                    function
                };
                let url = in_url || function.is_some_and(|name| name.eq_ignore_ascii_case("url"));
                let math = !url && function.map_or(close == ")" && in_math, is_math_function);
                groups.push(Group {
                    start,
                    first: terms.len(),
                    close,
                    math,
                    url,
                    operand: math || function.is_none_or(|name| name.eq_ignore_ascii_case("var")),
                });
            } else if matches!(token.raw, ")" | "]" | "}") {
                let Some(group) = groups.pop() else { continue };
                if group.close != token.raw {
                    break;
                }
                if group.math {
                    check_operations(&terms[group.first..], decl.span, ctx);
                }
                terms.truncate(group.first);
                if groups.last().is_some_and(|parent| parent.math) {
                    let kind = if group.operand {
                        TermKind::operand(false, false)
                    } else {
                        TermKind::Other
                    };
                    terms.push(Term {
                        span: Span {
                            start: group.start,
                            end,
                        },
                        kind,
                    });
                }
            } else if in_math {
                push_term(&mut terms, token, Span { start, end });
            }
        }
    }
}

/// Tracks a nested function or simple block (`(...)`, `[...]`, `{...}`, `#{...}`).
struct Group {
    start: u32,
    first: usize,
    close: &'static str,
    math: bool,
    url: bool,
    operand: bool,
}

/// A parsed component value or operator inside an active math context.
struct Term {
    span: Span,
    kind: TermKind,
}

/// Classification of a [`Term`] inside a math expression.
#[derive(Clone, Copy)]
enum TermKind {
    Operand { signed: bool, trailing_minus: bool },
    Operator,
    Boundary,
    Other,
}

impl TermKind {
    #[inline]
    const fn operand(signed: bool, trailing_minus: bool) -> Self {
        Self::Operand {
            signed,
            trailing_minus,
        }
    }
}

/// Masks comments with spaces and CSS escape sequences with underscores so that
/// escaped characters (and trailing escape whitespace such as `\23 `) are
/// tokenized as part of identifier/unit names while preserving byte offsets.
fn mask_value<'a>(value: &'a str, span: Span, ctx: &LintContext<'a>) -> Cow<'a, str> {
    static ESCAPE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\\(?:[0-9a-fA-F]{1,6}(?:\r\n|[ \t\r\n\x0c])?|[^\r\n\x0c])").unwrap()
    });

    let comments = ctx.comments_in_range(span.start, span.end);
    if comments.is_empty() && !value.contains('\\') {
        return Cow::Borrowed(value);
    }

    let mut masked = value.as_bytes().to_vec();
    for comment in comments {
        let range =
            (comment.span.start - span.start) as usize..(comment.span.end - span.start) as usize;
        masked[range].fill(b' ');
    }

    if value.contains('\\') {
        let mut comments = comments.iter().peekable();
        for escape in ESCAPE.find_iter(value) {
            let start = span.start + escape.start() as u32;
            while comments
                .next_if(|comment| comment.span.end <= start)
                .is_some()
            {}
            if comments
                .peek()
                .is_none_or(|comment| start < comment.span.start)
            {
                masked[escape.range()].fill(b'_');
            }
        }
    }

    Cow::Owned(String::from_utf8(masked).unwrap())
}

/// Converts a single [`ValueToken`] inside a math context into one or more [`Term`]s,
/// splitting dimension units that contain embedded subtraction (e.g. `1px-2px`).
fn push_term(terms: &mut Vec<Term>, token: ValueToken<'_>, mut span: Span) {
    static NEGATIVE_NUMBER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^-[0-9]+(?:[eE]-[0-9]+)?").unwrap());

    let raw = token.raw;
    let mut signed = raw.starts_with(['+', '-']);
    let kind = match (raw, token.kind) {
        ("+" | "-", _) => TermKind::Operator,
        ("," | ";" | "*" | "/", _) => TermKind::Boundary,
        (_, ValueTokenKind::Number | ValueTokenKind::Percentage) => {
            TermKind::operand(signed, false)
        }
        (_, ValueTokenKind::Dimension { num_len }) => {
            let mut unit = &raw[num_len..];
            while !unit.starts_with("--") {
                let Some(dash) = unit.find('-') else { break };
                let suffix = &unit[dash..];
                let Some(number) = NEGATIVE_NUMBER.find(suffix) else {
                    break;
                };
                let split = span.end - suffix.len() as u32;
                terms.push(Term {
                    span: Span {
                        start: span.start,
                        end: split,
                    },
                    kind: TermKind::operand(signed, false),
                });
                span.start = split;
                signed = true;
                unit = &suffix[number.end()..];
            }
            TermKind::operand(signed, unit.ends_with('-'))
        }
        (_, ValueTokenKind::Ident) if !raw.starts_with(['$', '@']) => {
            TermKind::operand(false, raw.ends_with('-'))
        }
        _ => TermKind::Other,
    };

    terms.push(Term { span, kind });
}

/// Walks consecutive operands within each boundary-delimited slice and checks
/// binary `+` and `-` operator spacing.
fn check_operations(terms: &[Term], node: Span, ctx: &mut LintContext<'_>) {
    for part in terms.split(|term| matches!(term.kind, TermKind::Boundary)) {
        let mut terms = part.iter();
        let Some(mut lhs) = terms.next() else {
            continue;
        };
        while let TermKind::Operand { trailing_minus, .. } = lhs.kind {
            let Some(next) = terms.next() else { break };
            let (rhs, op, before, after, sign) = match next.kind {
                TermKind::Operator => {
                    let Some(rhs) = terms.next() else { break };
                    if !matches!(rhs.kind, TermKind::Operand { .. }) {
                        break;
                    }
                    (rhs, next.span.start, lhs.span.end, rhs.span.start, false)
                }
                TermKind::Operand { .. } if trailing_minus => {
                    let op = lhs.span.end - 1;
                    (next, op, op, next.span.start, false)
                }
                TermKind::Operand { signed: true, .. } => {
                    let op = next.span.start;
                    (next, op, lhs.span.end, op + 1, true)
                }
                TermKind::Operand { .. } => {
                    lhs = next;
                    continue;
                }
                _ => break,
            };
            check_spacing(op, before, after, sign, node, ctx);
            lhs = rhs;
        }
    }
}

/// Validates and autofixes whitespace before and after the operator at byte offset `op`.
fn check_spacing(
    op: u32,
    before: u32,
    after: u32,
    sign: bool,
    node: Span,
    ctx: &mut LintContext<'_>,
) {
    let mut sides = [(before, op, op, true), (op + 1, after, op + 1, false)];
    if sign {
        sides.swap(0, 1);
    }

    let mut edits = Vec::new();
    for (start, end, insert, is_before) in sides {
        let mut has_space = false;
        let mut cursor = start;
        let comments = ctx
            .comments_in_range(start, end)
            .iter()
            .map(|comment| comment.span);
        for comment in comments.chain(std::iter::once(Span { start: end, end })) {
            let whitespace = ctx.slice_range(cursor, comment.start);
            if !is_only_whitespace(whitespace) {
                return;
            }
            if !whitespace.is_empty() {
                has_space = true;
                if whitespace != " " {
                    let (len, replacement) = match whitespace.find('\n') {
                        Some(i) => (i - usize::from(whitespace[..i].ends_with('\r')), ""),
                        None => (whitespace.len(), " "),
                    };
                    if len != 0 {
                        edits.push((
                            false,
                            is_before,
                            Span {
                                start: cursor,
                                end: cursor + len as u32,
                            },
                            replacement,
                        ));
                    }
                }
            }
            cursor = comment.end;
        }
        if !has_space {
            edits.push((
                true,
                is_before,
                Span {
                    start: insert,
                    end: insert,
                },
                " ",
            ));
        }
    }

    let span = Span {
        start: op,
        end: op + 1,
    };
    let operator = ctx.slice(span);
    edits.sort_by_key(|(missing, ..)| !missing);
    for (_, is_before, range, replacement) in edits {
        let message = if is_before {
            expected_before_message(operator)
        } else {
            expected_after_message(operator)
        };
        ctx.report_with_fix(
            NAME,
            span,
            message,
            Fix::single(range, replacement).with_node(node),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_suite() {
        let pass = vec![
            "a { padding: 0 /* calc(1px+2px) */ 0; }",
            "a { color: color(red s(-10%)); }",
            "a { color: color(red s( -10%)); }",
            "a { top: calc(1px + 2px); }",
            "a { top: cAlC(1px + 2px); }",
            "a { top: CALC(1px + 2px); }",
            "a { top: calc(1px - 2px); }",
            "a { top: calc(1px * 2); }",
            "a { top: calc(1px*2); }",
            "a { top: calc(1px *2); }",
            "a { top: calc(1px* 2); }",
            "a { top: calc(1px / 2); }",
            "a { top: calc(1px/2); }",
            "a { top: calc(1px /2); }",
            "a { top: calc(1px/ 2); }",
            "a { top: calc(1px * -0.2); }",
            "a { top: calc(1px * -.2); }",
            "a { top: calc(1px * (-.2)); }",
            "a { top: calc(1px * (-0.2)); }",
            "a { top: calc(calc(1em * 2) / 3); }",
            "a { top: calc(1px*2*3); }",
            "a { top: calc(8px/2/2); }",
            "a { padding: calc(1px + 2px) calc(1px + 2px); }",
            "a { padding: calc(1px - 2px) calc(1px - 2px); }",
            "a { padding: calc(1px * 2) calc(1px * 2); }",
            "a { padding: calc(1px / 2) calc(1px / 2); }",
            "a { padding: calc(calc(1em * 2) / 3) calc(calc(1em * 2) / 3); }",
            "a { top: calc(+1px); }",
            "a { top: calc(1px + -1px); }",
            "a { top: calc(-1px * -1); }",
            "a { top: calc(    +1px); }",
            "a { top: calc(\t+1px); }",
            "a { top: calc(100% - --my-custom-function(1rem)); }",
            "a { top: calc(-$x - 2rem); }",
            "a { top: calc(-@x - 2rem); }",
            "a { top: calc(@x-y * 2); }",
            "a { top: calc(-@x-y * 2); }",
            "a { top: calc(100% * @x-y); }",
            "a { top: calc($x-y-z - 2rem); }",
            "a { top: calc(2rem + @fh+dsf-as); }",
            "a { top: calc(100% - #{$foo}); }",
            "a { top: calc(#{$foo-bar} * 5); }",
            "a { top: calc(-#{$foo-bar} * 5); }",
            "a { top: calc(100% * #{$foo-bar}); }",
            "a { top: calc(100% - #{map-get($container-max-widths, xl)}); }",
            "a { top: rem-calc(10px+ 10px); }",
            "a { padding: rem-calc(10px+ 10px) rem-calc(10px+ 10px); }",
            "a { margin-top: calc(var(--some-variable) +\n  var(--some-other-variable)); }",
            "a { margin-top: calc(var(--some-variable) +\r\n  var(--some-other-variable)); }",
            "a { margin-top: calc(var(--some-variable) +\n\tvar(--some-other-variable)); }",
            "a { margin-top: calc(var(--some-variable) +\r\n\tvar(--some-other-variable)); }",
            "a { margin-top: calc(var(--some-variable)\n  + var(--some-other-variable)); }",
            "a { margin-top: calc(var(--some-variable)\r\n  + var(--some-other-variable)); }",
            "a { margin-top: calc(var(--some-variable)\n\t+ var(--some-other-variable)); }",
            "a { margin-top: calc(var(--some-variable)\r\n\t+ var(--some-other-variable)); }",
            "a { padding: 10px calc(calc(1px + 2px)* 3px); }",
            "a { padding: 10px calc(calc(1px* 2px) + 3px); }",
            "a { padding: 10px calc(1px /2); }",
            "a { padding: 10px calc(1px/ 2); }",
            "a { padding: 10px calc(1px *2); }",
            "a { padding: 10px calc(1px* 2); }",
            "a { top: calc(calc(1px + 2px)* 3px); }",
            "a { top: calc(calc(1px* 2px) + 3px); }",
            "a { top: calc(10px*var(--foo)); }",
            "a { top: calc(10px/var(--foo)); }",
            "a { padding: calc(); }",
            "a { padding: calc(1px --2px); }",
            "a { padding: calc(1px + 2px-); }",
            "a { padding: calc(1px + 2- ); }",
            "a { padding: 10px calc([10px+5px]); }",
            "a { padding: 10px calc({10px+5px}); }",
            "a { top: calc(5--6px-7px); }",
            "a { top: calc(10px*var(--foo, 10px 20px)); }",
            "a { top: calc(10px*var(--foo, 10px+20px)); }",
        ];

        let fail = vec![
            reject_warnings(
                "a { top: calc(2px+1px); }",
                "a { top: calc(2px + 1px); }",
                vec![
                    (expected_after_message("+"), (1, 18, 1, 19)),
                    (expected_before_message("+"), (1, 18, 1, 19)),
                ],
            )
            .with_edit_info(0, (17, 18, "+ ")),
            reject_warnings(
                "a { top: calc(1px*2px+3px); }",
                "a { top: calc(1px*2px + 3px); }",
                vec![
                    (expected_after_message("+"), (1, 22, 1, 23)),
                    (expected_before_message("+"), (1, 22, 1, 23)),
                ],
            )
            .with_edit_info(0, (21, 22, "+ ")),
            reject_warnings(
                "a { top: calc(1px/2-3px); }",
                "a { top: calc(1px/2 - 3px); }",
                vec![
                    (expected_after_message("-"), (1, 20, 1, 21)),
                    (expected_before_message("-"), (1, 20, 1, 21)),
                ],
            )
            .with_edit_info(0, (19, 20, "- ")),
            reject_warnings(
                "a { top: calc(1px + 2px*3px+4px); }",
                "a { top: calc(1px + 2px*3px + 4px); }",
                vec![
                    (expected_after_message("+"), (1, 28, 1, 29)),
                    (expected_before_message("+"), (1, 28, 1, 29)),
                ],
            )
            .with_edit_info(0, (27, 28, "+ ")),
            reject_warnings(
                "a { top: calc-size(any, 2px+1px); }",
                "a { top: calc-size(any, 2px + 1px); }",
                vec![
                    (expected_after_message("+"), (1, 28, 1, 29)),
                    (expected_before_message("+"), (1, 28, 1, 29)),
                ],
            )
            .with_edit_info(0, (27, 28, "+ ")),
            reject_warnings(
                "a { transform: rotate(acos(2+1)); }",
                "a { transform: rotate(acos(2 + 1)); }",
                vec![
                    (expected_after_message("+"), (1, 29, 1, 30)),
                    (expected_before_message("+"), (1, 29, 1, 30)),
                ],
            )
            .with_edit_info(0, (28, 29, "+ ")),
            reject_warnings(
                "a { scale: rem(10+2, 1.7); }",
                "a { scale: rem(10 + 2, 1.7); }",
                vec![
                    (expected_after_message("+"), (1, 18, 1, 19)),
                    (expected_before_message("+"), (1, 18, 1, 19)),
                ],
            )
            .with_edit_info(0, (17, 18, "+ ")),
            reject_warnings(
                "a { rotate: rem(10turn, 2turn+1turn); }",
                "a { rotate: rem(10turn, 2turn + 1turn); }",
                vec![
                    (expected_after_message("+"), (1, 30, 1, 31)),
                    (expected_before_message("+"), (1, 30, 1, 31)),
                ],
            )
            .with_edit_info(0, (29, 30, "+ ")),
            reject(
                "a { top: calc(1px +\t-1px); }",
                "a { top: calc(1px + -1px); }",
                expected_after_message("+"),
                (1, 19, 1, 20),
            )
            .with_edit_info(0, (19, 20, " ")),
            reject(
                "a { top: calc(1px +  -1px); }",
                "a { top: calc(1px + -1px); }",
                expected_after_message("+"),
                (1, 19, 1, 20),
            )
            .with_edit_info(0, (20, 21, "")),
            reject(
                "a { top: calc(1px+ 2px); }",
                "a { top: calc(1px + 2px); }",
                expected_before_message("+"),
                (1, 18, 1, 19),
            )
            .with_edit_info(0, (16, 17, "x ")),
            reject(
                "a { top: cAlC(1px+ 2px); }",
                "a { top: cAlC(1px + 2px); }",
                expected_before_message("+"),
                (1, 18, 1, 19),
            )
            .with_edit_info(0, (16, 17, "x ")),
            reject(
                "a { top: CALC(1px+ 2px); }",
                "a { top: CALC(1px + 2px); }",
                expected_before_message("+"),
                (1, 18, 1, 19),
            )
            .with_edit_info(0, (16, 17, "x ")),
            reject(
                "a { top: calc(1px  + 2px); }",
                "a { top: calc(1px + 2px); }",
                expected_before_message("+"),
                (1, 20, 1, 21),
            )
            .with_edit_info(0, (18, 19, "")),
            reject(
                "a { top: calc(1px\t+ 2px); }",
                "a { top: calc(1px + 2px); }",
                expected_before_message("+"),
                (1, 19, 1, 20),
            )
            .with_edit_info(0, (17, 18, " ")),
            reject(
                "a { top: calc(1px +  2px); }",
                "a { top: calc(1px + 2px); }",
                expected_after_message("+"),
                (1, 19, 1, 20),
            )
            .with_edit_info(0, (20, 21, "")),
            reject(
                "a { top: calc(1px +\t2px); }",
                "a { top: calc(1px + 2px); }",
                expected_after_message("+"),
                (1, 19, 1, 20),
            )
            .with_edit_info(0, (19, 20, " ")),
            reject(
                "a { top: calc(1px- 2px); }",
                "a { top: calc(1px - 2px); }",
                expected_before_message("-"),
                (1, 18, 1, 19),
            )
            .with_edit_info(0, (16, 17, "x ")),
            reject(
                "a { top: calc(1px +2px); }",
                "a { top: calc(1px + 2px); }",
                expected_after_message("+"),
                (1, 19, 1, 20),
            )
            .with_edit_info(0, (18, 19, "+ ")),
            reject(
                "a { top: calc(1px -2px); }",
                "a { top: calc(1px - 2px); }",
                expected_after_message("-"),
                (1, 19, 1, 20),
            )
            .with_edit_info(0, (18, 19, "- ")),
            reject(
                "a { padding: 10px calc(1px +\t-1px); }",
                "a { padding: 10px calc(1px + -1px); }",
                expected_after_message("+"),
                (1, 28, 1, 29),
            )
            .with_edit_info(0, (28, 29, " ")),
            reject(
                "a { padding: 10px calc(1px +  -1px); }",
                "a { padding: 10px calc(1px + -1px); }",
                expected_after_message("+"),
                (1, 28, 1, 29),
            )
            .with_edit_info(0, (29, 30, "")),
            reject(
                "a { padding: 10px calc(1px+ 2px); }",
                "a { padding: 10px calc(1px + 2px); }",
                expected_before_message("+"),
                (1, 27, 1, 28),
            )
            .with_edit_info(0, (25, 26, "x ")),
            reject(
                "a { padding: 10px calc(1px  + 2px); }",
                "a { padding: 10px calc(1px + 2px); }",
                expected_before_message("+"),
                (1, 29, 1, 30),
            )
            .with_edit_info(0, (27, 28, "")),
            reject(
                "a { padding: 10px calc(1px\t+ 2px); }",
                "a { padding: 10px calc(1px + 2px); }",
                expected_before_message("+"),
                (1, 28, 1, 29),
            )
            .with_edit_info(0, (26, 27, " ")),
            reject(
                "a { padding: 10px calc(1px +  2px); }",
                "a { padding: 10px calc(1px + 2px); }",
                expected_after_message("+"),
                (1, 28, 1, 29),
            )
            .with_edit_info(0, (29, 30, "")),
            reject(
                "a { padding: 10px calc(1px +\t2px); }",
                "a { padding: 10px calc(1px + 2px); }",
                expected_after_message("+"),
                (1, 28, 1, 29),
            )
            .with_edit_info(0, (28, 29, " ")),
            reject(
                "a { padding: 10px calc(1px- 2px); }",
                "a { padding: 10px calc(1px - 2px); }",
                expected_before_message("-"),
                (1, 27, 1, 28),
            )
            .with_edit_info(0, (25, 26, "x ")),
            reject(
                "a { padding: 10px calc(1px +2px); }",
                "a { padding: 10px calc(1px + 2px); }",
                expected_after_message("+"),
                (1, 28, 1, 29),
            )
            .with_edit_info(0, (27, 28, "+ ")),
            reject(
                "a { padding: 10px calc(1px -2px); }",
                "a { padding: 10px calc(1px - 2px); }",
                expected_after_message("-"),
                (1, 28, 1, 29),
            )
            .with_edit_info(0, (27, 28, "- ")),
            reject(
                "a { padding: calc(1rem\t + 1em); }",
                "a { padding: calc(1rem + 1em); }",
                expected_before_message("+"),
                (1, 25, 1, 26),
            )
            .with_edit_info(0, (22, 23, "")),
            reject(
                "a { padding: calc(1rem  \t+ 1em); }",
                "a { padding: calc(1rem + 1em); }",
                expected_before_message("+"),
                (1, 26, 1, 27),
            )
            .with_edit_info(0, (23, 25, "")),
            reject(
                "a { padding: calc(1rem\t\x0c\r\t+ 1em); }",
                "a { padding: calc(1rem + 1em); }",
                expected_before_message("+"),
                (1, 27, 1, 28),
            )
            .with_edit_info(0, (22, 26, " ")),
            reject(
                "a { padding: calc(1rem +  \t1em); }",
                "a { padding: calc(1rem + 1em); }",
                expected_after_message("+"),
                (1, 24, 1, 25),
            )
            .with_edit_info(0, (25, 27, "")),
            reject(
                "a { padding: calc(1rem +\t \t1em); }",
                "a { padding: calc(1rem + 1em); }",
                expected_after_message("+"),
                (1, 24, 1, 25),
            )
            .with_edit_info(0, (24, 27, " ")),
            reject(
                "a { padding: calc(1rem +\t\r\x0c\t1em); }",
                "a { padding: calc(1rem + 1em); }",
                expected_after_message("+"),
                (1, 24, 1, 25),
            )
            .with_edit_info(0, (24, 28, " ")),
            reject(
                "a { padding: calc(1rem +\t \t\x0c\n\x0c\t1em); }",
                "a { padding: calc(1rem +\n\x0c\t1em); }",
                expected_after_message("+"),
                (1, 24, 1, 25),
            )
            .with_edit_info(0, (24, 28, "")),
            reject(
                "a { padding: calc(1rem +  \t\r\n  1em); }",
                "a { padding: calc(1rem +\r\n  1em); }",
                expected_after_message("+"),
                (1, 24, 1, 25),
            )
            .with_edit_info(0, (24, 27, "")),
            reject(
                "a { padding: calc(1px +-2px); }",
                "a { padding: calc(1px + -2px); }",
                expected_after_message("+"),
                (1, 23, 1, 24),
            )
            .with_edit_info(0, (22, 23, "+ ")),
            reject_warnings(
                "a { padding: calc(1px+2px+3px); }",
                "a { padding: calc(1px + 2px + 3px); }",
                vec![
                    (expected_after_message("+"), (1, 22, 1, 23)),
                    (expected_before_message("+"), (1, 22, 1, 23)),
                    (expected_after_message("+"), (1, 26, 1, 27)),
                    (expected_before_message("+"), (1, 26, 1, 27)),
                ],
            )
            .with_edit_info(0, (21, 22, "+ ")),
            reject_warnings(
                "a { padding: calc(1px+2px-3px); }",
                "a { padding: calc(1px + 2px - 3px); }",
                vec![
                    (expected_after_message("+"), (1, 22, 1, 23)),
                    (expected_before_message("+"), (1, 22, 1, 23)),
                    (expected_after_message("-"), (1, 26, 1, 27)),
                    (expected_before_message("-"), (1, 26, 1, 27)),
                ],
            )
            .with_edit_info(0, (21, 22, "+ ")),
            reject_warnings(
                "a { padding: calc(1px+2px-3px-4px); }",
                "a { padding: calc(1px + 2px - 3px - 4px); }",
                vec![
                    (expected_after_message("+"), (1, 22, 1, 23)),
                    (expected_before_message("+"), (1, 22, 1, 23)),
                    (expected_after_message("-"), (1, 26, 1, 27)),
                    (expected_before_message("-"), (1, 26, 1, 27)),
                    (expected_after_message("-"), (1, 30, 1, 31)),
                    (expected_before_message("-"), (1, 30, 1, 31)),
                ],
            )
            .with_edit_info(0, (21, 22, "+ ")),
            reject(
                "a { top: calc((1px+ 1px)); }",
                "a { top: calc((1px + 1px)); }",
                expected_before_message("+"),
                (1, 19, 1, 20),
            )
            .with_edit_info(0, (17, 18, "x ")),
            reject(
                "a { top: calc(calc(1px+ 1px)); }",
                "a { top: calc(calc(1px + 1px)); }",
                expected_before_message("+"),
                (1, 23, 1, 24),
            )
            .with_edit_info(0, (21, 22, "x ")),
            reject(
                "a { top: calc(((1px+ 1px))); }",
                "a { top: calc(((1px + 1px))); }",
                expected_before_message("+"),
                (1, 20, 1, 21),
            )
            .with_edit_info(0, (18, 19, "x ")),
            reject_warnings(
                "a { font-size: clamp(1rem, 2.5vw, 1rem+1rem); }",
                "a { font-size: clamp(1rem, 2.5vw, 1rem + 1rem); }",
                vec![
                    (expected_after_message("+"), (1, 39, 1, 40)),
                    (expected_before_message("+"), (1, 39, 1, 40)),
                ],
            )
            .with_edit_info(0, (38, 39, "+ ")),
            reject_warnings(
                "a { top: clamp(1px +2px, 3px-4px, none); }",
                "a { top: clamp(1px + 2px, 3px - 4px, none); }",
                vec![
                    (expected_after_message("+"), (1, 20, 1, 21)),
                    (expected_after_message("-"), (1, 29, 1, 30)),
                    (expected_before_message("-"), (1, 29, 1, 30)),
                ],
            )
            .with_edit_info(0, (19, 20, "+ ")),
            reject_warnings(
                "a { width: min(25vw+25vw); }",
                "a { width: min(25vw + 25vw); }",
                vec![
                    (expected_after_message("+"), (1, 20, 1, 21)),
                    (expected_before_message("+"), (1, 20, 1, 21)),
                ],
            )
            .with_edit_info(0, (19, 20, "+ ")),
            reject_warnings(
                "a { padding: calc(1px+ 2px) calc(3px+ 4px); }",
                "a { padding: calc(1px + 2px) calc(3px + 4px); }",
                vec![
                    (expected_before_message("+"), (1, 22, 1, 23)),
                    (expected_before_message("+"), (1, 37, 1, 38)),
                ],
            )
            .with_edit_info(0, (20, 21, "x ")),
            reject_warnings(
                "a { top: rgb(from red calc(r+1) calc(g-+2) calc(clamp(10px+2px, g+2, none))); }",
                "a { top: rgb(from red calc(r + 1) calc(g - +2) calc(clamp(10px + 2px, g + 2, none))); }",
                vec![
                    (expected_after_message("+"), (1, 29, 1, 30)),
                    (expected_before_message("+"), (1, 29, 1, 30)),
                    (expected_before_message("-"), (1, 39, 1, 40)),
                    (expected_after_message("-"), (1, 39, 1, 40)),
                    (expected_after_message("+"), (1, 59, 1, 60)),
                    (expected_before_message("+"), (1, 59, 1, 60)),
                    (expected_after_message("+"), (1, 66, 1, 67)),
                    (expected_before_message("+"), (1, 66, 1, 67)),
                ],
            )
            .with_edit_info(0, (28, 29, "+ ")),
            reject_warnings(
                r"a { padding: calc(1\23 - 2px) calc(1\23 a- 2px) calc(1\23 g- 2px); }",
                r"a { padding: calc(1\23  - 2px) calc(1\23 a - 2px) calc(1\23 g - 2px); }",
                vec![
                    (expected_before_message("-"), (1, 24, 1, 25)),
                    (expected_before_message("-"), (1, 42, 1, 43)),
                    (expected_before_message("-"), (1, 60, 1, 61)),
                ],
            )
            .with_edit_info(0, (22, 23, "  ")),
        ];

        Tester::new(NAME, json!(true), &pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_suite() {
        let pass = vec![
            "a { top: calc(100%*#{$foo}); }",
            "a { top: calc(100% *#{$foo}); }",
            "a { top: calc(100%* #{$foo}); }",
            "a { top: calc(100% * #{$foo}); }",
            "a { top: calc(100%/#{$foo}); }",
            "a { top: calc(100% /#{$foo}); }",
            "a { top: calc(100%/ #{$foo}); }",
            "a { top: calc(100% / #{$foo}); }",
        ];
        let fail = vec![
            reject(
                "a { top: calc(100%- #{$foo}); }",
                "a { top: calc(100% - #{$foo}); }",
                expected_before_message("-"),
                (1, 19, 1, 20),
            ),
            reject(
                "a { top: calc(100% -#{$foo}); }",
                "a { top: calc(100% - #{$foo}); }",
                expected_after_message("-"),
                (1, 20, 1, 21),
            ),
        ];

        Tester::new(NAME, json!(true), &pass, &fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .test();
    }

    #[test]
    fn checks_binary_addition_without_changing_signs_or_nested_non_math() {
        Tester::new(
            NAME,
            json!(true),
            [
                "a { x: calc(1e-3px + -2px*-.5); }",
                "a { x: calc(var(--x, 1px+2px) + [3px+4px]); }",
                "a { x: rem-calc(1px+2px); content: 'calc(2px+3px)'; }",
                "a { background: url(calc(1px+2px)); }",
                "a { width: calc(1px /* comment */ + 2px); }",
            ],
            [
                reject_warnings(
                    "a { x: min(2px-3px, -1px); }",
                    "a { x: min(2px - 3px, -1px); }",
                    vec![
                        (expected_after_message("-"), (1, 15, 1, 16)),
                        (expected_before_message("-"), (1, 15, 1, 16)),
                    ],
                ),
                reject(
                    "a { x: calc(1px + \t\r\n  -2px); }",
                    "a { x: calc(1px +\r\n  -2px); }",
                    expected_after_message("+"),
                    (1, 17, 1, 18),
                ),
                reject(
                    r"a { x: calc(1\23 - 2px); }",
                    r"a { x: calc(1\23  - 2px); }",
                    expected_before_message("-"),
                    (1, 18, 1, 19),
                ),
                reject(
                    "a { width: calc(1px/* comment */+ 2px) !important; }",
                    "a { width: calc(1px/* comment */ + 2px) !important; }",
                    expected_before_message("+"),
                    (1, 33, 1, 34),
                ),
                reject(
                    "a { width: calc(-(1px+ 2px)); }",
                    "a { width: calc(-(1px + 2px)); }",
                    expected_before_message("+"),
                    (1, 22, 1, 23),
                ),
            ],
        )
        .with_fix(true)
        .test();
    }
}
