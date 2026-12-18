//! Enforces physical or flow-relative layout properties (`property-layout-mappings`).
//!
//! # Checked Constructs
//!
//! 1. **Standard CSS declarations**:
//!    - In `"physical"` mode, disallows flow-relative properties (e.g.
//!      `margin-inline-start`, `inline-size`, `border-start-start-radius`).
//!    - In `"flow-relative"` mode, disallows physical properties (e.g.
//!      `margin-left`, `width`, `border-top-left-radius`) as well as multi-value
//!      physical shorthands (`margin: 0 1px`, `overflow: hidden auto`).
//! 2. **`@page` exclusions**: Declarations inside `@page` (and nested margin
//!    at-rules like `@top-left`) are skipped except for property references inside
//!    `transition`, `transition-property`, and `will-change`.
//! 3. **Property-accepting declarations**: Inspects property names referenced in
//!    `transition`, `transition-property`, and `will-change` values (including
//!    inside `var()` fallbacks).
//! 4. **Directionality-aware autofix**: When `languageOptions.directionality`
//!    (`block` and `inline`) is configured, reports `Expected "..." to be "..."`
//!    and provides
//!    autofixes for both single properties and multi-value shorthands (unless a
//!    shorthand contains `var()`).

use crate::{
    context::LintContext,
    diagnostic::Fix,
    lint::{
        semantic::{AstKind, AstNode},
        standard::nearest_container_ancestor,
    },
    utils::{
        FLOW_RELATIVE_PROPERTIES, OptionMatcher, ValueTokenKind, decl_value_span, ident_name,
        is_custom_property, options_matches, parse_option_matchers,
        physical_shorthand_to_flow_relative_by_axis, physical_to_flow_relative_property,
        tokenize_value,
    },
};
use oxc_css_parser::{Span, ast::Declaration};

/// Writing-mode axis flow direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DirectionFlow {
    /// Block or inline flow from top to bottom.
    TopToBottom,
    /// Block or inline flow from bottom to top.
    BottomToTop,
    /// Block or inline flow from left to right.
    LeftToRight,
    /// Block or inline flow from right to left.
    RightToLeft,
}

/// Physical box side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PhysicalSide {
    Top,
    Bottom,
    Left,
    Right,
}

impl DirectionFlow {
    /// Parses a directionality string from configuration.
    #[inline]
    fn from_str(s: &str) -> Option<Self> {
        match s {
            "top-to-bottom" => Some(Self::TopToBottom),
            "bottom-to-top" => Some(Self::BottomToTop),
            "left-to-right" => Some(Self::LeftToRight),
            "right-to-left" => Some(Self::RightToLeft),
            _ => None,
        }
    }

    /// Maps a flow direction to its `(start, end)` physical sides (`directionFlowToSides`).
    #[inline]
    const fn to_sides(self) -> (PhysicalSide, PhysicalSide) {
        match self {
            Self::TopToBottom => (PhysicalSide::Top, PhysicalSide::Bottom),
            Self::BottomToTop => (PhysicalSide::Bottom, PhysicalSide::Top),
            Self::LeftToRight => (PhysicalSide::Left, PhysicalSide::Right),
            Self::RightToLeft => (PhysicalSide::Right, PhysicalSide::Left),
        }
    }
}

crate::define_oxstyle_rule! {
    /// Enforce physical or flow-relative layout properties.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/property-layout-mappings>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `"physical"` or `"flow-relative"` to allow
    /// that mapping. `ignoreProperties` accepts exact names or slash-delimited
    /// regexes. The check includes property references in `transition`,
    /// `transition-property`, and `will-change`. Outside those references, it
    /// skips declarations inside `@page`. Flow-relative mode also reports
    /// supported multi-value physical shorthands. With a
    /// `languageOptions.directionality` it fixes them to the mapped
    /// flow-relative properties (a shorthand containing `var()` is only
    /// reported); without one it only reports them.
    ///
    /// With `"flow-relative"`, use `margin-inline-start` instead of `margin-left`
    /// when targeting the start side of the inline axis:
    ///
    /// ```css
    /// .card { margin-inline-start: 1rem; }
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. Physical properties like `margin-left` are tied
    /// to the screen, while flow-relative properties like `margin-inline-start` follow the
    /// writing mode.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { margin-left: 0; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { margin-inline-start: 0; }
    /// ```
    "property-layout-mappings", restriction;
    #[derive(Debug, Clone)]
    pub struct PropertyLayoutMappings {
        /// `true` when `"physical"` is configured; `false` when `"flow-relative"` is configured.
        physical: bool,
        /// Matcher patterns for `ignoreProperties`.
        ignore: Vec<OptionMatcher>,
    }
}

/// Formats the diagnostic message when a property of the disallowed layout type is encountered.
#[inline]
#[must_use]
pub fn rejected_message(kind: &str, property: &str) -> String {
    format!("Disallowed {kind} property \"{property}\"")
}

/// Formats the diagnostic message when directionality is configured and a replacement is known.
#[inline]
#[must_use]
pub fn expected_message(actual: &str, expected: &str, also_expected: Option<&str>) -> String {
    match also_expected {
        Some(also) => format!("Expected \"{actual}\" to be \"{expected}\" and \"{also}\""),
        None => format!("Expected \"{actual}\" to be \"{expected}\""),
    }
}

