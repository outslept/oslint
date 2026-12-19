use std::collections::{HashMap, HashSet};

use oxc_css_parser::{
    Span, Syntax,
    ast::{CalcOperatorKind, ComponentValue, Declaration, DelimiterKind, Function, Stylesheet},
};
use serde_json::{Map, Value};

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    utils::{
        COLOR_PROPERTIES, FONT_FAMILY_KEYWORDS, NAMED_COLORS_KEYWORDS, OptionMatcher,
        SYSTEM_COLORS_KEYWORDS, UNITS, ValueToken, ValueTokenBuffer, ValueTokenKind,
        contains_ascii_case_insensitive, decl_value_span, find_matching_paren_escaped,
        function_ident, ident_name, in_set_ignore_case, is_custom_property, is_math_function,
        is_standard_syntax_value, options_matches, parse_property_matcher_entries, skip_comment,
        skip_escape, skip_quoted, tokenize_value, value_tokens,
    },
};

crate::define_oxstyle_rule! {
    /// Reports values that do not match the known syntax of supported CSS properties.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/declaration-property-value-no-unknown>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `true`. Use `ignoreProperties` to map a
    /// property name or `/regex/` pattern to a value matcher or an array
    /// of matchers. Value matchers are literal strings or `/regex/` patterns
    /// applied to the declaration value. Custom properties are not checked
    /// unless registered via `@property`.
    ///
    /// ```css
    /// a { display: fixed; } /* reported */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid values unknown to their property, e.g. `width: 10`, which lacks a
    /// unit. Browsers
    /// [ignore the whole declaration](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Syntax/Error_handling#errors_within_css_declaration_blocks).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { top: red; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { top: 0; }
    /// ```
    "declaration-property-value-no-unknown", correctness,
    recommended = true,
    short_description = "Disallow unknown values for properties within declarations";
    #[derive(Debug, Clone)]
    pub struct DeclarationPropertyValueNoUnknown {
        /// Property matchers paired with value matchers to ignore.
        ignore_properties: Vec<(OptionMatcher, Vec<OptionMatcher>)>,
        properties_syntax: HashMap<String, String>,
        types_syntax: HashMap<String, String>,
        pub(crate) rule_name: &'static str,
        pub(crate) unexpected_prefix: bool,
    }
}

impl DeclarationPropertyValueNoUnknown {
    /// Creates a rule instance from the optional secondary configuration options.
    #[must_use]
    pub fn from_config(secondary: Option<&Map<String, Value>>) -> Self {
        Self::from_config_for(secondary, Self::NAME, false)
    }