impl PropertyLayoutMappings {
    /// Creates a new rule instance from the primary and secondary configuration options.
    #[must_use]
    pub fn from_config(
        p: &serde_json::Value,
        s: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Option<Self> {
        let physical = match p.as_str()? {
            "physical" => true,
            "flow-relative" => false,
            _ => return None,
        };
        Some(Self {
            physical,
            ignore: parse_option_matchers(s, "ignoreProperties"),
        })
    }

    /// Reports a disallowed property diagnostic without autofix.
    fn report_rejected(&self, ctx: &mut LintContext<'_>, span: Span, prop: &str) {
        let kind = if self.physical {
            "flow-relative"
        } else {
            "physical"
        };
        ctx.report(Self::NAME, span, rejected_message(kind, prop));
    }

    /// Checks property names referenced inside `transition`, `transition-property`, and `will-change`.
    fn check_references(&self, decl: &Declaration<'_>, ctx: &mut LintContext<'_>) {
        let Some(val_span) = decl_value_span(ctx.source, decl) else {
            return;
        };
        let tokens = tokenize_value(ctx.source, val_span);
        let flow = resolve_directionality(ctx);
        for tok in &tokens {
            if !matches!(tok.kind, ValueTokenKind::Ident) {
                continue;
            }
            let raw = tok.raw;
            if options_matches(&self.ignore, raw) {
                continue;
            }
            let lower = raw.to_ascii_lowercase();
            if self.physical {
                if FLOW_RELATIVE_PROPERTIES.contains(&lower.as_str()) {
                    self.report_rejected(ctx, tok.span, raw);
                }
            } else if physical_to_flow_relative_property(&lower).is_some() {
                if let Some((block, inline)) = flow {
                    if let Some(expected_prop) = directional_property(&lower, block, inline) {
                        ctx.report_with_fix(
                            Self::NAME,
                            tok.span,
                            expected_message(raw, &expected_prop, None),
                            Fix::single(tok.span, expected_prop).with_node(decl.span),
                        );
                    }
                } else {
                    self.report_rejected(ctx, tok.span, raw);
                }
            }
        }
    }

    /// Checks multi-value physical shorthand declarations in `"flow-relative"` mode.
    fn check_physical_shorthand(
        &self,
        decl: &Declaration<'_>,
        node: &AstNode<'_>,
        prop: &str,
        block_prop: &str,
        inline_prop: &str,
        is_axis_shorthand: bool,
        ctx: &mut LintContext<'_>,
    ) {
        let Some(val_span) = decl_value_span(ctx.source, decl) else {
            return;
        };
        let raw_val = ctx.slice(val_span);
        if !raw_val.chars().any(char::is_whitespace) {
            return;
        }
        if is_in_page_at_rule(ctx, node) {
            return;
        }
        let nodes = extract_component_nodes(ctx.source, val_span);
        let max_len = if is_axis_shorthand { 2 } else { 4 };
        if !(2..=max_len).contains(&nodes.len()) {
            return;
        }
        let name_span = decl.name.span();
        let Some((block_flow, inline_flow)) = resolve_directionality(ctx) else {
            self.report_rejected(ctx, name_span, prop);
            return;
        };

        let fix = if nodes.iter().any(|n| n.is_var) {
            None
        } else {
            let sides = ValueBySide::from_nodes(&nodes, is_axis_shorthand);
            let block_val = sides.axis_value(block_flow);
            let inline_val = sides.axis_value(inline_flow);
            let between = &ctx.source[name_span.end as usize..val_span.start as usize];
            let after_val = &ctx.source[val_span.end as usize..decl.span.end as usize];
            let before_decl = leading_trivia_before_decl(ctx.source, decl.span.start as usize);
            let replacement = format!(
                "{block_prop}{between}{block_val}{after_val};{before_decl}{inline_prop}{between}{inline_val}{after_val}"
            );
            Some(Fix::single(decl.span, replacement).with_node(parent_span(ctx, node, decl)))
        };

        ctx.report_with_fix(
            Self::NAME,
            name_span,
            expected_message(prop, block_prop, Some(inline_prop)),
            fix,
        );
    }
}

impl crate::rules::CssRule for PropertyLayoutMappings {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        PropertyLayoutMappings::from_config(primary, secondary_map)
    }

    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        self.check_declaration(decl, node, ctx);
    }
}

crate::impl_rule_runner!(PropertyLayoutMappings, run = [Declaration]);

impl PropertyLayoutMappings {
    fn check_declaration<'a>(
        &self,
        decl: &'a Declaration<'a>,
        node: &AstNode<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        if !ctx.is_standard_declaration(decl) || options_matches(&self.ignore, prop) {
            return;
        }
        let lower = prop.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "transition" | "transition-property" | "will-change"
        ) {
            self.check_references(decl, ctx);
            return;
        }
        if is_custom_property(prop) {
            return;
        }

        let name_span = decl.name.span();
        if self.physical {
            if !FLOW_RELATIVE_PROPERTIES.contains(&lower.as_str()) || is_in_page_at_rule(ctx, node)
            {
                return;
            }
            self.report_rejected(ctx, name_span, prop);
        } else {
            if let Some((block_prop, inline_prop, is_axis_shorthand)) =
                physical_shorthand_to_flow_relative_by_axis(&lower)
            {
                self.check_physical_shorthand(
                    decl,
                    node,
                    prop,
                    block_prop,
                    inline_prop,
                    is_axis_shorthand,
                    ctx,
                );
                return;
            }
            if physical_to_flow_relative_property(&lower).is_none() || is_in_page_at_rule(ctx, node)
            {
                return;
            }
            let Some((block_flow, inline_flow)) = resolve_directionality(ctx) else {
                self.report_rejected(ctx, name_span, prop);
                return;
            };
            let Some(expected_prop) = directional_property(&lower, block_flow, inline_flow) else {
                return;
            };
            ctx.report_with_fix(
                Self::NAME,
                name_span,
                expected_message(prop, &expected_prop, None),
                Fix::single(name_span, expected_prop).with_node(decl.span),
            );
        }
    }
}

/// Checks whether the current declaration is inside an `@page` at-rule.
fn is_in_page_at_rule(ctx: &LintContext<'_>, node: &AstNode<'_>) -> bool {
    ctx.nodes().ancestors(node.id()).any(|ancestor| {
        matches!(
            ancestor.kind(),
            AstKind::AtRule(at) if at.name.name.eq_ignore_ascii_case("page")
        )
    })
}

/// Reads `languageOptions.directionality`; both `block` and `inline` are required.
///
/// Stylelint rejects an unknown direction while validating `languageOptions`;
/// oxstyle does not validate it yet, so an unknown direction counts as unset.
fn resolve_directionality(ctx: &LintContext<'_>) -> Option<(DirectionFlow, DirectionFlow)> {
    let directionality = &ctx.language().directionality;
    let block = DirectionFlow::from_str(directionality.block.as_deref()?)?;
    let inline = DirectionFlow::from_str(directionality.inline.as_deref()?)?;
    Some((block, inline))
}
/// Span of the node Stylelint names as `fix.node` for a shorthand fix: `decl.parent`.
///
/// A declaration without a tracked parent falls back to its own span.
fn parent_span(ctx: &LintContext<'_>, node: &AstNode<'_>, decl: &Declaration<'_>) -> Span {
    match nearest_container_ancestor(ctx, node) {
        Some(AstKind::QualifiedRule(rule)) => rule.span,
        Some(AstKind::AtRule(at_rule)) => at_rule.span,
        Some(AstKind::KeyframeBlock(block)) => block.span,
        _ => decl.span,
    }
}

/// Maps a lowercase physical property name to its flow-relative counterpart for `(block, inline)` (`buildDirectionalMap`).
fn directional_property(
    physical: &str,
    block: DirectionFlow,
    inline: DirectionFlow,
) -> Option<String> {
    let default_logical = physical_to_flow_relative_property(physical)?;
    let (block_start, block_end) = block.to_sides();
    let (inline_start, inline_end) = inline.to_sides();
    let inline_is_horizontal = matches!(
        inline,
        DirectionFlow::LeftToRight | DirectionFlow::RightToLeft
    );

    if physical.ends_with("-radius") {
        let vertical_side = if physical.contains("top") {
            PhysicalSide::Top
        } else {
            PhysicalSide::Bottom
        };
        let horizontal_side = if physical.contains("left") {
            PhysicalSide::Left
        } else {
            PhysicalSide::Right
        };
        let (block_pos, inline_pos) = if inline_is_horizontal {
            (
                if vertical_side == block_start {
                    "start"
                } else {
                    "end"
                },
                if horizontal_side == inline_start {
                    "start"
                } else {
                    "end"
                },
            )
        } else {
            (
                if horizontal_side == block_start {
                    "start"
                } else {
                    "end"
                },
                if vertical_side == inline_start {
                    "start"
                } else {
                    "end"
                },
            )
        };
        return Some(format!("border-{block_pos}-{inline_pos}-radius"));
    }

    if physical.contains("width")
        || physical.contains("height")
        || physical.ends_with("-x")
        || physical.ends_with("-y")
    {
        if inline_is_horizontal {
            return Some(default_logical.to_string());
        }
        let swapped = if default_logical.contains("inline") {
            default_logical.replacen("inline", "block", 1)
        } else {
            default_logical.replacen("block", "inline", 1)
        };
        return Some(swapped);
    }

    let physical_side = [
        (PhysicalSide::Left, "left"),
        (PhysicalSide::Right, "right"),
        (PhysicalSide::Top, "top"),
        (PhysicalSide::Bottom, "bottom"),
    ]
    .into_iter()
    .find_map(|(side, name)| {
        let suffix = format!("-{name}");
        let infix = format!("-{name}-");
        (physical == name || physical.ends_with(&suffix) || physical.contains(&infix))
            .then_some(side)
    })?;

    let logical_pos = if physical_side == inline_end {
        "inline-end"
    } else if physical_side == inline_start {
        "inline-start"
    } else if physical_side == block_end {
        "block-end"
    } else if physical_side == block_start {
        "block-start"
    } else {
        return None;
    };

    for needle in ["inline-start", "inline-end", "block-start", "block-end"] {
        if default_logical.contains(needle) {
            return Some(default_logical.replacen(needle, logical_pos, 1));
        }
    }
    Some(default_logical.to_string())
}

/// Top-level component value node extracted from a shorthand declaration value.
struct ComponentNode<'a> {
    /// Raw source slice of the word or function node.
    text: &'a str,
    /// Whether the node is a `var(...)` function call.
    is_var: bool,
}

/// Extracts top-level word and function nodes from a declaration value (`getComponentValueNodes`).
///
/// Returns an empty `Vec` if a top-level divider (`,`, `/`, or `:`) is present.
fn extract_component_nodes<'a>(source: &'a str, val_span: Span) -> Vec<ComponentNode<'a>> {
    let tokens = tokenize_value(source, val_span);
    let mut nodes = Vec::new();
    let mut depth = 0u32;
    let mut func_start: Option<(u32, bool)> = None;
    let mut word_range: Option<(u32, u32)> = None;
    let flush_word = |word_range: &mut Option<(u32, u32)>, nodes: &mut Vec<ComponentNode<'a>>| {
        if let Some((start, end)) = word_range.take() {
            nodes.push(ComponentNode {
                text: &source[start as usize..end as usize],
                is_var: false,
            });
        }
    };

    for tok in &tokens {
        if depth == 0 {
            match tok.kind {
                ValueTokenKind::Comma | ValueTokenKind::Slash | ValueTokenKind::Colon => {
                    return Vec::new();
                }
                ValueTokenKind::Function => {
                    flush_word(&mut word_range, &mut nodes);
                    let name = tok.raw.strip_suffix('(').unwrap_or(tok.raw);
                    func_start = Some((tok.span.start, name.eq_ignore_ascii_case("var")));
                    depth = 1;
                }
                ValueTokenKind::Other if tok.raw == "(" => {
                    flush_word(&mut word_range, &mut nodes);
                    depth = 1;
                }
                ValueTokenKind::String | ValueTokenKind::CloseParen => {
                    flush_word(&mut word_range, &mut nodes);
                }
                ValueTokenKind::Ident
                | ValueTokenKind::Number
                | ValueTokenKind::Dimension { .. }
                | ValueTokenKind::Percentage
                | ValueTokenKind::Other => {
                    if let Some((_, end)) = &mut word_range {
                        if *end == tok.span.start {
                            *end = tok.span.end;
                        } else {
                            flush_word(&mut word_range, &mut nodes);
                            word_range = Some((tok.span.start, tok.span.end));
                        }
                    } else {
                        word_range = Some((tok.span.start, tok.span.end));
                    }
                }
            }
        } else {
            match tok.kind {
                ValueTokenKind::Function => depth += 1,
                ValueTokenKind::Other if tok.raw == "(" => depth += 1,
                ValueTokenKind::CloseParen => {
                    depth -= 1;
                    if depth == 0
                        && let Some((start, is_var)) = func_start.take()
                    {
                        nodes.push(ComponentNode {
                            text: &source[start as usize..tok.span.end as usize],
                            is_var,
                        });
                    }
                }
                _ => {}
            }
        }
    }

    if let Some((start, is_var)) = func_start.take() {
        nodes.push(ComponentNode {
            text: &source[start as usize..val_span.end as usize],
            is_var,
        });
    }
    flush_word(&mut word_range, &mut nodes);
    nodes
}