    #[must_use]
    pub(crate) fn from_config_for(
        secondary: Option<&Map<String, Value>>,
        rule_name: &'static str,
        unexpected_prefix: bool,
    ) -> Self {
        let ignore_properties = secondary
            .and_then(|s| s.get("ignoreProperties"))
            .and_then(parse_property_matcher_entries)
            .unwrap_or_default();
        let parse_syntax_map = |key: &str| -> HashMap<String, String> {
            secondary
                .and_then(|s| s.get(key))
                .and_then(Value::as_object)
                .map(|map| {
                    map.iter()
                        .filter_map(|(name, value)| {
                            value
                                .as_str()
                                .map(|grammar| (name.clone(), grammar.to_string()))
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        Self {
            ignore_properties,
            properties_syntax: parse_syntax_map("propertiesSyntax"),
            types_syntax: parse_syntax_map("typesSyntax"),
            rule_name,
            unexpected_prefix,
        }
    }

    fn rejected(&self, prop: &str, value: &str, var_fns: &[&str], syntax: Option<&str>) -> String {
        let text = rejected_message(prop, value, var_fns, syntax);
        if self.unexpected_prefix {
            text.replacen("Unknown value", "Unexpected unknown value", 1)
        } else {
            text
        }
    }

    pub(crate) fn check_declaration_for<'a>(
        &self,
        node: &AstNode<'_>,
        decl: &'a Declaration<'a>,
        state: &mut FileState,
        ctx: &mut LintContext<'a>,
    ) {
        self.check_declaration_with_prop(node, decl, None, state, ctx);
    }

    pub(crate) fn check_declaration_for_prop<'a>(
        &self,
        node: &AstNode<'_>,
        decl: &'a Declaration<'a>,
        prop: &str,
        state: &mut FileState,
        ctx: &mut LintContext<'a>,
    ) {
        self.check_declaration_with_prop(node, decl, Some(prop), state, ctx);
    }

    /// Returns `true` if `(prop, value)` is ignored by `ignoreProperties`.
    #[must_use]
    fn is_prop_ignored(&self, prop: &str, value: &str) -> bool {
        self.ignore_properties
            .iter()
            .any(|(name, values)| name.is_match(prop) && options_matches(values, value))
    }
}

/// Formats the diagnostic message when an unknown declaration value is encountered.
#[must_use]
pub fn rejected_message(
    property: &str,
    value: &str,
    var_functions: &[&str],
    syntax: Option<&str>,
) -> String {
    use std::fmt::Write as _;
    let mut message = format!("Unknown value \"{value}\" for property \"{property}\"");
    if let Some(syntax) = syntax {
        let _ = write!(message, ", registered as \"{syntax}\"");
    }
    if !var_functions.is_empty() {
        let _ = write!(message, ", via \"{}\"", var_functions.join(", "));
    }
    message
}

/// Nesting-supported at-rules whose child declarations are style declarations, not descriptors.
const NESTING_AT_RULES: &[&str] = &[
    "media",
    "supports",
    "container",
    "layer",
    "scope",
    "starting-style",
    "document",
];

/// Valid color spaces for `color-mix(in <color-space>, ...)`.
const COLOR_MIX_SPACES: &[&str] = &[
    "srgb",
    "srgb-linear",
    "display-p3",
    "a98-rgb",
    "prophoto-rgb",
    "rec2020",
    "lab",
    "oklab",
    "xyz",
    "xyz-d50",
    "xyz-d65",
    "hsl",
    "hwb",
    "lch",
    "oklch",
];

/// Valid `<text-edge-over>` keywords for `text-box-edge`.
const TEXT_EDGE_OVER: &[&str] = &["text", "cap", "ex", "ideographic", "ideographic-ink"];

/// Valid `<text-edge-under>` keywords for `text-box-edge`.
const TEXT_EDGE_UNDER: &[&str] = &["text", "alphabetic", "ideographic", "ideographic-ink"];

/// Allowed single-keyword sets for newer CSS properties.
fn allowed_keywords(prop: &str) -> Option<&'static [&'static str]> {
    match prop {
        "text-wrap" => Some(&["wrap", "nowrap", "balance", "stable", "pretty"]),
        "text-box-trim" => Some(&["trim-start", "trim-end", "trim-both", "none"]),
        "text-spacing-trim" => Some(&[
            "space-all",
            "normal",
            "space-first",
            "trim-start",
            "trim-both",
        ]),
        "field-sizing" => Some(&["content", "fixed"]),
        _ => None,
    }
}

/// Validates dashed-ident list properties (`view-timeline-name`, `view-transition-name`,
/// `anchor-name`, `position-anchor`).
fn valid_dashed_names(prop: &str, value: &str) -> bool {
    let names = value
        .split(|ch: char| ch == ',' || ch.is_ascii_whitespace())
        .filter(|part| !part.is_empty());
    let mut found = false;
    for name in names {
        found = true;
        if name.eq_ignore_ascii_case("none")
            || (prop == "position-anchor" && name.eq_ignore_ascii_case("auto"))
        {
            if value.trim().eq_ignore_ascii_case(name) {
                return true;
            }
        } else if !name.starts_with("--") || name.len() == 2 {
            return false;
        }
    }
    found
}

/// Returns `true` if `value` is a CSS-wide keyword.
fn is_global_keyword(value: &str) -> bool {
    ["initial", "inherit", "unset", "revert", "revert-layer"]
        .iter()
        .any(|keyword| keyword.eq_ignore_ascii_case(value))
}

/// Returns `true` if `token` is a valid `<length>` (or `<length-percentage>` when `percentage` is `true`).
fn is_length(
    token: &ValueToken<'_>,
    percentage: bool,
    custom_units: Option<&HashSet<String>>,
) -> bool {
    match token.kind {
        ValueTokenKind::Number => {
            token.raw == "0" || token.raw == "+0" || token.raw == "-0" || token.raw == "0.0"
        }
        ValueTokenKind::Percentage => percentage,
        ValueTokenKind::Dimension { num_len } => {
            let unit = &token.raw[num_len..];
            token.raw[..num_len].parse::<f64>().is_ok()
                && (in_set_ignore_case(UNITS, unit)
                    || custom_units
                        .is_some_and(|units| units.contains(&*unit.to_ascii_lowercase())))
        }
        _ => false,
    }
}

/// Returns `true` if `prop` takes a `<length>`-like single value (a property
/// checked by [`known_length_property`]).
#[must_use]
pub(crate) fn is_length_property(prop: &str) -> bool {
    known_length_property(prop, "", &[], None).is_some()
}

/// Returns `true` if `value` is a CSS intrinsic sizing keyword.
fn is_sizing_keyword(value: &str) -> bool {
    [
        "none",
        "min-content",
        "max-content",
        "fit-content",
        "stretch",
        "min-intrinsic",
        "available",
    ]
    .iter()
    .any(|keyword| keyword.eq_ignore_ascii_case(value))
}

/// Validates properties taking `<length-percentage>` or sizing keywords.
fn known_length_property(
    prop: &str,
    value: &str,
    tokens: &[ValueToken<'_>],
    custom_units: Option<&HashSet<String>>,
) -> Option<bool> {
    let (max_values, auto) = match prop {
        "width"
        | "height"
        | "min-width"
        | "max-width"
        | "min-height"
        | "max-height"
        | "top"
        | "right"
        | "bottom"
        | "left"
        | "inset-block-start"
        | "inset-block-end"
        | "inset-inline-start"
        | "inset-inline-end"
        | "margin-top"
        | "margin-right"
        | "margin-bottom"
        | "margin-left"
        | "margin-block-start"
        | "margin-block-end"
        | "margin-inline-start"
        | "margin-inline-end" => (1, true),
        "padding-top"
        | "padding-right"
        | "padding-bottom"
        | "padding-left"
        | "padding-block-start"
        | "padding-block-end"
        | "padding-inline-start"
        | "padding-inline-end" => (1, false),
        "inset-block" | "inset-inline" | "margin-block" | "margin-inline" => (2, true),
        "padding-block" | "padding-inline" => (2, false),
        "inset" | "margin" => (4, true),
        "padding" => (4, false),
        "font-size" => (1, false),
        _ => return None,
    };
    if value.contains('(') {
        let has_url = tokens.iter().any(|t| {
            t.kind == ValueTokenKind::Function
                && t.raw
                    .strip_suffix('(')
                    .unwrap_or(t.raw)
                    .eq_ignore_ascii_case("url")
        });
        return Some(!has_url);
    }
    if tokens.is_empty() {
        return Some(false);
    }
    if tokens.len() == 1 && is_global_keyword(value.trim()) {
        return Some(true);
    }
    if prop == "font-size" {
        return Some(
            tokens.len() == 1
                && (is_length(&tokens[0], true, custom_units)
                    || [
                        "xx-small",
                        "x-small",
                        "small",
                        "medium",
                        "large",
                        "x-large",
                        "xx-large",
                        "xxx-large",
                        "larger",
                        "smaller",
                        "math",
                    ]
                    .iter()
                    .any(|keyword| keyword.eq_ignore_ascii_case(tokens[0].raw))),
        );
    }
    if tokens.len() > max_values {
        return Some(false);
    }
    Some(tokens.iter().all(|token| {
        (auto && token.kind == ValueTokenKind::Ident && token.raw.eq_ignore_ascii_case("auto"))
            || (token.kind == ValueTokenKind::Ident
                && is_sizing_keyword(token.raw)
                && (!token.raw.eq_ignore_ascii_case("none")
                    || prop == "max-width"
                    || prop == "max-height"))
            || is_length(token, true, custom_units)
    }))
}

/// Returns `true` if `value` is a `calc()` expression composed exclusively of numbers.
fn is_number_calc(value: &ComponentValue<'_>) -> bool {
    match value {
        ComponentValue::Number(_) => true,
        ComponentValue::Calc(calc) => {
            !matches!(calc.op.kind, CalcOperatorKind::Modulo)
                && is_number_calc(&calc.left)
                && is_number_calc(&calc.right)
        }
        ComponentValue::CalcParenthesized(group) => is_number_calc(&group.expr),
        _ => false,
    }
}

/// Returns `true` if `value` is a comma delimiter.
fn is_comma(value: &ComponentValue<'_>) -> bool {
    matches!(value, ComponentValue::Delimiter(delim) if matches!(delim.kind, DelimiterKind::Comma))
}

/// Extracts the identifier string from a `ComponentValue::InterpolableIdent`.
fn ident<'a>(value: &'a ComponentValue<'a>) -> Option<&'a str> {
    match value {
        ComponentValue::InterpolableIdent(name) => ident_name(name),
        _ => None,
    }
}

/// Checks if a color function call (`rgb`, `rgba`, `hsl`, `hsla`, `color-mix`) has invalid arguments.
fn invalid_color_call(name: &str, func: &Function<'_>) -> bool {
    if name.eq_ignore_ascii_case("color-mix") {
        let args = func.args;
        if let [first, second, ..] = args
            && ident(first).is_some_and(|id| id.eq_ignore_ascii_case("in"))
            && let Some(space) = ident(second)
        {
            return !in_set_ignore_case(COLOR_MIX_SPACES, space);
        }
        return false;
    }
    let is_rgb = name.eq_ignore_ascii_case("rgb") || name.eq_ignore_ascii_case("rgba");
    let is_legacy = is_rgb || name.eq_ignore_ascii_case("hsl") || name.eq_ignore_ascii_case("hsla");
    if !is_legacy {
        return false;
    }
    let args = func.args;
    if args.iter().any(|arg| {
        matches!(arg, ComponentValue::Function(f) if function_ident(f).is_some_and(|id|
            ["var", "env", "attr"].iter().any(|name| id.name.eq_ignore_ascii_case(name))
        ))
    }) {
        return false;
    }
    let relative = args
        .first()
        .and_then(ident)
        .is_some_and(|id| id.eq_ignore_ascii_case("from"));
    if args.iter().any(is_comma) {
        let groups = args.split(is_comma);
        return relative
            || !matches!(groups.clone().count(), 3 | 4)
            || !groups.clone().all(|group| {
                matches!(group, [arg] if !matches!(arg, ComponentValue::HexColor(_) | ComponentValue::Delimiter(_)))
            });
    }
    let channels = if relative {
        let Some(channels) = args.get(2..) else {
            return true;
        };
        channels
    } else {
        args
    };
    match channels {
        [_, _, _] => {}
        [_, _, _, ComponentValue::Delimiter(delim), _]
            if matches!(delim.kind, DelimiterKind::Solidus) => {}
        _ => return true,
    }
    channels[..3].iter().any(|channel| {
        matches!(
            channel,
            ComponentValue::HexColor(_) | ComponentValue::Delimiter(_)
        ) || (is_rgb && matches!(channel, ComponentValue::Dimension(_)))
            || (relative
                && is_rgb
                && ident(channel).is_some_and(|id| {
                    !["r", "g", "b", "alpha", "none"]
                        .iter()
                        .any(|keyword| id.eq_ignore_ascii_case(keyword))
                }))
    })
}

/// Checks AST-level function and component type mismatches on a declaration.
fn typed_mismatch(prop: &str, decl: &Declaration<'_>) -> Option<Span> {
    let color = COLOR_PROPERTIES.contains(&prop);
    let length = known_length_property(prop, "", &[], None).is_some();
    for value in decl.value {
        if prop == "transition" && matches!(value, ComponentValue::Number(_)) {
            return Some(value.span());
        }
        let ComponentValue::Function(func) = value else {
            continue;
        };
        let Some(name) = function_ident(func) else {
            continue;
        };
        let name = name.name;
        let invalid = if length && name.eq_ignore_ascii_case("calc") {
            matches!(func.args, [arg] if is_number_calc(arg))
        } else if length && name.eq_ignore_ascii_case("calc-size") {
            matches!(func.args, [basis, comma, ..] if is_comma(comma)
                && ident(basis).is_some_and(|id| !is_sizing_keyword(id) && ![
                    "auto", "any", "contain", "e", "pi", "infinity", "-infinity", "nan",
                ].iter().any(|keyword| id.eq_ignore_ascii_case(keyword))))
        } else if color && (is_math_function(name) || name.eq_ignore_ascii_case("random")) {
            true
        } else {
            (color || matches!(prop, "background" | "box-shadow")) && invalid_color_call(name, func)
        };
        if invalid {
            return Some(func.span);
        }
    }
    None
}

/// Counts valid color tokens in `tokens`, returning `None` if any token is not a valid color.
fn color_count(tokens: &[ValueToken<'_>]) -> Option<usize> {
    let mut count = 0;
    let mut i = 0;
    while i < tokens.len() {
        let token = &tokens[i];
        if token.raw == "#" {
            let next = tokens.get(i + 1)?;
            if token.span.end != next.span.start
                || next.kind != ValueTokenKind::Ident
                || !matches!(next.raw.len(), 3 | 4 | 6 | 8)
                || !next.raw.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                return None;
            }
            i += 2;
        } else if token.kind == ValueTokenKind::Ident
            && (token.raw.eq_ignore_ascii_case("transparent")
                || token.raw.eq_ignore_ascii_case("currentcolor")
                || in_set_ignore_case(NAMED_COLORS_KEYWORDS, token.raw)
                || in_set_ignore_case(SYSTEM_COLORS_KEYWORDS, token.raw))
        {
            i += 1;
        } else {
            return None;
        }
        count += 1;
    }
    Some(count)
}

/// Checks whether `tokens` match the grammar of `prop`.
fn known_value(
    prop: &str,
    value: &str,
    tokens: &[ValueToken<'_>],
    custom_units: Option<&HashSet<String>>,
) -> Option<bool> {
    if let Some(valid) = known_length_property(prop, value, tokens, custom_units) {
        return Some(valid);
    }
    if value.contains('(') {
        return Some(true);
    }
    if let Some(allowed) = allowed_keywords(prop) {
        return Some(
            tokens.len() == 1
                && tokens[0].kind == ValueTokenKind::Ident
                && (allowed
                    .iter()
                    .any(|keyword| keyword.eq_ignore_ascii_case(tokens[0].raw))
                    || is_global_keyword(tokens[0].raw)),
        );
    }
    if [
        "view-timeline-name",
        "view-transition-name",
        "anchor-name",
        "position-anchor",
    ]
    .contains(&prop)
    {
        return Some(valid_dashed_names(prop, value.trim()) || is_global_keyword(value.trim()));
    }
    if is_global_keyword(value.trim()) {
        return Some(true);
    }
    if COLOR_PROPERTIES.contains(&prop) {
        let Some(count) = color_count(tokens) else {
            return Some(false);
        };
        let max = if prop == "border-color" {
            4
        } else if prop == "scrollbar-color" {
            2
        } else {
            1
        };
        let min = if prop == "scrollbar-color" { 2 } else { 1 };
        return Some(count >= min && count <= max);
    }
    match prop {
        "display" => {
            if tokens.iter().any(|token| token.raw.starts_with('-')) {
                return None;
            }
            Some(
                !tokens.is_empty()
                    && tokens.len() <= 2
                    && tokens.iter().all(|token| {
                        token.kind == ValueTokenKind::Ident
                            && [
                                "none",
                                "contents",
                                "block",
                                "inline",
                                "run-in",
                                "flow",
                                "flow-root",
                                "table",
                                "flex",
                                "grid",
                                "ruby",
                                "inline-block",
                                "inline-table",
                                "inline-flex",
                                "inline-grid",
                                "list-item",
                                "legacy",
                                "-moz-inline-stack",
                            ]
                            .iter()
                            .any(|keyword| keyword.eq_ignore_ascii_case(token.raw))
                    }),
            )
        }
        "position" => Some(
            tokens.len() == 1
                && ["static", "relative", "absolute", "fixed", "sticky"]
                    .iter()
                    .any(|keyword| keyword.eq_ignore_ascii_case(tokens[0].raw)),
        ),
        "visibility" => Some(
            tokens.len() == 1
                && ["visible", "hidden", "collapse"]
                    .iter()
                    .any(|keyword| keyword.eq_ignore_ascii_case(tokens[0].raw)),
        ),
        "box-sizing" => Some(
            tokens.len() == 1
                && ["content-box", "border-box"]
                    .iter()
                    .any(|keyword| keyword.eq_ignore_ascii_case(tokens[0].raw)),
        ),
        "overflow" | "overflow-x" | "overflow-y" | "overflow-block" | "overflow-inline" => Some(
            !tokens.is_empty()
                && tokens.len() <= 2
                && tokens.iter().all(|token| {
                    token.kind == ValueTokenKind::Ident
                        && ["visible", "hidden", "clip", "scroll", "auto", "overlay"]
                            .iter()
                            .any(|keyword| keyword.eq_ignore_ascii_case(token.raw))
                }),
        ),
        "opacity" => Some(
            tokens.len() == 1
                && matches!(
                    tokens[0].kind,
                    ValueTokenKind::Number | ValueTokenKind::Percentage
                ),
        ),
        _ => None,
    }
}

/// Checks `font`, `font-family`, and `text-box-edge` keyword boundary mismatches.
fn font_or_edge_mismatch(prop: &str, tokens: &[ValueToken<'_>]) -> Option<Span> {
    match (prop, tokens) {
        ("text-box-edge", [first, second, ..]) => {
            if first.kind != ValueTokenKind::Ident || !in_set_ignore_case(TEXT_EDGE_OVER, first.raw)
            {
                Some(first.span)
            } else if second.kind != ValueTokenKind::Ident
                || !in_set_ignore_case(TEXT_EDGE_UNDER, second.raw)
            {
                Some(second.span)
            } else {
                tokens.get(2).map(|extra| extra.span)
            }
        }
        ("text-box-edge", [only]) => {
            if only.kind == ValueTokenKind::Ident
                && (only.raw.eq_ignore_ascii_case("auto")
                    || is_global_keyword(only.raw)
                    || in_set_ignore_case(TEXT_EDGE_OVER, only.raw))
            {
                None
            } else {
                Some(only.span)
            }
        }
        ("font", [token]) if in_set_ignore_case(FONT_FAMILY_KEYWORDS, token.raw) => {
            if is_global_keyword(token.raw) {
                None
            } else if token.raw.eq_ignore_ascii_case("math") {
                let end = token.span.end;
                Some(Span {
                    start: end,
                    end: end + 1,
                })
            } else {
                Some(token.span)
            }
        }
        ("font-family", _)
            if !tokens
                .iter()
                .any(|token| token.kind == ValueTokenKind::Function) =>
        {
            tokens
                .split(|token| token.kind == ValueTokenKind::Comma)
                .find_map(|family| match family {
                    [first, next, ..]
                        if matches!(next.kind, ValueTokenKind::Ident | ValueTokenKind::String)
                            && (first.kind == ValueTokenKind::String
                                || (in_set_ignore_case(FONT_FAMILY_KEYWORDS, first.raw)
                                    && in_set_ignore_case(FONT_FAMILY_KEYWORDS, next.raw))) =>
                    {
                        Some(next.span)
                    }
                    _ => None,
                })
        }
        _ => None,
    }
}

/// Returns `true` if `value` has balanced parentheses outside strings and comments.
fn has_balanced_parens(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut i = 0;
    let mut depth = 0isize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = skip_escape(value, i),
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i = skip_comment(bytes, i);
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    depth == 0
}

/// Returns `true` if the declaration at `decl_start` is a descriptor directly inside
/// a non-nesting `@at-rule` (such as `@font-face`, `@property`, `@counter-style`, `@page`).
fn is_descriptor_declaration(source: &str, decl_start: u32) -> bool {
    let target = (decl_start as usize).min(source.len());
    let bytes = &source.as_bytes()[..target];
    let mut block_stack: Vec<usize> = Vec::new();
    let mut last_stmt_end = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = skip_escape(source, i).min(bytes.len()),
            b'"' | b'\'' => i = skip_quoted(bytes, i).min(bytes.len()),
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i = skip_comment(bytes, i).min(bytes.len());
            }
            b'{' => {
                block_stack.push(last_stmt_end);
                i += 1;
                last_stmt_end = i;
            }
            b'}' => {
                block_stack.pop();
                i += 1;
                last_stmt_end = i;
            }
            b';' => {
                i += 1;
                last_stmt_end = i;
            }
            _ => i += 1,
        }
    }
    let Some(&header_start) = block_stack.last() else {
        return false;
    };
    let header = source[header_start..target].trim_start();
    let Some(rest) = header.strip_prefix('@') else {
        return false;
    };
    let name_len = rest
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
        .count();
    if name_len == 0 {
        return false;
    }
    let at_name = &rest[..name_len];
    !in_set_ignore_case(NESTING_AT_RULES, at_name)
}

/// Returns the value span of `decl`, or an empty span right after `:` when the value is empty.
fn decl_value_or_empty_span(source: &str, decl: &Declaration<'_>) -> Option<Span> {
    if let Some(span) = decl_value_span(source, decl) {
        return Some(span);
    }
    let name_end = decl.name.span().end as usize;
    let decl_end = (decl.span.end as usize).min(source.len());
    if name_end >= decl_end {
        return None;
    }
    let slice = &source[name_end..decl_end];
    let colon_rel = slice.find(':')?;
    let start = (name_end + colon_rel + 1) as u32;
    Some(Span {
        start,
        end: decl.span.end,
    })
}

/// A single term in a `@property` syntax definition.
#[derive(Debug, Clone)]
enum SyntaxTermKind {
    /// A CSS data type such as `<color>`, `<length>`, `<custom-ident>`, etc.
    DataType(String),
    /// A case-sensitive keyword literal.
    Keyword(String),
}

/// A possibly-multiplied term in a `@property` syntax definition.
#[derive(Debug, Clone)]
struct SyntaxTerm {
    kind: SyntaxTermKind,
    multiplier: Option<char>,
}

/// A parsed `@property` registration.
#[derive(Debug, Clone)]
struct RegisteredProperty {
    syntax: String,
    alternatives: Vec<SyntaxTerm>,
}

/// Parses a `@property` `syntax` string into its `|`-separated alternatives.
fn parse_registered_syntax(syntax: &str) -> Option<Vec<SyntaxTerm>> {
    let trimmed = syntax.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut alternatives = Vec::new();
    for part in trimmed.split('|') {
        let part = part.trim();
        if part.is_empty() {
            return None;
        }
        let (core, multiplier) = if let Some(stripped) = part.strip_suffix('+') {
            (stripped, Some('+'))
        } else if let Some(stripped) = part.strip_suffix('#') {
            (stripped, Some('#'))
        } else {
            (part, None)
        };
        if core.starts_with('<') {
            let type_name = core.strip_prefix('<')?.strip_suffix('>')?;
            if type_name.is_empty()
                || !type_name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b == b'-')
            {
                return None;
            }
            alternatives.push(SyntaxTerm {
                kind: SyntaxTermKind::DataType(type_name.to_string()),
                multiplier,
            });
        } else if core
            .bytes()
            .all(|b| b.is_ascii_alphabetic() || b == b'-' || b == b'_')
        {
            alternatives.push(SyntaxTerm {
                kind: SyntaxTermKind::Keyword(core.to_string()),
                multiplier,
            });
        } else {
            return None;
        }
    }
    Some(alternatives)
}

fn custom_function_argument(
    raw: &str,
    secondary_types: &HashMap<String, String>,
    language_types: &HashMap<String, String>,
) -> Option<String> {
    for key in secondary_types.keys().chain(language_types.keys()) {
        if !key.ends_with("()") {
            continue;
        }
        let Some(definition) = secondary_types
            .get(key.as_str())
            .or_else(|| language_types.get(key.as_str()))
        else {
            continue;
        };
        let Some(open) = definition.find('(') else {
            continue;
        };
        let function_name = definition[..open].trim();
        let prefix = format!("{function_name}(");
        if let Some(rest) = raw.strip_prefix(&prefix)
            && let Some(inner) = rest.strip_suffix(')')
        {
            return Some(inner.trim().to_string());
        }
    }
    None
}

fn split_grammar_alternatives(grammar: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (index, ch) in grammar.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '|' if depth == 0 => {
                out.push(&grammar[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    out.push(&grammar[start..]);
    out
}

fn matches_custom_grammar(
    grammar: &str,
    raw: &str,
    secondary_types: &HashMap<String, String>,
    language_types: &HashMap<String, String>,
    depth: usize,
) -> bool {
    if depth > 16 {
        return false;
    }
    let trimmed = raw.trim();
    let tokens = tokenize_value(
        trimmed,
        Span {
            start: 0,
            end: trimmed.len() as u32,
        },
    );
    for alternative in split_grammar_alternatives(grammar) {
        let alternative = alternative.trim();
        if alternative.is_empty() {
            continue;
        }
        if alternative == "*" {
            return true;
        }
        if alternative.starts_with('<')
            && alternative.ends_with('>')
            && !alternative[1..alternative.len() - 1].contains(['<', '>'])
        {
            let inner = alternative[1..alternative.len() - 1].trim();
            if inner.ends_with("()") {
                let Some(definition) = secondary_types
                    .get(inner)
                    .or_else(|| language_types.get(inner))
                else {
                    continue;
                };
                let Some(open) = definition.find('(') else {
                    continue;
                };
                let Some(close) = definition.rfind(')') else {
                    continue;
                };
                let function_name = definition[..open].trim();
                let argument_grammar = &definition[open + 1..close];
                let prefix = format!("{function_name}(");
                if trimmed.starts_with(&prefix)
                    && trimmed.ends_with(')')
                    && trimmed.len() > prefix.len()
                {
                    let argument = &trimmed[prefix.len()..trimmed.len() - 1];
                    if matches_custom_grammar(
                        argument_grammar,
                        argument,
                        secondary_types,
                        language_types,
                        depth + 1,
                    ) {
                        return true;
                    }
                }
            } else if let Some(definition) = secondary_types
                .get(inner)
                .or_else(|| language_types.get(inner))
            {
                if matches_custom_grammar(
                    definition,
                    trimmed,
                    secondary_types,
                    language_types,
                    depth + 1,
                ) {
                    return true;
                }
            } else if matches_syntax_term_kind(
                &SyntaxTermKind::DataType(inner.to_string()),
                trimmed,
                &tokens,
                None,
            ) {
                return true;
            }
        } else if (tokens.len() == 1 && tokens[0].raw.eq_ignore_ascii_case(alternative))
            || trimmed.eq_ignore_ascii_case(alternative)
        {
            return true;
        }
    }
    false
}

/// Representative values for `@property` syntax components, matching Stylelint's
/// `representativeValuesBySyntaxComponentName`.
fn representative_values_for_term(term: &SyntaxTerm) -> Vec<String> {
    match &term.kind {
        SyntaxTermKind::Keyword(kw) => vec![kw.clone()],
        SyntaxTermKind::DataType(name) => match name.as_str() {
            "angle" => vec!["1deg".to_string()],
            "color" => vec!["red".to_string()],
            "image" | "url" => vec!["url(x)".to_string()],
            "integer" | "number" => vec!["1".to_string()],
            "length" => vec!["1px".to_string()],
            "length-percentage" => vec!["1px".to_string(), "1%".to_string()],
            "percentage" => vec!["1%".to_string()],
            "resolution" => vec!["1dppx".to_string()],
            "string" => vec!["'x'".to_string()],
            "time" => vec!["1s".to_string()],
            "transform-function" | "transform-list" => vec!["scale(1)".to_string()],
            _ => Vec::new(),
        },
    }
}

/// Computes representative values for all alternatives of a registered `@property` syntax.
fn get_representative_values(alternatives: &[SyntaxTerm]) -> Vec<String> {
    let mut result = Vec::new();
    for term in alternatives {
        let vals = representative_values_for_term(term);
        if vals.is_empty() {
            return Vec::new();
        }
        result.extend(vals);
    }
    result
}

/// Checks if a single token group matches a `SyntaxTermKind`.
fn matches_syntax_term_kind(
    kind: &SyntaxTermKind,
    raw: &str,
    tokens: &[ValueToken<'_>],
    custom_units: Option<&HashSet<String>>,
) -> bool {
    match kind {
        SyntaxTermKind::Keyword(kw) => tokens.len() == 1 && tokens[0].raw == kw,
        SyntaxTermKind::DataType(name) => match name.as_str() {
            "color" => {
                color_count(tokens) == Some(1)
                    || (raw.contains('(')
                        && tokens.first().is_some_and(|t| {
                            t.kind == ValueTokenKind::Function
                                && [
                                    "rgb",
                                    "rgba",
                                    "hsl",
                                    "hsla",
                                    "hwb",
                                    "lab",
                                    "lch",
                                    "oklab",
                                    "oklch",
                                    "color",
                                    "color-mix",
                                    "light-dark",
                                ]
                                .iter()
                                .any(|f| {
                                    t.raw
                                        .strip_suffix('(')
                                        .unwrap_or(t.raw)
                                        .eq_ignore_ascii_case(f)
                                })
                        }))
            }
            "length" => tokens.len() == 1 && is_length(&tokens[0], false, custom_units),
            "percentage" => tokens.len() == 1 && tokens[0].kind == ValueTokenKind::Percentage,
            "length-percentage" => tokens.len() == 1 && is_length(&tokens[0], true, custom_units),
            "number" => tokens.len() == 1 && tokens[0].kind == ValueTokenKind::Number,
            "integer" => {
                tokens.len() == 1
                    && tokens[0].kind == ValueTokenKind::Number
                    && !tokens[0].raw.contains('.')
            }
            "string" => tokens.len() == 1 && tokens[0].kind == ValueTokenKind::String,
            "custom-ident" => {
                tokens.len() == 1
                    && tokens[0].kind == ValueTokenKind::Ident
                    && !is_global_keyword(tokens[0].raw)
            }
            "url" | "image" => {
                raw.starts_with("url(")
                    || raw.starts_with("linear-gradient(")
                    || raw.starts_with("radial-gradient(")
                    || raw.starts_with("conic-gradient(")
            }
            _ => !tokens.is_empty(),
        },
    }
}

/// Checks if `value` matches a registered `@property` syntax definition.
fn matches_registered_syntax(
    reg: &RegisteredProperty,
    value: &str,
    custom_units: Option<&HashSet<String>>,
) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    if is_global_keyword(trimmed) {
        return true;
    }
    let span = Span {
        start: 0,
        end: trimmed.len() as u32,
    };
    let tokens = tokenize_value(trimmed, span);
    if tokens.is_empty() {
        return false;
    }
    reg.alternatives.iter().any(|term| match term.multiplier {
        None => matches_syntax_term_kind(&term.kind, trimmed, &tokens, custom_units),
        Some('+') => tokens.iter().all(|t| {
            matches_syntax_term_kind(&term.kind, t.raw, std::slice::from_ref(t), custom_units)
        }),
        Some('#') => tokens
            .split(|t| t.kind == ValueTokenKind::Comma)
            .all(|group| {
                !group.is_empty()
                    && matches_syntax_term_kind(&term.kind, trimmed, group, custom_units)
            }),
        _ => false,
    })
}

/// Extracted `@property` registrations and custom property values for a stylesheet.
struct StylesheetCustomProperties {
    typed: HashMap<String, RegisteredProperty>,
    substitutable: HashMap<String, Vec<String>>,
    represented_syntaxes: HashMap<String, String>,
}

/// Scans `source` for `@property` registrations and `--*` custom property declarations.
fn collect_stylesheet_custom_properties(source: &str) -> StylesheetCustomProperties {
    let mut typed: HashMap<String, RegisteredProperty> = HashMap::new();
    let mut initial_values: HashMap<String, String> = HashMap::new();
    let mut declared_values: HashMap<String, Vec<String>> = HashMap::new();
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    // 1. Scan `@property` blocks and regular blocks for custom property declarations.
    let mut in_property_at_rule: Option<Vec<String>> = None;
    let mut property_syntax: Option<(String, Vec<SyntaxTerm>)> = None;
    let mut property_initial: Option<String> = None;
    let mut block_depth = 0usize;
    let mut property_block_depth = 0usize;
    let mut stmt_start = 0usize;
    while i < len {
        match bytes[i] {
            b'\\' => i = skip_escape(source, i),
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i = skip_comment(bytes, i);
            }
            b'{' => {
                let header = source[stmt_start..i].trim();
                block_depth += 1;
                if let Some(rest) = header.strip_prefix('@') {
                    let name_len = rest
                        .bytes()
                        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
                        .count();
                    let at_name = &rest[..name_len];
                    if at_name.eq_ignore_ascii_case("property") {
                        let prelude = rest[name_len..].trim();
                        let mut names = Vec::new();
                        let mut valid_prelude = !prelude.is_empty();
                        for part in prelude.split(',') {
                            let part = part.trim();
                            if part.starts_with("--")
                                && part.len() > 2
                                && !part.bytes().any(|b| b.is_ascii_whitespace())
                            {
                                names.push(part.to_string());
                            } else {
                                valid_prelude = false;
                                break;
                            }
                        }
                        if valid_prelude && !names.is_empty() {
                            in_property_at_rule = Some(names);
                            property_syntax = None;
                            property_initial = None;
                            property_block_depth = block_depth;
                        }
                    }
                }
                i += 1;
                stmt_start = i;
            }
            b'}' => {
                if stmt_start < i {
                    process_statement(
                        &source[stmt_start..i],
                        in_property_at_rule.is_some() && block_depth == property_block_depth,
                        &mut property_syntax,
                        &mut property_initial,
                        &mut declared_values,
                    );
                }
                if in_property_at_rule.is_some() && block_depth == property_block_depth {
                    if let (Some(names), Some((syntax_str, alternatives))) =
                        (in_property_at_rule.take(), property_syntax.take())
                    {
                        for name in names {
                            if let Some(init) = &property_initial {
                                initial_values.insert(name.clone(), init.clone());
                            }
                            typed.insert(
                                name,
                                RegisteredProperty {
                                    syntax: syntax_str.clone(),
                                    alternatives: alternatives.clone(),
                                },
                            );
                        }
                    }
                    property_initial = None;
                }
                block_depth = block_depth.saturating_sub(1);
                i += 1;
                stmt_start = i;
            }
            b';' => {
                if stmt_start < i {
                    process_statement(
                        &source[stmt_start..i],
                        in_property_at_rule.is_some() && block_depth == property_block_depth,
                        &mut property_syntax,
                        &mut property_initial,
                        &mut declared_values,
                    );
                }
                i += 1;
                stmt_start = i;
            }
            _ => i += 1,
        }
    }
    // Merge initial_values before declared_values in source order, then filter & reverse.
    let mut all_names: HashSet<String> = declared_values.keys().cloned().collect();
    all_names.extend(initial_values.keys().cloned());
    let mut substitutable: HashMap<String, Vec<String>> = HashMap::new();
    for name in all_names {
        let mut vals = Vec::new();
        if let Some(init) = initial_values.get(&name) {
            vals.push(init.clone());
        }
        if let Some(decls) = declared_values.get(&name) {
            vals.extend(decls.iter().cloned());
        }
        vals.reverse();
        if let Some(reg) = typed.get(&name) {
            vals.retain(|v| matches_registered_syntax(reg, v, None));
        }
        if !vals.is_empty()
            && vals
                .iter()
                .all(|v| !v.trim().is_empty() && is_standard_syntax_value(v.trim()))
        {
            substitutable.insert(name, vals);
        }
    }
    let mut represented_syntaxes: HashMap<String, String> = HashMap::new();
    for (name, reg) in &typed {
        if substitutable.get(name).is_some_and(|v| !v.is_empty()) {
            continue;
        }
        let rep = get_representative_values(&reg.alternatives);
        if !rep.is_empty() {
            substitutable.insert(name.clone(), rep);
            represented_syntaxes.insert(name.clone(), reg.syntax.clone());
        }
    }
    StylesheetCustomProperties {
        typed,
        substitutable,
        represented_syntaxes,
    }
}

/// Processes a single declaration statement inside either `@property` or a style rule.
fn process_statement(
    stmt: &str,
    in_property_rule: bool,
    property_syntax: &mut Option<(String, Vec<SyntaxTerm>)>,
    property_initial: &mut Option<String>,
    declared_values: &mut HashMap<String, Vec<String>>,
) {
    let stmt = stmt.trim();
    let Some(colon_pos) = stmt.find(':') else {
        return;
    };
    let prop = stmt[..colon_pos].trim();
    let mut val = stmt[colon_pos + 1..].trim();
    if let Some(stripped) = val.strip_suffix("!important") {
        val = stripped.trim();
    }
    if in_property_rule {
        if prop.eq_ignore_ascii_case("syntax") {
            if (val.starts_with('"') && val.ends_with('"') && val.len() >= 2)
                || (val.starts_with('\'') && val.ends_with('\'') && val.len() >= 2)
            {
                let unquoted = &val[1..val.len() - 1];
                if unquoted != "*"
                    && let Some(parsed) = parse_registered_syntax(unquoted)
                {
                    *property_syntax = Some((unquoted.to_string(), parsed));
                }
            }
        } else if prop.eq_ignore_ascii_case("initial-value") {
            *property_initial = Some(val.to_string());
        }
    } else if prop.starts_with("--")
        && prop.len() > 2
        && !prop.bytes().any(|b| b.is_ascii_whitespace())
    {
        declared_values
            .entry(prop.to_string())
            .or_default()
            .push(val.to_string());
    }
}

/// A parsed `var(...)` call within a declaration value.
#[derive(Debug, Clone)]
struct VarCall {
    start: usize,
    end: usize,
    name: String,
    resolved_value: String,
}

/// Finds all top-level `var(...)` calls in `value`.
fn find_var_calls(value: &str) -> Vec<(usize, usize, String)> {
    let bytes = value.as_bytes();
    let len = bytes.len();
    let mut calls = Vec::new();
    let mut i = 0;
    while i < len {
        match bytes[i] {
            b'\\' => i = skip_escape(value, i),
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i = skip_comment(bytes, i);
            }
            b if b.is_ascii_alphabetic() || b == b'_' || b == b'-' => {
                let start = i;
                while i < len
                    && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'-')
                {
                    i += 1;
                }
                if i < len && bytes[i] == b'(' && value[start..i].eq_ignore_ascii_case("var") {
                    let open_paren = i;
                    let close_paren = find_matching_paren_escaped(value, open_paren);
                    if close_paren < len {
                        let inner = &value[open_paren + 1..close_paren];
                        let first_arg = inner.split(',').next().unwrap_or("").trim();
                        calls.push((start, close_paren + 1, first_arg.to_string()));
                        i = close_paren + 1;
                    } else {
                        i = len;
                    }
                }
            }
            _ => i += 1,
        }
    }
    calls
}

/// Resolves a custom property's values transitively (expanding nested `var(...)` calls),
/// returning `None` if cyclic or unresolvable.
fn resolve_custom_property_values(
    name: &str,
    substitutable: &HashMap<String, Vec<String>>,
    visited: &mut HashSet<String>,
) -> Option<Vec<String>> {
    if !visited.insert(name.to_string()) {
        return None;
    }
    let raw_values = substitutable.get(name)?;
    let mut resolved = Vec::new();
    for raw in raw_values {
        let calls = find_var_calls(raw);
        if calls.is_empty() {
            resolved.push(raw.clone());
        } else if calls.len() == 1 && calls[0].0 == 0 && calls[0].1 == raw.len() {
            let nested = resolve_custom_property_values(&calls[0].2, substitutable, visited)?;
            resolved.extend(nested);
        } else {
            return None;
        }
    }
    visited.remove(name);
    (!resolved.is_empty()).then_some(resolved)
}

/// Reconstructs the slice `value[start..end]` with `substitutions` applied.
fn get_substituted_value(
    value: &str,
    substitutions: &[VarCall],
    start: usize,
    end: usize,
    represented_syntaxes: Option<&HashMap<String, String>>,
) -> String {
    let mut out = String::new();
    let mut cursor = start;
    for sub in substitutions {
        if sub.start < start || sub.end > end {
            continue;
        }
        if sub.start > cursor {
            out.push_str(&value[cursor..sub.start]);
        }
        if let Some(syntax) = represented_syntaxes.and_then(|m| m.get(&sub.name)) {
            out.push_str(syntax);
        } else {
            out.push_str(&sub.resolved_value);
        }
        cursor = sub.end;
    }
    if cursor < end {
        out.push_str(&value[cursor..end]);
    }
    out
}

/// Finds the byte range `(start, end)` of the enclosing function call in `value`
/// that contains `target_start..target_end`, if any.
fn find_enclosing_function_range(
    value: &str,
    target_start: usize,
    target_end: usize,
) -> Option<(usize, usize)> {
    let tokens = tokenize_value(
        value,
        Span {
            start: 0,
            end: value.len() as u32,
        },
    );
    let mut stack: Vec<usize> = Vec::new();
    let mut outermost: Option<(usize, usize)> = None;
    for token in &tokens {
        match token.kind {
            ValueTokenKind::Function => {
                stack.push(token.span.start as usize);
            }
            _ if token.raw == "(" => {
                stack.push(usize::MAX);
            }
            ValueTokenKind::CloseParen => {
                if let Some(fn_start) = stack.pop()
                    && fn_start != usize::MAX
                {
                    let fn_end = token.span.end as usize;
                    if target_start >= fn_start && target_end <= fn_end {
                        outermost = Some((fn_start, fn_end));
                    }
                }
            }
            _ => {}
        }
    }
    outermost
}

/// Checks a substituted (or raw) value string for a property, returning the byte
/// offset range `(start, end)` within `value` of the mismatch, if any.
fn find_string_mismatch(
    prop_lower: &str,
    value: &str,
    reg_prop: Option<&RegisteredProperty>,
    custom_units: Option<&HashSet<String>>,
) -> Option<(usize, usize)> {
    if let Some(reg) = reg_prop {
        if matches_registered_syntax(reg, value, custom_units) {
            return None;
        }
        return Some((0, value.len()));
    }
    let span = Span {
        start: 0,
        end: value.len() as u32,
    };
    let tokens = tokenize_value(value, span);
    // Check function-level mismatches (`calc(2 * 2)` on length, `rgb(1px 0 0)` on color).
    let color = COLOR_PROPERTIES.contains(&prop_lower);
    let length = known_length_property(prop_lower, "", &[], None).is_some();
    if (color || length) && value.contains('(') {
        let mut i = 0;
        while i < tokens.len() {
            if tokens[i].kind == ValueTokenKind::Function {
                let fn_start = tokens[i].span.start as usize;
                let fn_name = tokens[i]
                    .raw
                    .strip_suffix('(')
                    .unwrap_or(tokens[i].raw)
                    .to_ascii_lowercase();
                let mut depth = 1usize;
                let mut j = i + 1;
                while j < tokens.len() && depth > 0 {
                    match tokens[j].kind {
                        ValueTokenKind::Function => depth += 1,
                        _ if tokens[j].raw == "(" => depth += 1,
                        ValueTokenKind::CloseParen => depth -= 1,
                        _ => {}
                    }
                    j += 1;
                }
                let fn_end = tokens[j - 1].span.end as usize;
                let inner = &tokens[i + 1..j - 1];
                if length
                    && fn_name == "calc"
                    && !inner.is_empty()
                    && inner.iter().all(|t| {
                        t.kind == ValueTokenKind::Number
                            || matches!(t.raw, "+" | "-" | "*" | "/" | "(" | ")")
                    })
                {
                    return Some((fn_start, fn_end));
                }
                if color
                    && matches!(fn_name.as_str(), "rgb" | "rgba")
                    && inner
                        .iter()
                        .any(|t| matches!(t.kind, ValueTokenKind::Dimension { .. }))
                {
                    return Some((fn_start, fn_end));
                }
            }
            i += 1;
        }
    }
    if let Some(m) = font_or_edge_mismatch(prop_lower, &tokens) {
        return Some((m.start as usize, m.end as usize));
    }
    if known_value(prop_lower, value, &tokens, custom_units) != Some(false) {
        return None;
    }
    if let Some(bad) = tokens.iter().find(|token| {
        known_length_property(
            prop_lower,
            token.raw,
            std::slice::from_ref(token),
            custom_units,
        ) == Some(false)
    }) {
        return Some((bad.span.start as usize, bad.span.end as usize));
    }
    Some((0, value.len()))
}

/// Evaluates `var()` substitutions on `value` and returns `(range, var_functions, unknown_value)`
/// if every combination of custom property values mismatches.
fn check_var_substitutions<'a>(
    rule: &DeclarationPropertyValueNoUnknown,
    prop: &str,
    prop_lower: &str,
    value: &'a str,
    custom_props: &StylesheetCustomProperties,
    custom_units: Option<&HashSet<String>>,
) -> Option<((usize, usize), Vec<&'a str>, String)> {
    let raw_calls = find_var_calls(value);
    if raw_calls.is_empty() {
        return None;
    }
    // Resolve each referenced custom property's list of candidate values.
    let mut call_candidates: Vec<(usize, usize, String, Vec<String>)> =
        Vec::with_capacity(raw_calls.len());
    for (start, end, name) in raw_calls {
        if !name.starts_with("--") || name.len() <= 2 {
            return None;
        }
        let mut visited = HashSet::new();
        let candidates =
            resolve_custom_property_values(&name, &custom_props.substitutable, &mut visited)?;
        call_candidates.push((start, end, name, candidates));
    }
    // Generate Cartesian product of candidate values across the var() calls.
    let mut combinations: Vec<Vec<VarCall>> = vec![Vec::new()];
    for (start, end, name, candidates) in &call_candidates {
        let mut next = Vec::with_capacity(combinations.len() * candidates.len());
        for combo in &combinations {
            for cand in candidates {
                let mut extended = combo.clone();
                extended.push(VarCall {
                    start: *start,
                    end: *end,
                    name: name.clone(),
                    resolved_value: cand.clone(),
                });
                next.push(extended);
            }
        }
        combinations = next;
    }
    let reg_prop = custom_props.typed.get(prop);
    let mut first_mismatch: Option<((usize, usize), Vec<&'a str>, String)> = None;
    for substitutions in &combinations {
        let full_substituted = get_substituted_value(value, substitutions, 0, value.len(), None);
        if rule.is_prop_ignored(prop, &full_substituted) {
            return None;
        }
        // Check if a `var()` call is immediately adjacent to an identifier/unit (`var(--foo)px`),
        // which in CSS token streams does not merge into a single dimension token.
        let mut token_separated = String::new();
        let mut token_map = Vec::new();
        let mut cursor = 0usize;
        for sub in substitutions {
            if sub.start > cursor {
                let lit_start = token_separated.len();
                token_separated.push_str(&value[cursor..sub.start]);
                token_map.push((
                    (lit_start, token_separated.len()),
                    (cursor, sub.start),
                    false,
                ));
            }
            let sub_start = token_separated.len();
            token_separated.push_str(&sub.resolved_value);
            let sub_end = token_separated.len();
            token_map.push(((sub_start, sub_end), (sub.start, sub.end), true));
            if sub.end < value.len() && value.as_bytes()[sub.end].is_ascii_alphabetic() {
                token_separated.push(' ');
            }
            cursor = sub.end;
        }
        if cursor < value.len() {
            let lit_start = token_separated.len();
            token_separated.push_str(&value[cursor..]);
            token_map.push((
                (lit_start, token_separated.len()),
                (cursor, value.len()),
                false,
            ));
        }
        let Some((m_start, m_end)) =
            find_string_mismatch(prop_lower, &token_separated, reg_prop, custom_units)
        else {
            // At least one combination is valid!
            return None;
        };
        if first_mismatch.is_none() {
            let orig_range = token_map
                .iter()
                .find(|((s_start, s_end), _, _)| m_start >= *s_start && m_end <= *s_end)
                .map(|((s_start, _), orig, is_sub)| {
                    if *is_sub {
                        *orig
                    } else {
                        (orig.0 + (m_start - *s_start), orig.0 + (m_end - *s_start))
                    }
                })
                .unwrap_or((0, value.len()));
            let (mut start, mut end) = orig_range;
            if let Some(enclosing) = find_enclosing_function_range(value, start, end) {
                start = enclosing.0;
                end = enclosing.1;
            }
            let subs_in_range: Vec<VarCall> = substitutions
                .iter()
                .filter(|s| s.start >= start && s.end <= end)
                .cloned()
                .collect();
            let rep_map = Some(&custom_props.represented_syntaxes);
            let unknown_val = get_substituted_value(value, &subs_in_range, start, end, rep_map);
            let var_fns: Vec<&'a str> = subs_in_range
                .iter()
                .map(|s| &value[s.start..s.end])
                .collect();
            first_mismatch = Some(((start, end), var_fns, unknown_val));
        }
    }
    first_mismatch
}

/// Per-file cache for state that `declaration-property-value-no-unknown` needs
/// while checking every declaration.
pub(crate) struct FileState {
    has_at_property: bool,
    custom_props: Option<StylesheetCustomProperties>,
}

impl FileState {
    pub(crate) fn new(source: &str) -> Self {
        Self {
            has_at_property: contains_ascii_case_insensitive(source, b"@property"),
            custom_props: None,
        }
    }

    fn custom_properties(&mut self, source: &str) -> &StylesheetCustomProperties {
        self.custom_props
            .get_or_insert_with(|| collect_stylesheet_custom_properties(source))
    }
}

/// Whether the rule dispatcher hides this declaration from rules.
pub(crate) fn hidden_declaration(node: &AstNode<'_>) -> bool {
    let flags = node.flags();
    flags.in_at_rule_prelude()
        || flags.in_supports_decl()
        || (flags.in_declaration_value() && !flags.in_less_detached())
}

/// Fast AST-based equivalent of the raw source prefix scan for descriptor
/// declarations, falling back to the scanner only for uncommon container kinds.
fn is_descriptor_declaration_node(node: &AstNode<'_>, ctx: &LintContext<'_>) -> bool {
    let nodes = ctx.nodes();
    let Some(parent) = nodes.parent_node(node.id()) else {
        return false;
    };
    if !matches!(parent.kind(), AstKind::SimpleBlock(_)) {
        return is_descriptor_declaration(ctx.source, node.span().start);
    }
    match nodes.parent_node(parent.id()).map(AstNode::kind) {
        Some(AstKind::AtRule(at_rule)) => !in_set_ignore_case(NESTING_AT_RULES, at_rule.name.name),
        Some(
            AstKind::QualifiedRule(_)
            | AstKind::UnknownQualifiedRule(_)
            | AstKind::KeyframeBlock(_),
        ) => false,
        Some(AstKind::SassIfAtRule(_)) => true,
        _ => is_descriptor_declaration(ctx.source, node.span().start),
    }
}

impl crate::rules::CssRule for DeclarationPropertyValueNoUnknown {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(DeclarationPropertyValueNoUnknown::from_config(
            secondary_map,
        ))
    }
    fn run_once<'a>(&self, ctx: &mut crate::lint::context::LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
        let mut state = FileState::new(ctx.source);
        let nodes = ctx.nodes();
        for node in nodes.iter() {
            let AstKind::Declaration(decl) = node.kind() else {
                continue;
            };
            if hidden_declaration(node) {
                continue;
            }
            self.check_declaration_with_prop(node, decl, None, &mut state, ctx);
        }
    }
}