/// Expanded physical side values of a shorthand declaration (`getValueBySide`).
struct ValueBySide<'a> {
    top: &'a str,
    right: &'a str,
    bottom: &'a str,
    left: &'a str,
}

impl<'a> ValueBySide<'a> {
    /// Expands 2..=4 component values into `{ top, right, bottom, left }`.
    fn from_nodes(nodes: &[ComponentNode<'a>], is_axis_shorthand: bool) -> Self {
        if is_axis_shorthand {
            let top = nodes.get(1).map_or("", |n| n.text);
            let right = nodes.first().map_or(top, |n| n.text);
            Self {
                top,
                right,
                bottom: top,
                left: right,
            }
        } else {
            let top = nodes.first().map_or("", |n| n.text);
            let right = nodes.get(1).map_or(top, |n| n.text);
            let bottom = nodes.get(2).map_or(top, |n| n.text);
            let left = nodes.get(3).map_or(right, |n| n.text);
            Self {
                top,
                right,
                bottom,
                left,
            }
        }
    }

    /// Returns the component value for a physical side.
    const fn get(&self, side: PhysicalSide) -> &'a str {
        match side {
            PhysicalSide::Top => self.top,
            PhysicalSide::Right => self.right,
            PhysicalSide::Bottom => self.bottom,
            PhysicalSide::Left => self.left,
        }
    }

    /// Formats the shorthand value for a given axis flow (`getAxisValue`).
    fn axis_value(&self, flow: DirectionFlow) -> String {
        let (start_side, end_side) = flow.to_sides();
        let start_val = self.get(start_side);
        let end_val = self.get(end_side);
        if start_val == end_val {
            start_val.to_string()
        } else {
            format!("{start_val} {end_val}")
        }
    }
}