crate::impl_rule_runner!(DeclarationPropertyValueNoUnknown, run_once);

impl DeclarationPropertyValueNoUnknown {
    fn check_stylesheet<'a>(&self, ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        if !ast.statements.is_empty() || !contains_ascii_case_insensitive(ctx.source, b"@property")
        {
            return;
        }
        let custom_props = collect_stylesheet_custom_properties(ctx.source);
        if custom_props.typed.is_empty() {
            return;
        }
        let src = ctx.source;
        let bytes = src.as_bytes();
        let len = bytes.len();
        let mut seg_start = 0usize;
        let mut i = 0usize;
        while i <= len {
            let is_delim = if i == len {
                true
            } else {
                match bytes[i] {
                    b'\\' => {
                        i = skip_escape(src, i);
                        continue;
                    }
                    b'"' | b'\'' => {
                        i = skip_quoted(bytes, i);
                        continue;
                    }
                    b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                        i = skip_comment(bytes, i);
                        continue;
                    }
                    b'{' | b'}' | b';' => true,
                    _ => false,
                }
            };
            if is_delim {
                let seg = &src[seg_start..i];
                let trimmed = seg.trim_start();
                let decl_start = (seg_start + (seg.len() - trimmed.len())) as u32;
                if !trimmed.is_empty()
                    && !trimmed.starts_with('@')
                    && !is_descriptor_declaration(src, decl_start)
                    && let Some(colon_rel) = trimmed.find(':')
                {
                    let prop = trimmed[..colon_rel].trim();
                    if let Some(reg) = custom_props.typed.get(prop) {
                        let val_start = decl_start as usize + colon_rel + 1;
                        let raw_val = &src[val_start..i];
                        let trimmed_val = raw_val.trim();
                        if !matches_registered_syntax(reg, trimmed_val, None) {
                            let lead = raw_val.len() - raw_val.trim_start().len();
                            let s = (val_start + lead) as u32;
                            let e = if trimmed_val.is_empty() {
                                s + 1
                            } else {
                                s + trimmed_val.len() as u32
                            };
                            ctx.report(
                                self.rule_name,
                                Span { start: s, end: e },
                                self.rejected(prop, trimmed_val, &[], Some(reg.syntax.as_str())),
                            );
                        }
                    }
                }
                seg_start = i + 1;
            }
            i += 1;
        }
    }

    fn check_declaration_with_prop<'a>(
        &self,
        node: &AstNode<'_>,
        decl: &'a Declaration<'a>,
        prop_override: Option<&str>,
        state: &mut FileState,
        ctx: &mut LintContext<'a>,
    ) {
        let prop = match prop_override {
            Some(prop) => prop,
            None => {
                let Some(prop) = ident_name(&decl.name) else {
                    return;
                };
                prop
            }
        };
        if !ctx.is_standard_declaration(decl) {
            return;
        }
        if is_descriptor_declaration_node(node, ctx) {
            return;
        }
        if is_custom_property(prop) && !state.has_at_property {
            return;
        }
        let Some(span) = decl_value_or_empty_span(ctx.source, decl) else {
            return;
        };
        let value = ctx.slice(span);
        if !is_standard_syntax_value(value)
            || value.eq_ignore_ascii_case("-moz-initial")
            || !has_balanced_parens(value)
            || self.is_prop_ignored(prop, value)
        {
            return;
        }
        let source = ctx.source;
        let has_var = contains_ascii_case_insensitive(value, b"var(");
        let needs_custom_props = is_custom_property(prop) || has_var;
        let custom_props = if needs_custom_props {
            Some(state.custom_properties(source))
        } else {
            None
        };
        if is_custom_property(prop)
            && !custom_props
                .as_ref()
                .is_some_and(|cp| cp.typed.contains_key(prop))
        {
            return;
        }
        let custom_units = {
            let units = &ctx.language().syntax.all_custom_units;
            (!units.is_empty()).then(|| units.clone())
        };
        let custom_units_ref = custom_units.as_ref();
        let lower_owned;
        let lower = if prop.bytes().any(|byte| byte.is_ascii_uppercase()) {
            lower_owned = prop.to_ascii_lowercase();
            lower_owned.as_str()
        } else {
            prop
        };
        {
            let language = ctx.language();
            let property_grammar = self
                .properties_syntax
                .get(lower)
                .map(String::as_str)
                .or_else(|| language.property_grammar(prop));
            if let Some(grammar) = property_grammar {
                let extends = grammar.trim_start().starts_with('|');
                if matches_custom_grammar(
                    grammar,
                    value.trim(),
                    &self.types_syntax,
                    &language.syntax.types,
                    0,
                ) {
                    return;
                }
                if !extends {
                    ctx.report(
                        self.rule_name,
                        span,
                        self.rejected(prop, value.trim(), &[], None),
                    );
                    return;
                }
                let custom_function_argument = custom_function_argument(
                    value.trim(),
                    &self.types_syntax,
                    &language.syntax.types,
                );
                if let Some(argument) = custom_function_argument {
                    ctx.report(
                        self.rule_name,
                        span,
                        self.rejected(prop, &argument, &[], None),
                    );
                    return;
                }
            }
        }
        let registered_syntax = custom_props
            .as_ref()
            .and_then(|cp| cp.typed.get(prop))
            .map(|reg| reg.syntax.as_str());
        if has_var && let Some(cp) = &custom_props {
            if let Some(((start, end), var_fns, unknown_val)) =
                check_var_substitutions(self, prop, lower, value, cp, custom_units_ref)
            {
                let report_span = Span {
                    start: span.start + start as u32,
                    end: span.start + end as u32,
                };
                ctx.report(
                    self.rule_name,
                    report_span,
                    self.rejected(prop, &unknown_val, &var_fns, registered_syntax),
                );
            }
            return;
        }
        if let Some(reg) = custom_props.as_ref().and_then(|cp| cp.typed.get(prop)) {
            if matches_registered_syntax(reg, value, custom_units_ref) {
                return;
            }
            let (report_span, unknown_val) =
                if let Some(first) = value_tokens(ctx.source, span).next() {
                    let s = Span {
                        start: first.span.start,
                        end: span.end,
                    };
                    (s, ctx.slice(s).trim())
                } else {
                    let rest = &ctx.source[span.start as usize..];
                    let start = span.start + (rest.len() - rest.trim_start().len()) as u32;
                    (
                        Span {
                            start,
                            end: start + 1,
                        },
                        "",
                    )
                };
            ctx.report(
                self.rule_name,
                report_span,
                self.rejected(prop, unknown_val, &[], Some(reg.syntax.as_str())),
            );
            return;
        }
        let mut token_buffer = ValueTokenBuffer::new();
        token_buffer.fill(value_tokens(ctx.source, span));
        let tokens = token_buffer.as_slice();
        let typed = if ctx.syntax == Syntax::Css && !decl.value_is_raw {
            typed_mismatch(lower, decl)
        } else {
            None
        };
        let report_span =
            if let Some(mismatch) = typed.or_else(|| font_or_edge_mismatch(lower, tokens)) {
                mismatch
            } else {
                if known_value(lower, value, tokens, custom_units_ref) != Some(false) {
                    return;
                }
                if let Some(bad) = tokens.iter().find(|token| {
                    known_length_property(
                        lower,
                        token.raw,
                        std::slice::from_ref(token),
                        custom_units_ref,
                    ) == Some(false)
                }) {
                    bad.span
                } else if let Some(first) = tokens.first() {
                    Span {
                        start: first.span.start,
                        end: span.end,
                    }
                } else {
                    let rest = &ctx.source[span.start as usize..];
                    let start = span.start + (rest.len() - rest.trim_start().len()) as u32;
                    Span {
                        start,
                        end: start + 1,
                    }
                }
            };
        let unknown_val = if report_span.start >= span.end {
            ""
        } else {
            ctx.slice(report_span).trim()
        };
        ctx.report(
            self.rule_name,
            report_span,
            self.rejected(prop, unknown_val, &[], None),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::rejected_message;
    use crate::tester::{Tester, reject, reject_message, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = "declaration-property-value-no-unknown";

    #[test]
    fn stylelint_official_suite() {
        let pass = [
            "a { top: 0; }",
            "a { @starting-style { opacity: 0; } }",
            "a { @media screen { top: 0; } }",
            "a { margin: auto 10em; }",
            "a { margin-inline: calc(100% - 10px); }",
            "a { top: var(--foo); }",
            "a { --foo: red; color: var(--foo); }",
            "a { --foo: 0; --foo: red; top: var(--foo); }",
            "a { --foo: 1px 2px; padding: var(--foo); }",
            "a { --foo: initial; top: var(--foo); }",
            "a { --foo: ; top: var(--foo); }",
            "a { --foo: var(--foo); top: var(--foo); }",
            "a { color: var(); }",
            "a { top: env(titlebar-area-height); }",
            "a { line-height: random(10, 50); }",
            "a { z-index: sibling-index(); }",
            "a { opacity: progress(50, 0, 100); }",
            "a { foo: 1px; }",
            "a { --foo: 1px; }",
            "a { color: lightgrey; }",
            "a { color: lightgray; }",
            "a { color: oklch(from red l c calc(h / 2) / alpha); }",
            "a { display: -moz-inline-stack; }",
            "a { color: -moz-initial; }",
            "a { font-size: clamp(1rem, 1vw + 1rem, 3rem); }",
            "a { font-size: min(1rem, 3rem); }",
            "a { font-size: max(1rem, 3rem); }",
            "a { font-size: larger; }",
            "a { font-size: math; }",
            "a { font-family: math; }",
            "a { font: math math; }",
            "a { font: math math, math; }",
            "a { word-break: auto-phrase; }",
            "a { overflow: overlay; }",
            "a { width: min-intrinsic; }",
            "a { view-timeline: --bar x; }",
            "a { view-timeline: --qux inline 1px 2px; }",
            "a { anchor-name: --bar, --qux; }",
            "@font-face { font-weight: bolder; }",
            "a { color: ); }",
            "a { height: calc(2px + 2); }",
            "a { font-weight: bolder; }\n@font-face { font-weight: 100 200; }",
            "a { --foo: 10px; }\n@property --foo {\n\tsyntax: not-a-string;\n\tinherits: false;\n\tinitial-value: #c0ffee;\n}",
            "a { --foo: red; }\n@property --foo {\n\tsyntax: \"<color>\";\n\tinherits: false;\n\tinitial-value: #c0ffee;\n}",
            "a { --foo: 10px; }\na { --foo: 10%; }\n@property --foo {\n\tsyntax: \"<length> | <percentage>\";\n\tinherits: false;\n\tinitial-value: 10px;\n}",
            "a { --foo: bigger; }\na { --foo: BIGGER; }\n@property --foo {\n\tsyntax: \"big | bigger | BIGGER\";\n\tinherits: false;\n\tinitial-value: big;\n}",
            "a { --foo: 10px; }\na { --foo: 10px 10vh; }\n@property --foo {\n\tsyntax: \"<length>+\";\n\tinherits: false;\n\tinitial-value: 10px;\n}",
            "a { --foo: red; }\na { --foo: 10px 10vh; }\n@property --foo {\n\tsyntax: \"*\";\n\tinherits: false;\n\tinitial-value: 10px;\n}",
            "a { --foo: var(--bar); }\n@property --foo {\n\tsyntax: \"<color>\";\n\tinherits: false;\n\tinitial-value: #c0ffee;\n}",
            "@property --foo { syntax: \"<color> | <length>\"; inherits: false; initial-value: red; }\na { --foo: 1px; top: var(--foo); }",
            "@property --foo { syntax: \"<color> | <length>\"; }\na { top: var(--foo); }",
            "@property --foo { syntax: \"<custom-ident>\"; }\na { color: var(--foo); }",
            "@property --foo { syntax: \"<color\"; }\na { --foo: 1px; top: var(--foo); }",
            "a {\n\ttop: /* stylelint-disable-next-line declaration-property-value-no-unknown */\n\t\tred;\n}",
            "a { height: calc-size(auto, size); }",
            "a { width: calc-size(auto, round(up, size, 1px)); }",
            "a { height: calc-size(max-content, size + 2rem); }",
            "a { height: calc-size(calc-size(max-content, size), size + 2rem); }",
            "a { transition-timing-function: linear(0 0%, 0.999 44.8%, 0.866 58.4%, 0.998 77.2%, 1 100%) }",
            "a { container-type: scroll-state }",
            "a { inset: anchor(center) }",
            "a {\n\tbackground: linear-gradient(in hsl longer hue, red, red);\n\tbackground: radial-gradient(in hsl longer hue, red, red);\n\tbackground: conic-gradient(in hsl longer hue, red, red);\n\tbackground: repeating-linear-gradient(in hsl longer hue, red, red 50px);\n\tbackground: repeating-radial-gradient(in hsl longer hue, red, red 50px);\n\tbackground: repeating-conic-gradient(in hsl longer hue, red 0%, yellow 15%, red 33%);\n}",
            "a { appearance: base-select }",
            "a { height: calc(2px * 2); }",
            "a { height: calc(10px / 2); }",
            "a { height: calc(10px + 20px); }",
            "a { height: calc(100% - 10px); }",
            "a { height: calc(10px + 10%); }",
            "a { height: calc(2 * 3px); }",
            "a { height: calc(var(--foo) + 2); }",
            "a { height: calc(var(--foo) * 2); }",
            "a { z-index: calc(2); }",
            "a { z-index: calc(2 + 2); }",
            "a { opacity: calc(0.5 + 0.3); }",
            "a { width: min(10px, 20px); }",
            "a { width: max(10px, 20px); }",
            "a { width: clamp(10px, 50%, 100px); }",
            "a { height: calc(env(--some-var) + 10px); }",
            "a { width: round(nearest, 10px, 1px); }",
            "a { width: mod(10px, 3px); }",
            "a { width: rem(10px, 3px); }",
            "a { width: abs(-10px); }",
            "a { z-index: sign(-10); }",
            "a { width: calc(abs(10px) + max(5px, 2px)); }",
            "a { width: max(min(10px, 20px), 5px); }",
            "a { width: calc(clamp(5px, 10px, 15px) + 5px); }",
            "a { width: calc(10px * 2 / 2); }",
            "a { font-size: calc(1em + 2px); }",
            "a { line-height: calc(1.5 * 1.2); }",
            "a { flex-grow: calc(2 - 1); }",
            "a { width: hypot(3px, 4px); }",
            "a { rotate: atan2(1, 1); }",
            "a { width: calc(sqrt(4) * 1px); }",
            "a { width: calc(); }",
            "@property { syntax: \"<color>\"; }",
            "@property foo { syntax: \"<color>\"; }",
            "@font-face { src: url(\"font.woff2\"); }",
            "@counter-style thumbs { system: cyclic; }",
            "@page { margin: 1cm; }",
            "a { top: calc(0.3 * 100% + 10px); }",
            "a { top: calc(0.3 * 100vh + 15px); }",
            "a { margin-inline: calc(10px)calc(20px); }",
        ];

        let fail = [
            reject(
                "a { text-box-edge: text ex; }",
                None,
                rejected_message("text-box-edge", "ex", &[], None),
                (1, 25, 1, 27),
            ),
            reject(
                "a { text-box-trim: foo; }",
                None,
                rejected_message("text-box-trim", "foo", &[], None),
                (1, 20, 1, 23),
            ),
            reject(
                "a { text-spacing-trim: bar; }",
                None,
                rejected_message("text-spacing-trim", "bar", &[], None),
                (1, 24, 1, 27),
            ),
            reject(
                "a { text-wrap: foo; }",
                None,
                rejected_message("text-wrap", "foo", &[], None),
                (1, 16, 1, 19),
            ),
            reject(
                "a { view-timeline-name: foo; }",
                None,
                rejected_message("view-timeline-name", "foo", &[], None),
                (1, 25, 1, 28),
            ),
            reject(
                "a { view-transition-name:; }",
                None,
                rejected_message("view-transition-name", "", &[], None),
                (1, 26, 1, 27),
            ),
            reject(
                "a { anchor-name: foo; }",
                None,
                rejected_message("anchor-name", "foo", &[], None),
                (1, 18, 1, 21),
            ),
            reject(
                "a { field-sizing: bar; }",
                None,
                rejected_message("field-sizing", "bar", &[], None),
                (1, 19, 1, 22),
            ),
            reject(
                "a { top: unknown; }",
                None,
                rejected_message("top", "unknown", &[], None),
                (1, 10, 1, 17),
            ),
            reject(
                "a { height: calc-size(foo, 10px * 1.5); }",
                None,
                rejected_message("height", "calc-size(foo, 10px * 1.5)", &[], None),
                (1, 13, 1, 39),
            ),
            reject(
                "a { @media screen { top: unknown; } }",
                None,
                rejected_message("top", "unknown", &[], None),
                (1, 26, 1, 33),
            ),
            reject(
                "@keyframes foo { from { top: unknown; } }",
                None,
                rejected_message("top", "unknown", &[], None),
                (1, 30, 1, 37),
            ),
            reject(
                "a { @starting-style { padding: auto; } }",
                None,
                rejected_message("padding", "auto", &[], None),
                (1, 32, 1, 36),
            ),
            reject(
                "a { top: red; }",
                None,
                rejected_message("top", "red", &[], None),
                (1, 10, 1, 13),
            ),
            reject(
                "a {\n\t\t\t\ttop: /* a comment */\n\t\t\t\t\tred;\n\t\t\t}",
                None,
                rejected_message("top", "red", &[], None),
                (3, 6, 3, 9),
            ),
            reject(
                "a { color: ; }",
                None,
                rejected_message("color", "", &[], None),
                (1, 12, 1, 13),
            ),
            reject(
                "a { padding: auto; }",
                None,
                rejected_message("padding", "auto", &[], None),
                (1, 14, 1, 18),
            ),
            reject(
                "a { display: fixed }",
                None,
                rejected_message("display", "fixed", &[], None),
                (1, 14, 1, 19),
            ),
            reject(
                "a { transition: background-color 0.6s ease-in-out 0; }",
                None,
                rejected_message("transition", "0", &[], None),
                (1, 51, 1, 52),
            ),
            reject(
                "a { margin-top: \"10px\"; }",
                None,
                rejected_message("margin-top", "\"10px\"", &[], None),
                (1, 17, 1, 23),
            ),
            reject(
                "a { color: greem; }",
                None,
                rejected_message("color", "greem", &[], None),
                (1, 12, 1, 17),
            ),
            reject(
                "a { color: random(10, 50); }",
                None,
                rejected_message("color", "random(10, 50)", &[], None),
                (1, 12, 1, 26),
            ),
            reject(
                "a { color: min(1px, 2%); }",
                None,
                rejected_message("color", "min(1px, 2%)", &[], None),
                (1, 12, 1, 24),
            ),
            reject(
                "a { --foo: 10px; }\n@property --foo {\n\tsyntax: \"<color>\";\n\tinherits: false;\n\tinitial-value: #c0ffee;\n}",
                None,
                rejected_message("--foo", "10px", &[], Some("<color>")),
                (1, 12, 1, 16),
            ),
            reject(
                "a { font-family: \"Foo\" serif; }",
                None,
                rejected_message("font-family", "serif", &[], None),
                (1, 24, 1, 29),
            ),
            reject(
                "a { font-family: \"Foo\"  serif; }",
                None,
                rejected_message("font-family", "serif", &[], None),
                (1, 25, 1, 30),
            ),
            reject(
                "a { font-family: serif sans-serif; }",
                None,
                rejected_message("font-family", "sans-serif", &[], None),
                (1, 24, 1, 34),
            ),
            reject(
                "a { font-family: math math; }",
                None,
                rejected_message("font-family", "math", &[], None),
                (1, 23, 1, 27),
            ),
            reject(
                "a { font: serif; }",
                None,
                rejected_message("font", "serif", &[], None),
                (1, 11, 1, 16),
            ),
            reject(
                "a { font: math; }",
                None,
                rejected_message("font", "", &[], None),
                (1, 15, 1, 16),
            ),
            reject(
                "a { color: rgb(67 67 67 70%); }",
                None,
                rejected_message("color", "rgb(67 67 67 70%)", &[], None),
                (1, 12, 1, 29),
            ),
            reject(
                "a { box-shadow: 0 4px 8px 0 rgba(#ff611d, 0.5); }",
                None,
                rejected_message("box-shadow", "rgba(#ff611d, 0.5)", &[], None),
                (1, 29, 1, 47),
            ),
            reject(
                "a { color: hsl(#ff611d, 50%, 50%); }",
                None,
                rejected_message("color", "hsl(#ff611d, 50%, 50%)", &[], None),
                (1, 12, 1, 34),
            ),
            reject(
                "a { background-color: color-mix(in unknown, red, blue); }",
                None,
                rejected_message(
                    "background-color",
                    "color-mix(in unknown, red, blue)",
                    &[],
                    None,
                ),
                (1, 23, 1, 55),
            ),
            reject(
                "a { background: rgba(255, 255); }",
                None,
                rejected_message("background", "rgba(255, 255)", &[], None),
                (1, 17, 1, 31),
            ),
            reject(
                "a { color: rgb(from red, r, g, b); }",
                None,
                rejected_message("color", "rgb(from red, r, g, b)", &[], None),
                (1, 12, 1, 34),
            ),
            reject(
                "a { color: rgb(from red l c h); }",
                None,
                rejected_message("color", "rgb(from red l c h)", &[], None),
                (1, 12, 1, 31),
            ),
            reject(
                "a { height: calc(2); }",
                None,
                rejected_message("height", "calc(2)", &[], None),
                (1, 13, 1, 20),
            ),
            reject(
                "a { height: calc(2 + 2); }",
                None,
                rejected_message("height", "calc(2 + 2)", &[], None),
                (1, 13, 1, 24),
            ),
            reject(
                "a { height: calc(2 * 2); }",
                None,
                rejected_message("height", "calc(2 * 2)", &[], None),
                (1, 13, 1, 24),
            ),
            reject(
                "a { margin-inline: calc(3px - 1px) calc(3 - 1); }",
                None,
                rejected_message("margin-inline", "calc(3 - 1)", &[], None),
                (1, 36, 1, 47),
            ),
            reject_warnings(
                "a { --foo: red; top: var(--foo); left: var(--foo); }",
                None,
                vec![
                    (
                        rejected_message("top", "red", &["var(--foo)"], None),
                        (1, 22, 1, 32),
                    ),
                    (
                        rejected_message("left", "red", &["var(--foo)"], None),
                        (1, 40, 1, 50),
                    ),
                ],
            ),
            reject(
                "a { --foo: red; --foo: blue; top: var(--foo); }",
                None,
                rejected_message("top", "blue", &["var(--foo)"], None),
                (1, 35, 1, 45),
            ),
            reject(
                "a { --foo: var(--bar); --bar: red; top: var(--foo); }",
                None,
                rejected_message("top", "red", &["var(--foo)"], None),
                (1, 41, 1, 51),
            ),
            reject(
                "a { --foo: 1px; --bar: 0; color: rgb(var(--foo) var(--bar) 0); }",
                None,
                rejected_message("color", "rgb(1px 0 0)", &["var(--foo)", "var(--bar)"], None),
                (1, 34, 1, 62),
            ),
            reject(
                "a { --foo: 2; top: calc(var(--foo) * 2); }",
                None,
                rejected_message("top", "calc(2 * 2)", &["var(--foo)"], None),
                (1, 20, 1, 40),
            ),
            reject(
                "a { --foo: 0; top: var(--foo) red; }",
                None,
                rejected_message("top", "red", &[], None),
                (1, 31, 1, 34),
            ),
            reject(
                "a { --foo: 1px 2px; top: var(--foo); }",
                None,
                rejected_message("top", "1px 2px", &["var(--foo)"], None),
                (1, 26, 1, 36),
            ),
            reject(
                "a { --foo: 1; top: var(--foo)px; }",
                None,
                rejected_message("top", "1", &["var(--foo)"], None),
                (1, 20, 1, 30),
            ),
            reject(
                "a { --foo: red; top: VAR(--foo); }",
                None,
                rejected_message("top", "red", &["VAR(--foo)"], None),
                (1, 22, 1, 32),
            ),
            reject(
                "a { --foo: red; top: var(--foo, 0); }",
                None,
                rejected_message("top", "red", &["var(--foo, 0)"], None),
                (1, 22, 1, 35),
            ),
            reject(
                "@property --foo { syntax: \"<color>\"; inherits: false; initial-value: red; }\na { top: var(--foo); }",
                None,
                rejected_message("top", "red", &["var(--foo)"], None),
                (2, 10, 2, 20),
            ),
            reject(
                "@property --foo { syntax: \"<color>\"; inherits: false; initial-value: red; }\na { --bar: 1px; --foo: var(--bar); }",
                None,
                rejected_message("--foo", "1px", &["var(--bar)"], Some("<color>")),
                (2, 24, 2, 34),
            ),
            reject_warnings(
                "@property --foo { syntax: \"<color>\"; inherits: false; initial-value: red; }\na { --foo: 1px; top: var(--foo); }",
                None,
                vec![
                    (
                        rejected_message("--foo", "1px", &[], Some("<color>")),
                        (2, 12, 2, 15),
                    ),
                    (
                        rejected_message("top", "red", &["var(--foo)"], None),
                        (2, 22, 2, 32),
                    ),
                ],
            ),
            reject_warnings(
                "@property --foo { syntax: \"<color>\"; inherits: false; initial-value: red; }\na { --foo: ; top: var(--foo); }",
                None,
                vec![
                    (
                        rejected_message("--foo", "", &[], Some("<color>")),
                        (2, 12, 2, 13),
                    ),
                    (
                        rejected_message("top", "red", &["var(--foo)"], None),
                        (2, 19, 2, 29),
                    ),
                ],
            ),
            reject(
                "@property --foo { syntax: \"<color>\"; }\na { top: var(--foo); }",
                None,
                rejected_message("top", "<color>", &["var(--foo)"], None),
                (2, 10, 2, 20),
            ),
            reject_warnings(
                "@property --foo { syntax: \"<color>\"; }\na { --foo: 1px; top: var(--foo); }",
                None,
                vec![
                    (
                        rejected_message("--foo", "1px", &[], Some("<color>")),
                        (2, 12, 2, 15),
                    ),
                    (
                        rejected_message("top", "<color>", &["var(--foo)"], None),
                        (2, 22, 2, 32),
                    ),
                ],
            ),
            reject(
                "@property --foo { syntax: \"<color> | <length>\"; }\na { --foo: red; top: var(--foo); }",
                None,
                rejected_message("top", "red", &["var(--foo)"], None),
                (2, 22, 2, 32),
            ),
            reject(
                "@property --foo { syntax: \"<color> | <image>\"; }\na { top: var(--foo); }",
                None,
                rejected_message("top", "<color> | <image>", &["var(--foo)"], None),
                (2, 10, 2, 20),
            ),
            reject(
                "@property --foo { syntax: \"<color>+\"; }\na { top: var(--foo); }",
                None,
                rejected_message("top", "<color>+", &["var(--foo)"], None),
                (2, 10, 2, 20),
            ),
            reject(
                "@property --foo { syntax: \"auto\"; }\na { color: var(--foo); }",
                None,
                rejected_message("color", "auto", &["var(--foo)"], None),
                (2, 12, 2, 22),
            ),
            reject(
                "@property --foo { syntax: \"<length>\"; }\n@property --bar { syntax: \"<color>\"; }\na { --bar: var(--foo); }",
                None,
                rejected_message("--bar", "<length>", &["var(--foo)"], Some("<color>")),
                (3, 12, 3, 22),
            ),
            reject(
                "@property --foo, --bar { syntax: \"<color>\"; }\na { --bar: 1px; }",
                None,
                rejected_message("--bar", "1px", &[], Some("<color>")),
                (2, 12, 2, 15),
            ),
        ];

        Tester::new(RULE_NAME, json!(true), pass, fail).test();
    }

    #[test]
    fn stylelint_ignore_properties() {
        let pass = [
            "a { top: 0; }",
            "a { top: red; }",
            "a { padding: auto; }",
            "a { margin: 10px --foo; }",
            "a { --bar: auto; padding: var(--bar); }",
        ];
        let fail = [
            reject(
                "a { color: 1; }",
                None,
                rejected_message("color", "1", &[], None),
                (1, 12, 1, 13),
            ),
            reject(
                "a { padding-left: auto; }",
                None,
                rejected_message("padding-left", "auto", &[], None),
                (1, 19, 1, 23),
            ),
            reject(
                "a { padding: 10px --bar; }",
                None,
                rejected_message("padding", "--bar", &[], None),
                (1, 19, 1, 24),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([
                true,
                {
                    "ignoreProperties": {
                        "top": "/.+/",
                        "padding": ["auto"],
                        "/.+/": "/--foo/",
                    }
                }
            ]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_scss_syntax() {
        let pass = [
            "a { $foo: bar; }",
            "a { top: #{foo}; }",
            "a {\n\ttop: #{\n\t\tfoo\n\t};\n}",
        ];
        Tester::new(RULE_NAME, json!(true), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn default_config() {
        let pass = [
            "a { color: red; }",
            "a { text-wrap: balance; }",
            "a { view-transition-name: --x; }",
            "a { view-transition-name: none; }",
            "a { width: calc(100% - 10px); }",
            "a { margin: auto 10em; }",
            "a { color: var(--color); }",
            "a { position-anchor: var(--anchor); }",
            "a { overflow: overlay; }",
            "a { display: inline flex; }",
            "a { display: -moz-inline-stack; }",
            "a { padding-top: 0; }",
            "a { padding: 0 2px; }",
            "a { width: min-content; }",
            "a { border-color: red #fff blue green; }",
            "a { scrollbar-color: red blue; }",
        ];
        let fail = [
            reject_message(
                "a { text-wrap: foo; }",
                None,
                "Unknown value \"foo\" for property \"text-wrap\"",
            ),
            reject_message(
                "a { view-timeline-name: foo; }",
                None,
                "Unknown value \"foo\" for property \"view-timeline-name\"",
            ),
            reject_message(
                "a { text-spacing-trim: bar; }",
                None,
                "Unknown value \"bar\" for property \"text-spacing-trim\"",
            ),
            reject_message(
                "a { top: red; }",
                None,
                "Unknown value \"red\" for property \"top\"",
            ),
            reject_message(
                "a { color: greem; }",
                None,
                "Unknown value \"greem\" for property \"color\"",
            ),
            reject_message(
                "a { display: fixed; }",
                None,
                "Unknown value \"fixed\" for property \"display\"",
            ),
            reject_message(
                "a { padding-top: auto; }",
                None,
                "Unknown value \"auto\" for property \"padding-top\"",
            ),
            reject_message(
                "a { scrollbar-color: red; }",
                None,
                "Unknown value \"red\" for property \"scrollbar-color\"",
            ),
        ];
        Tester::new(RULE_NAME, json!(true), pass, fail).test();
    }
    #[test]
    fn ignores_only_matching_property_value_pairs() {
        Tester::new(
            RULE_NAME,
            json!([true, {"ignoreProperties": {
                "top": "/.+/",
                "padding": ["auto"],
                "/^margin/": "/^10px --foo$/"
            }}]),
            ["a { top: red; padding: auto !important; margin: 10px --foo; }"],
            [
                reject_message(
                    "a { padding-left: auto; }",
                    None,
                    "Unknown value \"auto\" for property \"padding-left\"",
                ),
                reject_message(
                    "a { padding: auto 1px; }",
                    None,
                    "Unknown value \"auto\" for property \"padding\"",
                ),
                reject_message(
                    "a { TOP: red; }",
                    None,
                    "Unknown value \"red\" for property \"TOP\"",
                ),
            ],
        )
        .test();
    }
    #[test]
    fn checks_function_types_and_argument_structure() {
        let pass = [
            "a { height: calc(2px * 2); width: calc-size(auto, size); }",
            "a { height: calc(var(--factor) * 2px); color: rgb(var(--channels)); }",
            "a { color: rgb(from red r g b / alpha); background: rgba(0, 0, 0, .5); }",
            "a { transition: opacity 1s ease 0s; }",
        ];
        let fail = [
            reject(
                "a { margin-inline: calc(3px - 1px) calc(3 - 1); }",
                None,
                "Unknown value \"calc(3 - 1)\" for property \"margin-inline\"",
                (1, 36, 1, 47),
            ),
            reject_message(
                "a { height: calc-size(foo, 10px * 1.5); }",
                None,
                "Unknown value \"calc-size(foo, 10px * 1.5)\" for property \"height\"",
            ),
            reject_message(
                "a { color: min(1px, 2%); }",
                None,
                "Unknown value \"min(1px, 2%)\" for property \"color\"",
            ),
            reject(
                "a { color: rgb(67 67 67 70%); }",
                None,
                "Unknown value \"rgb(67 67 67 70%)\" for property \"color\"",
                (1, 12, 1, 29),
            ),
            reject_message(
                "a { color: rgb(from red l c h); }",
                None,
                "Unknown value \"rgb(from red l c h)\" for property \"color\"",
            ),
            reject_message(
                "a { transition: opacity 1s ease 0; }",
                None,
                "Unknown value \"0\" for property \"transition\"",
            ),
        ];
        Tester::new(RULE_NAME, json!(true), pass, fail).test();
    }
    #[test]
    fn checks_font_boundaries_and_skips_legacy_keywords() {
        let pass = [
            "a { color: -moz-initial; font-size: math; }",
            "a { font-family: Fancy Serif Black, \"Foo\", serif; font: math math; }",
        ];
        let fail = [
            reject(
                "a { font-family: \"Foo\" serif; }",
                None,
                "Unknown value \"serif\" for property \"font-family\"",
                (1, 24, 1, 29),
            ),
            reject(
                "a { font: math; }",
                None,
                "Unknown value \"\" for property \"font\"",
                (1, 15, 1, 16),
            ),
        ];
        Tester::new(RULE_NAME, json!(true), pass, fail).test();
        Tester::new(RULE_NAME, json!(true), ["a { top: #{foo}; }"], [])
            .with_custom_syntax("postcss-scss")
            .test();
    }
    #[test]
    fn reports_the_mismatching_part_of_the_value() {
        let fail = [
            reject(
                "a {\n\ttop: /* a comment */\n\t\tred;\n}",
                None,
                "Unknown value \"red\" for property \"top\"",
                (3, 3, 3, 6),
            ),
            reject(
                "a { color: ; }",
                None,
                "Unknown value \"\" for property \"color\"",
                (1, 12, 1, 13),
            ),
            reject(
                "a { padding: 10px --bar; }",
                None,
                "Unknown value \"--bar\" for property \"padding\"",
                (1, 19, 1, 24),
            ),
        ];
        Tester::new(RULE_NAME, json!(true), [], fail).test();
    }
}