/// Extracts the leading whitespace (`decl.raws.before`) preceding a declaration.
fn leading_trivia_before_decl(source: &str, decl_start: usize) -> &str {
    let prefix = &source[..decl_start];
    let ws_start = prefix.rfind(|c: char| !c.is_whitespace()).map_or(0, |idx| {
        idx + prefix[idx..].chars().next().map_or(1, char::len_utf8)
    });
    &source[ws_start..decl_start]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn flow_relative() {
        let pass = [
            "",
            "a { color: red; }",
            "a { --foo: 0; }",
            "a { margin-inline-start: 0; }",
            "a { padding-block-end: 0; }",
            "a { inline-size: 0; }",
            "a { scroll-margin-inline-start: 0; }",
            "a { border-start-start-radius: 0; }",
            "a { transition: margin-inline-start 0 ease; }",
            "a { transition: all 0 ease; }",
            "a { transition: none; }",
            "a { transition: var(--foo) 0 ease; }",
            "a { transition: var(--foo, margin-block-start) 0 ease; }",
            "a { will-change: padding-block-end; }",
            "a { will-change: auto; }",
            "a { margin: 0; }",
            "a { margin: var(--foo); }",
            "a { margin: 0 1px 2px 3px 4px; }",
            "a { overflow: hidden auto scroll; }",
            "@page { margin-left: 0; }",
            "@page { @top-left { margin-left: 0; } }",
            "@page { margin: 0 1px; }",
        ];
        let fail = [
            reject(
                "a { margin-left: 0; }",
                None,
                rejected_message("physical", "margin-left"),
                (1, 5, 1, 16),
            ),
            reject(
                "a { padding-top: 0; }",
                None,
                rejected_message("physical", "padding-top"),
                (1, 5, 1, 16),
            ),
            reject(
                "a { left: 0; }",
                None,
                rejected_message("physical", "left"),
                (1, 5, 1, 9),
            ),
            reject(
                "a { width: 0; }",
                None,
                rejected_message("physical", "width"),
                (1, 5, 1, 10),
            ),
            reject_warnings(
                "a { border-top-left-radius: 0; overflow-x: hidden; }",
                None,
                vec![
                    (
                        rejected_message("physical", "border-top-left-radius"),
                        (1, 5, 1, 27),
                    ),
                    (rejected_message("physical", "overflow-x"), (1, 32, 1, 42)),
                ],
            ),
            reject(
                "a { transition: margin-left 0 ease; }",
                None,
                rejected_message("physical", "margin-left"),
                (1, 17, 1, 28),
            ),
            reject(
                "a { transition: var(--foo, left) 0 ease; }",
                None,
                rejected_message("physical", "left"),
                (1, 28, 1, 32),
            ),
            reject(
                "a { transition-property: margin-left; }",
                None,
                rejected_message("physical", "margin-left"),
                (1, 26, 1, 37),
            ),
            reject_warnings(
                "a { will-change: margin-left, /* foo */ width; }",
                None,
                vec![
                    (rejected_message("physical", "margin-left"), (1, 18, 1, 29)),
                    (rejected_message("physical", "width"), (1, 41, 1, 46)),
                ],
            ),
            reject(
                "@media print { a { margin-left: 0; } }",
                None,
                rejected_message("physical", "margin-left"),
                (1, 20, 1, 31),
            ),
            reject(
                "a { MARGIN-LEFT: 0; }",
                None,
                rejected_message("physical", "MARGIN-LEFT"),
                (1, 5, 1, 16),
            ),
            reject(
                "a { Padding-Top: 0; }",
                None,
                rejected_message("physical", "Padding-Top"),
                (1, 5, 1, 16),
            ),
            reject(
                "a { TRANSITION-PROPERTY: MARGIN-LEFT; }",
                None,
                rejected_message("physical", "MARGIN-LEFT"),
                (1, 26, 1, 37),
            ),
            reject(
                "a { margin: 0 1px; }",
                None,
                rejected_message("physical", "margin"),
                (1, 5, 1, 11),
            ),
        ];
        Tester::new(
            "property-layout-mappings",
            json!(["flow-relative"]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn physical() {
        let pass = [
            "a { margin-left: 0; }",
            "a { padding-top: 0; }",
            "a { border-right: 0; }",
            "a { left: 0; }",
            "a { width: 0; }",
            "a { transition-property: margin-left; }",
            "@page { margin-inline-start: 0; }",
            "@page { @top-left { margin-inline-start: 0; } }",
        ];
        let fail = [
            reject(
                "a { margin-inline-start: 0; }",
                None,
                rejected_message("flow-relative", "margin-inline-start"),
                (1, 5, 1, 24),
            ),
            reject(
                "a { padding-block-start: 0; }",
                None,
                rejected_message("flow-relative", "padding-block-start"),
                (1, 5, 1, 24),
            ),
            reject(
                "a { inline-size: 0; }",
                None,
                rejected_message("flow-relative", "inline-size"),
                (1, 5, 1, 16),
            ),
            reject(
                "a { border-start-start-radius: 0; }",
                None,
                rejected_message("flow-relative", "border-start-start-radius"),
                (1, 5, 1, 30),
            ),
            reject(
                "a { overflow-inline: hidden; }",
                None,
                rejected_message("flow-relative", "overflow-inline"),
                (1, 5, 1, 20),
            ),
            reject(
                "a { margin-inline: 0; }",
                None,
                rejected_message("flow-relative", "margin-inline"),
                (1, 5, 1, 18),
            ),
            reject_warnings(
                "a { transition-property: margin-inline-start, inline-size; }",
                None,
                vec![
                    (
                        rejected_message("flow-relative", "margin-inline-start"),
                        (1, 26, 1, 45),
                    ),
                    (
                        rejected_message("flow-relative", "inline-size"),
                        (1, 47, 1, 58),
                    ),
                ],
            ),
            reject(
                "a { MARGIN-INLINE-START: 0; }",
                None,
                rejected_message("flow-relative", "MARGIN-INLINE-START"),
                (1, 5, 1, 24),
            ),
            reject(
                "a { TRANSITION-PROPERTY: INLINE-SIZE; }",
                None,
                rejected_message("flow-relative", "INLINE-SIZE"),
                (1, 26, 1, 37),
            ),
        ];
        Tester::new("property-layout-mappings", json!(["physical"]), pass, fail).test();
    }

    #[test]
    fn ignore_properties() {
        let pass = [
            "a { margin-left: 0; }",
            "a { margin-right: 0; }",
            "a { width: 0; }",
            "a { transition-property: margin-left, width; }",
            "a { transition: padding-left 0 ease; }",
        ];
        let fail = [reject(
            "a { padding-left: 0; }",
            None,
            rejected_message("physical", "padding-left"),
            (1, 5, 1, 17),
        )];
        Tester::new(
            "property-layout-mappings",
            json!([
                "flow-relative",
                { "ignoreProperties": ["/^margin/", "width", "transition"] }
            ]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn directionality_top_to_bottom_left_to_right() {
        let language = json!({
            "directionality": { "block": "top-to-bottom", "inline": "left-to-right" }
        });
        let pass = ["a { margin-inline-start: 0; }"];
        let fail = [
            reject(
                "a { margin-left: 0; }",
                Some("a { margin-inline-start: 0; }"),
                expected_message("margin-left", "margin-inline-start", None),
                (1, 5, 1, 16),
            )
            .with_edit_info(0, (11, 14, "inline-star")),
            reject(
                "a { padding-top: 0; }",
                Some("a { padding-block-start: 0; }"),
                expected_message("padding-top", "padding-block-start", None),
                (1, 5, 1, 16),
            )
            .with_edit_info(0, (12, 15, "block-start")),
            reject(
                "a { left: 0; }",
                Some("a { inset-inline-start: 0; }"),
                expected_message("left", "inset-inline-start", None),
                (1, 5, 1, 9),
            )
            .with_edit_info(0, (4, 7, "inset-inline-star")),
            reject(
                "a { width: 0; }",
                Some("a { inline-size: 0; }"),
                expected_message("width", "inline-size", None),
                (1, 5, 1, 10),
            )
            .with_edit_info(0, (4, 9, "inline-size")),
            reject(
                "a { height: 0; }",
                Some("a { block-size: 0; }"),
                expected_message("height", "block-size", None),
                (1, 5, 1, 11),
            )
            .with_edit_info(0, (4, 10, "block-size")),
            reject(
                "a { overflow-x: hidden; }",
                Some("a { overflow-inline: hidden; }"),
                expected_message("overflow-x", "overflow-inline", None),
                (1, 5, 1, 15),
            )
            .with_edit_info(0, (13, 14, "inline")),
            reject(
                "a { overflow-y: hidden; }",
                Some("a { overflow-block: hidden; }"),
                expected_message("overflow-y", "overflow-block", None),
                (1, 5, 1, 15),
            )
            .with_edit_info(0, (13, 14, "block")),
            reject(
                "a { border-top-left-radius: 0; }",
                Some("a { border-start-start-radius: 0; }"),
                expected_message("border-top-left-radius", "border-start-start-radius", None),
                (1, 5, 1, 27),
            )
            .with_edit_info(0, (11, 18, "start-star")),
            reject(
                "a { transition: margin-left 0 ease; }",
                Some("a { transition: margin-inline-start 0 ease; }"),
                expected_message("margin-left", "margin-inline-start", None),
                (1, 17, 1, 28),
            )
            .with_edit_info(0, (23, 26, "inline-star")),
            reject(
                "a { transition: var(--foo, left) 0 ease; }",
                Some("a { transition: var(--foo, inset-inline-start) 0 ease; }"),
                expected_message("left", "inset-inline-start", None),
                (1, 28, 1, 32),
            )
            .with_edit_info(0, (27, 30, "inset-inline-star")),
            // Both fixes name their declaration as `fix.node`; the second declaration
            // overlaps the first narrowed edit, so Stylelint records no edit info for
            // the second warning (its test leaves `fix` unasserted).
            reject_warnings(
                "a { will-change: margin-left, /* foo */ width; }",
                Some("a { will-change: margin-inline-start, /* foo */ inline-size; }"),
                vec![
                    (
                        expected_message("margin-left", "margin-inline-start", None),
                        (1, 18, 1, 29),
                    ),
                    (
                        expected_message("width", "inline-size", None),
                        (1, 41, 1, 46),
                    ),
                ],
            )
            .with_edit_info(0, (24, 27, "inline-star")),
            reject(
                "a { MARGIN-LEFT: 0; }",
                Some("a { margin-inline-start: 0; }"),
                expected_message("MARGIN-LEFT", "margin-inline-start", None),
                (1, 5, 1, 16),
            )
            .with_edit_info(0, (4, 15, "margin-inline-start")),
            reject(
                "a { margin: 0 1px; }",
                Some("a { margin-block: 0; margin-inline: 1px; }"),
                expected_message("margin", "margin-block", Some("margin-inline")),
                (1, 5, 1, 11),
            )
            .with_edit_info(0, (10, 13, "-block: 0; margin-inline:")),
            reject(
                "a { margin: 0 1px 2px; }",
                Some("a { margin-block: 0 2px; margin-inline: 1px; }"),
                expected_message("margin", "margin-block", Some("margin-inline")),
                (1, 5, 1, 11),
            )
            .with_edit_info(0, (10, 19, "-block: 0 2px; margin-inline: 1")),
            // The shorthand's `fix.node` is its parent rule, the second fix's is its
            // declaration, which does not overlap the shorthand's narrowed edit, so
            // edit info records both.
            reject_warnings(
                "a { margin: 0 1px 2px 3px; transition: margin-left 0 ease; }",
                Some(
                    "a { margin-block: 0 2px; margin-inline: 3px 1px; transition: margin-inline-start 0 ease; }",
                ),
                vec![
                    (
                        expected_message("margin", "margin-block", Some("margin-inline")),
                        (1, 5, 1, 11),
                    ),
                    (
                        expected_message("margin-left", "margin-inline-start", None),
                        (1, 40, 1, 51),
                    ),
                ],
            )
            .with_edit_info(0, (10, 23, "-block: 0 2px; margin-inline: 3px 1"))
            .with_edit_info(1, (46, 49, "inline-star")),
            reject(
                "a { margin: calc(1px + 2px) 0 !important; }",
                Some("a { margin-block: calc(1px + 2px) !important; margin-inline: 0 !important; }"),
                expected_message("margin", "margin-block", Some("margin-inline")),
                (1, 5, 1, 11),
            )
            .with_edit_info(
                0,
                (10, 27, "-block: calc(1px + 2px) !important; margin-inline:"),
            ),
            reject(
                "a { margin: var(--foo) 0; }",
                None,
                expected_message("margin", "margin-block", Some("margin-inline")),
                (1, 5, 1, 11),
            ),
            reject(
                "a { overflow: hidden auto; }",
                Some("a { overflow-block: auto; overflow-inline: hidden; }"),
                expected_message("overflow", "overflow-block", Some("overflow-inline")),
                (1, 5, 1, 13),
            )
            .with_edit_info(0, (12, 25, "-block: auto; overflow-inline: hidden")),
        ];
        Tester::new(
            "property-layout-mappings",
            json!(["flow-relative"]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .with_language_options(language)
        .test();
    }

    #[test]
    fn directionality_top_to_bottom_right_to_left() {
        let language = json!({
            "directionality": { "block": "top-to-bottom", "inline": "right-to-left" }
        });
        let fail = [
            reject(
                "a { margin-left: 0; }",
                Some("a { margin-inline-end: 0; }"),
                expected_message("margin-left", "margin-inline-end", None),
                (1, 5, 1, 16),
            )
            .with_edit_info(0, (11, 15, "inline-end")),
            reject(
                "a { margin-right: 0; }",
                Some("a { margin-inline-start: 0; }"),
                expected_message("margin-right", "margin-inline-start", None),
                (1, 5, 1, 17),
            )
            .with_edit_info(0, (11, 15, "inline-star")),
            reject(
                "a { padding-top: 0; }",
                Some("a { padding-block-start: 0; }"),
                expected_message("padding-top", "padding-block-start", None),
                (1, 5, 1, 16),
            )
            .with_edit_info(0, (12, 15, "block-start")),
            reject(
                "a { width: 0; }",
                Some("a { inline-size: 0; }"),
                expected_message("width", "inline-size", None),
                (1, 5, 1, 10),
            )
            .with_edit_info(0, (4, 9, "inline-size")),
            reject(
                "a { height: 0; }",
                Some("a { block-size: 0; }"),
                expected_message("height", "block-size", None),
                (1, 5, 1, 11),
            )
            .with_edit_info(0, (4, 10, "block-size")),
            reject(
                "a { overflow-x: hidden; }",
                Some("a { overflow-inline: hidden; }"),
                expected_message("overflow-x", "overflow-inline", None),
                (1, 5, 1, 15),
            )
            .with_edit_info(0, (13, 14, "inline")),
            reject(
                "a { overflow-y: hidden; }",
                Some("a { overflow-block: hidden; }"),
                expected_message("overflow-y", "overflow-block", None),
                (1, 5, 1, 15),
            )
            .with_edit_info(0, (13, 14, "block")),
            reject(
                "a { border-top-left-radius: 0; }",
                Some("a { border-start-end-radius: 0; }"),
                expected_message("border-top-left-radius", "border-start-end-radius", None),
                (1, 5, 1, 27),
            )
            .with_edit_info(0, (11, 19, "start-end")),
            reject(
                "a { margin: 0 1px 2px 3px; }",
                Some("a { margin-block: 0 2px; margin-inline: 1px 3px; }"),
                expected_message("margin", "margin-block", Some("margin-inline")),
                (1, 5, 1, 11),
            )
            .with_edit_info(0, (10, 19, "-block: 0 2px; margin-inline: 1")),
        ];
        Tester::new(
            "property-layout-mappings",
            json!(["flow-relative"]),
            [],
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .with_language_options(language)
        .test();
    }

    #[test]
    fn directionality_bottom_to_top_left_to_right() {
        let language = json!({
            "directionality": { "block": "bottom-to-top", "inline": "left-to-right" }
        });
        let fail = [
            reject(
                "a { padding-top: 0; }",
                Some("a { padding-block-end: 0; }"),
                expected_message("padding-top", "padding-block-end", None),
                (1, 5, 1, 16),
            )
            .with_edit_info(0, (12, 15, "block-end")),
            reject(
                "a { margin-bottom: 0; }",
                Some("a { margin-block-start: 0; }"),
                expected_message("margin-bottom", "margin-block-start", None),
                (1, 5, 1, 18),
            )
            .with_edit_info(0, (12, 17, "lock-start")),
            reject(
                "a { margin-left: 0; }",
                Some("a { margin-inline-start: 0; }"),
                expected_message("margin-left", "margin-inline-start", None),
                (1, 5, 1, 16),
            )
            .with_edit_info(0, (11, 14, "inline-star")),
            reject(
                "a { width: 0; }",
                Some("a { inline-size: 0; }"),
                expected_message("width", "inline-size", None),
                (1, 5, 1, 10),
            )
            .with_edit_info(0, (4, 9, "inline-size")),
            reject(
                "a { height: 0; }",
                Some("a { block-size: 0; }"),
                expected_message("height", "block-size", None),
                (1, 5, 1, 11),
            )
            .with_edit_info(0, (4, 10, "block-size")),
            reject(
                "a { overflow-x: hidden; }",
                Some("a { overflow-inline: hidden; }"),
                expected_message("overflow-x", "overflow-inline", None),
                (1, 5, 1, 15),
            )
            .with_edit_info(0, (13, 14, "inline")),
            reject(
                "a { overflow-y: hidden; }",
                Some("a { overflow-block: hidden; }"),
                expected_message("overflow-y", "overflow-block", None),
                (1, 5, 1, 15),
            )
            .with_edit_info(0, (13, 14, "block")),
            reject(
                "a { border-top-left-radius: 0; }",
                Some("a { border-end-start-radius: 0; }"),
                expected_message("border-top-left-radius", "border-end-start-radius", None),
                (1, 5, 1, 27),
            )
            .with_edit_info(0, (11, 18, "end-star")),
        ];
        Tester::new(
            "property-layout-mappings",
            json!(["flow-relative"]),
            [],
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .with_language_options(language)
        .test();
    }

    #[test]
    fn directionality_bottom_to_top_right_to_left() {
        let language = json!({
            "directionality": { "block": "bottom-to-top", "inline": "right-to-left" }
        });
        let fail = [
            reject(
                "a { margin-left: 0; }",
                Some("a { margin-inline-end: 0; }"),
                expected_message("margin-left", "margin-inline-end", None),
                (1, 5, 1, 16),
            )
            .with_edit_info(0, (11, 15, "inline-end")),
            reject(
                "a { margin-right: 0; }",
                Some("a { margin-inline-start: 0; }"),
                expected_message("margin-right", "margin-inline-start", None),
                (1, 5, 1, 17),
            )
            .with_edit_info(0, (11, 15, "inline-star")),
            reject(
                "a { padding-top: 0; }",
                Some("a { padding-block-end: 0; }"),
                expected_message("padding-top", "padding-block-end", None),
                (1, 5, 1, 16),
            )
            .with_edit_info(0, (12, 15, "block-end")),
            reject(
                "a { margin-bottom: 0; }",
                Some("a { margin-block-start: 0; }"),
                expected_message("margin-bottom", "margin-block-start", None),
                (1, 5, 1, 18),
            )
            .with_edit_info(0, (12, 17, "lock-start")),
            reject(
                "a { width: 0; }",
                Some("a { inline-size: 0; }"),
                expected_message("width", "inline-size", None),
                (1, 5, 1, 10),
            )
            .with_edit_info(0, (4, 9, "inline-size")),
            reject(
                "a { height: 0; }",
                Some("a { block-size: 0; }"),
                expected_message("height", "block-size", None),
                (1, 5, 1, 11),
            )
            .with_edit_info(0, (4, 10, "block-size")),
            reject(
                "a { overflow-x: hidden; }",
                Some("a { overflow-inline: hidden; }"),
                expected_message("overflow-x", "overflow-inline", None),
                (1, 5, 1, 15),
            )
            .with_edit_info(0, (13, 14, "inline")),
            reject(
                "a { overflow-y: hidden; }",
                Some("a { overflow-block: hidden; }"),
                expected_message("overflow-y", "overflow-block", None),
                (1, 5, 1, 15),
            )
            .with_edit_info(0, (13, 14, "block")),
            reject(
                "a { border-top-left-radius: 0; }",
                Some("a { border-end-end-radius: 0; }"),
                expected_message("border-top-left-radius", "border-end-end-radius", None),
                (1, 5, 1, 27),
            )
            .with_edit_info(0, (11, 19, "end-end")),
        ];
        Tester::new(
            "property-layout-mappings",
            json!(["flow-relative"]),
            [],
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .with_language_options(language)
        .test();
    }

    #[test]
    fn directionality_right_to_left_top_to_bottom() {
        let language = json!({
            "directionality": { "block": "right-to-left", "inline": "top-to-bottom" }
        });
        let fail = [
            reject(
                "a { margin-left: 0; }",
                Some("a { margin-block-end: 0; }"),
                expected_message("margin-left", "margin-block-end", None),
                (1, 5, 1, 16),
            )
            .with_edit_info(0, (11, 15, "block-end")),
            reject(
                "a { padding-top: 0; }",
                Some("a { padding-inline-start: 0; }"),
                expected_message("padding-top", "padding-inline-start", None),
                (1, 5, 1, 16),
            )
            .with_edit_info(0, (12, 15, "inline-start")),
            reject(
                "a { margin-bottom: 0; }",
                Some("a { margin-inline-end: 0; }"),
                expected_message("margin-bottom", "margin-inline-end", None),
                (1, 5, 1, 18),
            )
            .with_edit_info(0, (11, 17, "inline-end")),
            reject(
                "a { width: 0; }",
                Some("a { block-size: 0; }"),
                expected_message("width", "block-size", None),
                (1, 5, 1, 10),
            )
            .with_edit_info(0, (4, 9, "block-size")),
            reject(
                "a { height: 0; }",
                Some("a { inline-size: 0; }"),
                expected_message("height", "inline-size", None),
                (1, 5, 1, 11),
            )
            .with_edit_info(0, (4, 10, "inline-size")),
            reject(
                "a { overflow-x: hidden; }",
                Some("a { overflow-block: hidden; }"),
                expected_message("overflow-x", "overflow-block", None),
                (1, 5, 1, 15),
            )
            .with_edit_info(0, (13, 14, "block")),
            reject(
                "a { overflow-y: hidden; }",
                Some("a { overflow-inline: hidden; }"),
                expected_message("overflow-y", "overflow-inline", None),
                (1, 5, 1, 15),
            )
            .with_edit_info(0, (13, 14, "inline")),
            reject(
                "a { border-top-left-radius: 0; }",
                Some("a { border-end-start-radius: 0; }"),
                expected_message("border-top-left-radius", "border-end-start-radius", None),
                (1, 5, 1, 27),
            )
            .with_edit_info(0, (11, 18, "end-star")),
            reject(
                "a { margin: 0 1px 2px 3px; }",
                Some("a { margin-block: 1px 3px; margin-inline: 0 2px; }"),
                expected_message("margin", "margin-block", Some("margin-inline")),
                (1, 5, 1, 11),
            )
            .with_edit_info(0, (10, 23, "-block: 1px 3px; margin-inline: 0 2")),
            reject(
                "a { overflow: hidden auto; }",
                Some("a { overflow-block: hidden; overflow-inline: auto; }"),
                expected_message("overflow", "overflow-block", Some("overflow-inline")),
                (1, 5, 1, 13),
            )
            .with_edit_info(0, (12, 20, "-block: hidden; overflow-inline:")),
        ];
        Tester::new(
            "property-layout-mappings",
            json!(["flow-relative"]),
            [],
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .with_language_options(language)
        .test();
    }

    #[test]
    fn directionality_left_to_right_bottom_to_top() {
        let language = json!({
            "directionality": { "block": "left-to-right", "inline": "bottom-to-top" }
        });
        let fail = [
            reject(
                "a { margin-left: 0; }",
                Some("a { margin-block-start: 0; }"),
                expected_message("margin-left", "margin-block-start", None),
                (1, 5, 1, 16),
            )
            .with_edit_info(0, (11, 14, "block-star")),
            reject(
                "a { padding-top: 0; }",
                Some("a { padding-inline-end: 0; }"),
                expected_message("padding-top", "padding-inline-end", None),
                (1, 5, 1, 16),
            )
            .with_edit_info(0, (12, 15, "inline-end")),
            reject(
                "a { margin-bottom: 0; }",
                Some("a { margin-inline-start: 0; }"),
                expected_message("margin-bottom", "margin-inline-start", None),
                (1, 5, 1, 18),
            )
            .with_edit_info(0, (11, 17, "inline-start")),
            reject(
                "a { width: 0; }",
                Some("a { block-size: 0; }"),
                expected_message("width", "block-size", None),
                (1, 5, 1, 10),
            )
            .with_edit_info(0, (4, 9, "block-size")),
            reject(
                "a { overflow-x: hidden; }",
                Some("a { overflow-block: hidden; }"),
                expected_message("overflow-x", "overflow-block", None),
                (1, 5, 1, 15),
            )
            .with_edit_info(0, (13, 14, "block")),
            reject(
                "a { height: 0; }",
                Some("a { inline-size: 0; }"),
                expected_message("height", "inline-size", None),
                (1, 5, 1, 11),
            )
            .with_edit_info(0, (4, 10, "inline-size")),
            reject(
                "a { overflow-y: hidden; }",
                Some("a { overflow-inline: hidden; }"),
                expected_message("overflow-y", "overflow-inline", None),
                (1, 5, 1, 15),
            )
            .with_edit_info(0, (13, 14, "inline")),
            reject(
                "a { border-top-left-radius: 0; }",
                Some("a { border-start-end-radius: 0; }"),
                expected_message("border-top-left-radius", "border-start-end-radius", None),
                (1, 5, 1, 27),
            )
            .with_edit_info(0, (11, 19, "start-end")),
        ];
        Tester::new(
            "property-layout-mappings",
            json!(["flow-relative"]),
            [],
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .with_language_options(language)
        .test();
    }

    #[test]
    fn empty_directionality_and_edge_cases() {
        Tester::new(
            "property-layout-mappings",
            json!(["flow-relative"]),
            [
                "a { margin: calc(0px + 1px); }",
                "a { margin: 0, 1px; }",
                "a { will-change: \"width\"; }",
            ],
            [
                reject(
                    "a { margin-left: 0; }",
                    None,
                    rejected_message("physical", "margin-left"),
                    (1, 5, 1, 16),
                ),
                reject(
                    "a { margin: 0 calc(1px + 2px); }",
                    None,
                    rejected_message("physical", "margin"),
                    (1, 5, 1, 11),
                ),
                reject(
                    "a { margin: var(--foo) 0; }",
                    None,
                    rejected_message("physical", "margin"),
                    (1, 5, 1, 11),
                ),
            ],
        )
        .with_language_options(json!({ "directionality": {} }))
        .test();
    }
}
