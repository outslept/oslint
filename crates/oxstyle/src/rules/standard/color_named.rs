//! Requires or disallows named colors (`color-named`).
//!
//! # Checked constructs
//!
//! 1. **Declaration values** (including SCSS variable declarations): word and function nodes
//!    are walked like `postcss-value-parser`'s `walk`. Properties in
//!    `acceptCustomIdentsProperties` (`animation`, `font-family`, `grid-area`, ...) are skipped
//!    because color keywords may be custom identifiers there.
//! 2. **`"never"`**: reports a standard-syntax word that is a CSS named color keyword
//!    (`transparent` and `currentcolor` are not in the set).
//! 3. **`"always-where-possible"`**: reports hex words and `rgb()/rgba()/hsl()/hsla()/hwb()/
//!    gray()/lab()/lch()` calls that are opaque and equal to a named color (`colord` semantics).
//! 4. **Ignored**: comments, strings, preprocessor variables and interpolations, parenthesized
//!    lists/maps, and functions skipped by `ignore: ["inside-function"]` or `ignoreFunctions`.

use memchr::memchr2;
use oxc_css_parser::Span;
use serde_json::Value;

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        ast::{decl_value_span, sass_variable_value_span},
        options::{OptionMatcher, options_matches, parse_option_matchers, secondary_has_flag},
        scan::{ValueNode, parse_declaration_value_nodes},
        syntax::{is_standard_syntax_function, is_standard_syntax_value},
    },
};

/// Primary option of [`ColorNamed`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Disallow named colors (`"never"`).
    Never,
    /// Require a named color when an exact named equivalent exists (`"always-where-possible"`).
    AlwaysWherePossible,
}

crate::define_oxstyle_rule! {
    /// Require or disallow named colors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/color-named>
    ///
    /// ### What it does
    ///
    /// Enforces either avoiding CSS named color keywords (`"never"`) or using a named color in
    /// place of an equivalent hex color or color function (`"always-where-possible"`), with
    /// optional `ignore`, `ignoreProperties` and `ignoreFunctions` filters.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. CSS has a fixed set of
    /// [named colors](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Values/named-color),
    /// e.g. `black` for `#000`. Choose one for consistency.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: #000; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: black; }
    /// ```
    "color-named", style,
    short_description = "Require or disallow named colors.";
    #[derive(Debug, Clone)]
    pub struct ColorNamed {
        /// Configured primary mode.
        mode: Mode,
        /// `ignore: ["inside-function"]`.
        ignore_inside_function: bool,
        /// Matchers from `ignoreProperties`.
        ignore_properties: Vec<OptionMatcher>,
        /// Matchers from `ignoreFunctions`.
        ignore_functions: Vec<OptionMatcher>,
    }
}

impl ColorNamed {
    /// Message for `"always-where-possible"`.
    fn expected_message(actual: &str, expected: &str) -> String {
        format!("Expected \"{actual}\" to be \"{expected}\"")
    }

    /// Message for `"never"`.
    fn rejected_message(keyword: &str) -> String {
        format!("Disallowed named color \"{keyword}\"")
    }

    /// Walks value nodes like `postcss-value-parser`'s `.walk()`: returning "skip" for a
    /// function skips its whole subtree, a non-standard function *value* does not.
    fn walk<'a>(&self, nodes: &[ValueNode], raw: &str, base: u32, ctx: &mut LintContext<'a>) {
        for node in nodes {
            match node {
                ValueNode::Word { start, end } => {
                    self.check_word(&raw[*start..*end], span_at(base, *start, *end), ctx);
                }
                ValueNode::Function {
                    name_start,
                    name_end,
                    full_start,
                    full_end,
                    children,
                } => {
                    let name = &raw[*name_start..*name_end];
                    if self.ignore_inside_function
                        || options_matches(&self.ignore_functions, name)
                        || name.is_empty()
                        || !is_standard_syntax_function(name)
                    {
                        continue;
                    }
                    if self.mode == Mode::AlwaysWherePossible
                        && is_colord_function(name)
                        && is_standard_syntax_value(name)
                    {
                        self.check_function(
                            &raw[*full_start..*full_end],
                            span_at(base, *full_start, *full_end),
                            ctx,
                        );
                    }
                    self.walk(children, raw, base, ctx);
                }
            }
        }
    }

    fn check_word<'a>(&self, word: &str, span: Span, ctx: &mut LintContext<'a>) {
        if !is_standard_syntax_value(word) {
            return;
        }
        match self.mode {
            Mode::Never => {
                if is_named_color_bytes(word.as_bytes()) {
                    ctx.report(Self::NAME, span, Self::rejected_message(word));
                }
            }
            Mode::AlwaysWherePossible => {
                if word.starts_with('#')
                    && let Some(name) = parse_color_string(word).and_then(rgba_to_name)
                {
                    ctx.report(Self::NAME, span, Self::expected_message(word, name));
                }
            }
        }
    }

    fn check_function<'a>(&self, raw_call: &str, span: Span, ctx: &mut LintContext<'a>) {
        let color_string = normalize_color_function_string(raw_call);
        if let Some(name) = parse_color_string(&color_string).and_then(rgba_to_name) {
            ctx.report(
                Self::NAME,
                span,
                Self::expected_message(&color_string, name),
            );
        }
    }
}

impl CssRule for ColorNamed {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let mode = match primary?.as_str()? {
            "never" => Mode::Never,
            "always-where-possible" => Mode::AlwaysWherePossible,
            _ => return None,
        };
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            mode,
            ignore_inside_function: secondary_has_flag(secondary, "ignore", "inside-function"),
            ignore_properties: parse_option_matchers(secondary, "ignoreProperties"),
            ignore_functions: parse_option_matchers(secondary, "ignoreFunctions"),
        })
    }

    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        match self.mode {
            Mode::Never => true,
            Mode::AlwaysWherePossible => memchr2(b'#', b'(', ctx.source.as_bytes()).is_some(),
        }
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        let (decl_start, value_span) = match node.kind() {
            AstKind::Declaration(decl) => (decl.span.start, decl_value_span(source, decl)),
            AstKind::SassVariableDeclaration(decl) => {
                (decl.span.start, sass_variable_value_span(source, decl))
            }
            _ => return,
        };
        let Some(value_span) = value_span else { return };
        let value = &source[value_span.start as usize..value_span.end as usize];
        let may_match = match self.mode {
            Mode::Never => may_include_named_color(value),
            Mode::AlwaysWherePossible => memchr2(b'#', b'(', value.as_bytes()).is_some(),
        };
        if !may_match {
            return;
        }
        let property = property_name(&source[decl_start as usize..value_span.start as usize]);
        if accepts_custom_idents(property) || options_matches(&self.ignore_properties, property) {
            return;
        }
        let nodes = parse_declaration_value_nodes(value);
        self.walk(&nodes, value, value_span.start, ctx);
    }
}

crate::impl_rule_runner!(ColorNamed, run = [Declaration, SassVariableDeclaration]);

/// Builds an absolute span from value-relative offsets.
fn span_at(base: u32, start: usize, end: usize) -> Span {
    Span {
        start: base + start as u32,
        end: base + end as u32,
    }
}

/// Returns the property name: the declaration text before the first `:`.
fn property_name(head: &str) -> &str {
    head.find(':').map_or(head, |colon| &head[..colon]).trim()
}

/// Returns `true` if `prop` is in Stylelint's `acceptCustomIdentsProperties` (exact match).
fn accepts_custom_idents(prop: &str) -> bool {
    matches!(
        prop,
        "animation"
            | "animation-name"
            | "counter-increment"
            | "counter-reset"
            | "counter-set"
            | "font"
            | "font-family"
            | "grid-area"
            | "grid-column"
            | "grid-column-end"
            | "grid-column-start"
            | "grid-row"
            | "grid-row-end"
            | "grid-row-start"
            | "list-style"
            | "list-style-type"
            | "transition"
            | "transition-property"
            | "view-transition-name"
            | "will-change"
    )
}

/// ASCII-lowercases `word` into `buf` without allocating; `None` if it does not fit.
fn lowercase_in<'b>(word: &[u8], buf: &'b mut [u8; 24]) -> Option<&'b str> {
    let out = buf.get_mut(..word.len())?;
    out.copy_from_slice(word);
    out.make_ascii_lowercase();
    std::str::from_utf8(out).ok()
}

/// Case-insensitive lookup in the named color keyword set, allocation-free.
fn is_named_color_bytes(word: &[u8]) -> bool {
    let mut buf = [0u8; 24];
    lowercase_in(word, &mut buf).is_some_and(is_named_color)
}

/// Returns `true` for the functions the `colord` port understands.
fn is_colord_function(name: &str) -> bool {
    let mut buf = [0u8; 24];
    lowercase_in(name.as_bytes(), &mut buf).is_some_and(|lower| {
        matches!(
            lower,
            "rgb" | "rgba" | "hsl" | "hsla" | "hwb" | "gray" | "lab" | "lch"
        )
    })
}

/// Cheap prefilter for `"never"`: some run of ASCII letters is a named color keyword.
fn may_include_named_color(value: &str) -> bool {
    value
        .as_bytes()
        .split(|b| !b.is_ascii_alphabetic())
        .any(|run| (3..=20).contains(&run.len()) && is_named_color_bytes(run))
}

/// JavaScript `\s` restricted to ASCII.
fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r')
}

fn is_delimiter(byte: u8) -> bool {
    matches!(byte, b',' | b'/' | b'(' | b')')
}

/// Equivalent of `.replace(/\s*([,/()])\s*/g, '$1').replace(/\s{2,}/g, ' ')`.
fn normalize_color_function_string(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while i < bytes.len() {
        if is_space(bytes[i]) {
            let run_start = i;
            while i < bytes.len() && is_space(bytes[i]) {
                i += 1;
            }
            match bytes.get(i) {
                Some(&next) if is_delimiter(next) => {}
                _ if i - run_start >= 2 => out.push(' '),
                _ => out.push(char::from(bytes[run_start])),
            }
        } else if is_delimiter(bytes[i]) {
            out.push(char::from(bytes[i]));
            i += 1;
            while i < bytes.len() && is_space(bytes[i]) {
                i += 1;
            }
        } else {
            let run_start = i;
            while i < bytes.len() && !is_space(bytes[i]) && !is_delimiter(bytes[i]) {
                i += 1;
            }
            out.push_str(&raw[run_start..i]);
        }
    }
    out
}

/// An sRGB color with 8-bit channels and `[0.0, 1.0]` alpha.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rgba {
    r: u8,
    g: u8,
    b: u8,
    a: f64,
}

#[cfg(test)]
impl Rgba {
    /// Formats this `Rgba` color as a lowercase hex string (`#rrggbb` or `#rrggbbaa`),
    /// matching `colord(input).toHex()`.
    #[must_use]
    fn to_hex(self) -> String {
        let alpha_u8 = (self.a * 255.0).round().clamp(0.0, 255.0) as u8;
        if alpha_u8 == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!(
                "#{:02x}{:02x}{:02x}{:02x}",
                self.r, self.g, self.b, alpha_u8
            )
        }
    }
}

/// Parses a hex or function color string into an RGBA color.
#[must_use]
fn parse_color_string(input: &str) -> Option<Rgba> {
    let s = input.trim();
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex_color(hex);
    }
    let open_paren = s.find('(')?;
    if !s.ends_with(')') {
        return None;
    }
    let func_name = s[..open_paren].to_ascii_lowercase();
    let args = s[open_paren + 1..s.len() - 1].trim();
    match func_name.as_str() {
        "rgb" | "rgba" => parse_rgb_function(args),
        "hsl" | "hsla" => parse_hsl_function(args),
        "hwb" => parse_hwb_function(args),
        "gray" => parse_gray_function(args),
        "lab" => parse_lab_function(args),
        "lch" => parse_lch_function(args),
        _ => None,
    }
}

/// Parses a 3-, 4-, 6-, or 8-digit hexadecimal color (without the leading `#`).
#[must_use]
fn parse_hex_color(hex: &str) -> Option<Rgba> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            Some(Rgba { r, g, b, a: 1.0 })
        }
        4 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            let a = u8::from_str_radix(&hex[3..4], 16).ok()? * 17;
            Some(Rgba {
                r,
                g,
                b,
                a: round_2((a as f64) / 255.0),
            })
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Rgba { r, g, b, a: 1.0 })
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(Rgba {
                r,
                g,
                b,
                a: round_2((a as f64) / 255.0),
            })
        }
        _ => None,
    }
}

/// Rounds a floating-point value to 2 decimal places (`colord`'s `round(n, 2)`).
#[inline]
#[must_use]
fn round_2(n: f64) -> f64 {
    (n * 100.0).round() / 100.0
}

/// Splits 3-channel color function arguments into `(channels, optional_alpha, is_comma_syntax)`.
#[must_use]
fn split_func_args(args: &str) -> Option<(Vec<&str>, Option<&str>, bool)> {
    if args.contains(',') {
        if args.contains('/') {
            return None;
        }
        let parts: Vec<&str> = args.split(',').map(str::trim).collect();
        if parts.iter().any(|p| p.is_empty()) {
            return None;
        }
        match parts.len() {
            3 => Some((vec![parts[0], parts[1], parts[2]], None, true)),
            4 => Some((vec![parts[0], parts[1], parts[2]], Some(parts[3]), true)),
            _ => None,
        }
    } else if let Some((left, right)) = args.split_once('/') {
        if right.contains('/') {
            return None;
        }
        let channels: Vec<&str> = left.split_whitespace().collect();
        let alpha = right.trim();
        if channels.len() != 3 || alpha.is_empty() {
            return None;
        }
        Some((channels, Some(alpha), false))
    } else {
        let channels: Vec<&str> = args.split_whitespace().collect();
        if channels.len() != 3 {
            return None;
        }
        Some((channels, None, false))
    }
}

/// Returns `true` if `s` matches a standard CSS decimal number `[+-]?\d*\.?\d+` with at least one digit.
#[must_use]
fn is_css_number(s: &str) -> bool {
    let s = s.strip_prefix(['+', '-']).unwrap_or(s);
    if s.is_empty() {
        return false;
    }
    let mut saw_digit = false;
    let mut saw_dot = false;
    for b in s.bytes() {
        if b.is_ascii_digit() {
            saw_digit = true;
        } else if b == b'.' && !saw_dot {
            saw_dot = true;
        } else {
            return false;
        }
    }
    saw_digit
}

/// Parses a CSS number or percentage token, returning `(value, is_percentage)`.
#[must_use]
fn parse_number_or_percent(s: &str) -> Option<(f64, bool)> {
    let s = s.trim();
    if let Some(num_str) = s.strip_suffix('%') {
        if !is_css_number(num_str) {
            return None;
        }
        let val = num_str.parse::<f64>().ok()?;
        Some((val, true))
    } else {
        if !is_css_number(s) {
            return None;
        }
        let val = s.parse::<f64>().ok()?;
        Some((val, false))
    }
}

/// Parses an optional alpha channel argument into `[0.0, 1.0]`.
#[must_use]
fn parse_alpha_value(alpha_opt: Option<&str>) -> Option<f64> {
    let Some(a_str) = alpha_opt else {
        return Some(1.0);
    };
    let (val, is_pct) = parse_number_or_percent(a_str)?;
    let a = if is_pct { val / 100.0 } else { val };
    Some(a.clamp(0.0, 1.0))
}

/// Parses a CSS angle token (`deg`, `grad`, `rad`, `turn`, or unitless degrees) into `[0.0, 360.0)`.
#[must_use]
fn parse_angle_degrees(s: &str) -> Option<f64> {
    let s = s.trim().to_ascii_lowercase();
    let (num_str, factor) = if let Some(v) = s.strip_suffix("deg") {
        (v, 1.0)
    } else if let Some(v) = s.strip_suffix("grad") {
        (v, 0.9)
    } else if let Some(v) = s.strip_suffix("rad") {
        (v, 180.0 / std::f64::consts::PI)
    } else if let Some(v) = s.strip_suffix("turn") {
        (v, 360.0)
    } else {
        (s.as_str(), 1.0)
    };
    if !is_css_number(num_str) {
        return None;
    }
    let val = num_str.parse::<f64>().ok()?;
    Some((val * factor).rem_euclid(360.0))
}

/// Parses `rgb(...)` and `rgba(...)` arguments.
#[must_use]
fn parse_rgb_function(args: &str) -> Option<Rgba> {
    let (channels, alpha_opt, _) = split_func_args(args)?;
    let (r_val, r_pct) = parse_number_or_percent(channels[0])?;
    let (g_val, g_pct) = parse_number_or_percent(channels[1])?;
    let (b_val, b_pct) = parse_number_or_percent(channels[2])?;
    if r_pct != g_pct || g_pct != b_pct {
        return None;
    }
    let to_u8 = |v: f64| -> u8 {
        let scaled = if r_pct { v * 2.55 } else { v };
        scaled.round().clamp(0.0, 255.0) as u8
    };
    let a = parse_alpha_value(alpha_opt)?;
    Some(Rgba {
        r: to_u8(r_val),
        g: to_u8(g_val),
        b: to_u8(b_val),
        a,
    })
}

/// Parses `hsl(...)` and `hsla(...)` arguments.
#[must_use]
fn parse_hsl_function(args: &str) -> Option<Rgba> {
    let (channels, alpha_opt, _) = split_func_args(args)?;
    let h = parse_angle_degrees(channels[0])?;
    let (s_val, s_pct) = parse_number_or_percent(channels[1])?;
    let (l_val, l_pct) = parse_number_or_percent(channels[2])?;
    if !s_pct || !l_pct {
        return None;
    }
    let a = parse_alpha_value(alpha_opt)?;
    let (r, g, b) = hsl_to_rgb(
        h,
        s_val.clamp(0.0, 100.0) / 100.0,
        l_val.clamp(0.0, 100.0) / 100.0,
    );
    Some(Rgba { r, g, b, a })
}

/// Converts normalized HSL (`h` in `[0, 360)`, `s` and `l` in `[0, 1]`) to 8-bit sRGB.
#[must_use]
fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    (
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

/// Parses `hwb(...)` arguments (both modern space-separated and legacy comma-separated syntax).
#[must_use]
fn parse_hwb_function(args: &str) -> Option<Rgba> {
    let (channels, alpha_opt, _) = split_func_args(args)?;
    let h = parse_angle_degrees(channels[0])?;
    let (w_val, w_pct) = parse_number_or_percent(channels[1])?;
    let (b_val, b_pct) = parse_number_or_percent(channels[2])?;
    if !w_pct || !b_pct {
        return None;
    }
    let a = parse_alpha_value(alpha_opt)?;
    let mut w = w_val.clamp(0.0, 100.0) / 100.0;
    let mut bl = b_val.clamp(0.0, 100.0) / 100.0;
    if w + bl > 1.0 {
        let sum = w + bl;
        w /= sum;
        bl /= sum;
    }
    let (r0, g0, b0) = hsl_to_rgb(h, 1.0, 0.5);
    let conv = |ch: u8| -> u8 {
        let v = (ch as f64 / 255.0) * (1.0 - w - bl) + w;
        (v * 255.0).round().clamp(0.0, 255.0) as u8
    };
    Some(Rgba {
        r: conv(r0),
        g: conv(g0),
        b: conv(b0),
        a,
    })
}

/// Converts CIE L*a*b* (D50) to 8-bit sRGB with alpha, matching `colord/plugins/lab`.
#[must_use]
fn lab_to_rgba(l: f64, a_axis: f64, b_axis: f64, alpha: f64) -> Rgba {
    const EPSILON: f64 = 216.0 / 24389.0;
    const KAPPA: f64 = 24389.0 / 27.0;
    const D50_X: f64 = 96.422;
    const D50_Y: f64 = 100.0;
    const D50_Z: f64 = 82.521;

    let fy = (l + 16.0) / 116.0;
    let fx = a_axis / 500.0 + fy;
    let fz = fy - b_axis / 200.0;

    let fx3 = fx * fx * fx;
    let fz3 = fz * fz * fz;

    let xr = if fx3 > EPSILON {
        fx3
    } else {
        (116.0 * fx - 16.0) / KAPPA
    };
    let yr = if l > KAPPA * EPSILON {
        fy * fy * fy
    } else {
        l / KAPPA
    };
    let zr = if fz3 > EPSILON {
        fz3
    } else {
        (116.0 * fz - 16.0) / KAPPA
    };

    let x_d50 = xr * D50_X;
    let y_d50 = yr * D50_Y;
    let z_d50 = zr * D50_Z;

    // Bradford chromatic adaptation from D50 to D65 ( divided by 100 )
    let x = (x_d50 * 0.9555766 + y_d50 * -0.0230393 + z_d50 * 0.0631636) / 100.0;
    let y = (x_d50 * -0.0282895 + y_d50 * 1.0099416 + z_d50 * 0.0210077) / 100.0;
    let z = (x_d50 * 0.0122982 + y_d50 * -0.020483 + z_d50 * 1.3299098) / 100.0;

    // Linear sRGB
    let r_lin = x * 3.2404542 + y * -1.5371385 + z * -0.4985314;
    let g_lin = x * -0.969266 + y * 1.8760108 + z * 0.041556;
    let b_lin = x * 0.0556434 + y * -0.2040259 + z * 1.0572252;

    let to_srgb_u8 = |c: f64| -> u8 {
        let v = if c > 0.0031308 {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        } else {
            12.92 * c
        };
        (v * 255.0).round().clamp(0.0, 255.0) as u8
    };

    Rgba {
        r: to_srgb_u8(r_lin),
        g: to_srgb_u8(g_lin),
        b: to_srgb_u8(b_lin),
        a: alpha,
    }
}

/// Parses `gray(...)` arguments into an RGBA color.
#[must_use]
fn parse_gray_function(args: &str) -> Option<Rgba> {
    if args.contains('/') || args.is_empty() {
        return None;
    }
    let parts: Vec<&str> = args.split(',').collect();
    if parts.is_empty() || parts.len() > 2 {
        return None;
    }
    let l_str = parts[0].trim();
    if l_str.is_empty() {
        return None;
    }
    let (l, _) = parse_number_or_percent(l_str)?;
    let a = if parts.len() == 2 {
        let a_str = parts[1].trim();
        if a_str.is_empty() {
            return None;
        }
        parse_alpha_value(Some(a_str))?
    } else {
        1.0
    };
    Some(lab_to_rgba(l, 0.0, 0.0, a))
}

/// Parses `lab(...)` arguments (`colord/plugins/lab`).
#[must_use]
fn parse_lab_function(args: &str) -> Option<Rgba> {
    let (channels, alpha_opt, is_comma) = split_func_args(args)?;
    if is_comma {
        return None;
    }
    let (l, _) = parse_number_or_percent(channels[0])?;
    let (a_axis, a_pct) = parse_number_or_percent(channels[1])?;
    let (b_axis, b_pct) = parse_number_or_percent(channels[2])?;
    if a_pct || b_pct {
        return None;
    }
    let alpha = parse_alpha_value(alpha_opt)?;
    Some(lab_to_rgba(l, a_axis, b_axis, alpha))
}

/// Parses `lch(...)` arguments (`colord/plugins/lch`).
#[must_use]
fn parse_lch_function(args: &str) -> Option<Rgba> {
    let (channels, alpha_opt, is_comma) = split_func_args(args)?;
    if is_comma {
        return None;
    }
    let (l, _) = parse_number_or_percent(channels[0])?;
    let (c, c_pct) = parse_number_or_percent(channels[1])?;
    if c_pct || c < 0.0 {
        return None;
    }
    let h_deg = parse_angle_degrees(channels[2])?;
    let alpha = parse_alpha_value(alpha_opt)?;
    let h_rad = h_deg.to_radians();
    let a_axis = c * h_rad.cos();
    let b_axis = c * h_rad.sin();
    Some(lab_to_rgba(l, a_axis, b_axis, alpha))
}

#[must_use]
fn rgba_to_name(c: Rgba) -> Option<&'static str> {
    if (c.a - 1.0).abs() > f64::EPSILON {
        return None;
    }
    match (c.r, c.g, c.b) {
        (255, 255, 255) => Some("white"),
        (0, 0, 0) => Some("black"),
        (255, 0, 0) => Some("red"),
        (0, 255, 0) => Some("lime"),
        (0, 0, 255) => Some("blue"),
        (255, 255, 0) => Some("yellow"),
        (0, 255, 255) => Some("cyan"),
        (255, 0, 255) => Some("magenta"),
        (192, 192, 192) => Some("silver"),
        (128, 128, 128) => Some("grey"),
        (128, 0, 0) => Some("maroon"),
        (128, 128, 0) => Some("olive"),
        (0, 128, 0) => Some("green"),
        (128, 0, 128) => Some("purple"),
        (0, 128, 128) => Some("teal"),
        (0, 0, 128) => Some("navy"),
        (240, 248, 255) => Some("aliceblue"),
        (250, 235, 215) => Some("antiquewhite"),
        (127, 255, 212) => Some("aquamarine"),
        (240, 255, 255) => Some("azure"),
        (245, 245, 220) => Some("beige"),
        (255, 228, 196) => Some("bisque"),
        (255, 235, 205) => Some("blanchedalmond"),
        (138, 43, 226) => Some("blueviolet"),
        (165, 42, 42) => Some("brown"),
        (222, 184, 135) => Some("burlywood"),
        (95, 158, 160) => Some("cadetblue"),
        (127, 255, 0) => Some("chartreuse"),
        (210, 105, 30) => Some("chocolate"),
        (255, 127, 80) => Some("coral"),
        (100, 149, 237) => Some("cornflowerblue"),
        (255, 248, 220) => Some("cornsilk"),
        (220, 20, 60) => Some("crimson"),
        (0, 0, 139) => Some("darkblue"),
        (0, 139, 139) => Some("darkcyan"),
        (184, 134, 11) => Some("darkgoldenrod"),
        (169, 169, 169) => Some("darkgrey"),
        (0, 100, 0) => Some("darkgreen"),
        (189, 183, 107) => Some("darkkhaki"),
        (139, 0, 139) => Some("darkmagenta"),
        (85, 107, 47) => Some("darkolivegreen"),
        (255, 140, 0) => Some("darkorange"),
        (153, 50, 204) => Some("darkorchid"),
        (139, 0, 0) => Some("darkred"),
        (233, 150, 122) => Some("darksalmon"),
        (143, 188, 143) => Some("darkseagreen"),
        (72, 61, 139) => Some("darkslateblue"),
        (47, 79, 79) => Some("darkslategrey"),
        (0, 206, 209) => Some("darkturquoise"),
        (148, 0, 211) => Some("darkviolet"),
        (255, 20, 147) => Some("deeppink"),
        (0, 191, 255) => Some("deepskyblue"),
        (105, 105, 105) => Some("dimgrey"),
        (30, 144, 255) => Some("dodgerblue"),
        (178, 34, 34) => Some("firebrick"),
        (255, 250, 240) => Some("floralwhite"),
        (34, 139, 34) => Some("forestgreen"),
        (220, 220, 220) => Some("gainsboro"),
        (248, 248, 255) => Some("ghostwhite"),
        (255, 215, 0) => Some("gold"),
        (218, 165, 32) => Some("goldenrod"),
        (173, 255, 47) => Some("greenyellow"),
        (240, 255, 240) => Some("honeydew"),
        (255, 105, 180) => Some("hotpink"),
        (205, 92, 92) => Some("indianred"),
        (75, 0, 130) => Some("indigo"),
        (255, 255, 240) => Some("ivory"),
        (240, 230, 140) => Some("khaki"),
        (230, 230, 250) => Some("lavender"),
        (255, 240, 245) => Some("lavenderblush"),
        (124, 252, 0) => Some("lawngreen"),
        (255, 250, 205) => Some("lemonchiffon"),
        (173, 216, 230) => Some("lightblue"),
        (240, 128, 128) => Some("lightcoral"),
        (224, 255, 255) => Some("lightcyan"),
        (250, 250, 210) => Some("lightgoldenrodyellow"),
        (211, 211, 211) => Some("lightgrey"),
        (144, 238, 144) => Some("lightgreen"),
        (255, 182, 193) => Some("lightpink"),
        (255, 160, 122) => Some("lightsalmon"),
        (32, 178, 170) => Some("lightseagreen"),
        (135, 206, 250) => Some("lightskyblue"),
        (119, 136, 153) => Some("lightslategrey"),
        (176, 196, 222) => Some("lightsteelblue"),
        (255, 255, 224) => Some("lightyellow"),
        (50, 205, 50) => Some("limegreen"),
        (250, 240, 230) => Some("linen"),
        (102, 205, 170) => Some("mediumaquamarine"),
        (0, 0, 205) => Some("mediumblue"),
        (186, 85, 211) => Some("mediumorchid"),
        (147, 112, 219) => Some("mediumpurple"),
        (60, 179, 113) => Some("mediumseagreen"),
        (123, 104, 238) => Some("mediumslateblue"),
        (0, 250, 154) => Some("mediumspringgreen"),
        (72, 209, 204) => Some("mediumturquoise"),
        (199, 21, 133) => Some("mediumvioletred"),
        (25, 25, 112) => Some("midnightblue"),
        (245, 255, 250) => Some("mintcream"),
        (255, 228, 225) => Some("mistyrose"),
        (255, 228, 181) => Some("moccasin"),
        (255, 222, 173) => Some("navajowhite"),
        (253, 245, 230) => Some("oldlace"),
        (107, 142, 35) => Some("olivedrab"),
        (255, 165, 0) => Some("orange"),
        (255, 69, 0) => Some("orangered"),
        (218, 112, 214) => Some("orchid"),
        (238, 232, 170) => Some("palegoldenrod"),
        (152, 251, 152) => Some("palegreen"),
        (175, 238, 238) => Some("paleturquoise"),
        (219, 112, 147) => Some("palevioletred"),
        (255, 239, 213) => Some("papayawhip"),
        (255, 218, 185) => Some("peachpuff"),
        (205, 133, 63) => Some("peru"),
        (255, 192, 203) => Some("pink"),
        (221, 160, 221) => Some("plum"),
        (176, 224, 230) => Some("powderblue"),
        (102, 51, 153) => Some("rebeccapurple"),
        (188, 143, 143) => Some("rosybrown"),
        (65, 105, 225) => Some("royalblue"),
        (139, 69, 19) => Some("saddlebrown"),
        (250, 128, 114) => Some("salmon"),
        (244, 164, 96) => Some("sandybrown"),
        (46, 139, 87) => Some("seagreen"),
        (255, 245, 238) => Some("seashell"),
        (160, 82, 45) => Some("sienna"),
        (135, 206, 235) => Some("skyblue"),
        (106, 90, 205) => Some("slateblue"),
        (112, 128, 144) => Some("slategrey"),
        (255, 250, 250) => Some("snow"),
        (0, 255, 127) => Some("springgreen"),
        (70, 130, 180) => Some("steelblue"),
        (210, 180, 140) => Some("tan"),
        (216, 191, 216) => Some("thistle"),
        (255, 99, 71) => Some("tomato"),
        (64, 224, 208) => Some("turquoise"),
        (238, 130, 238) => Some("violet"),
        (245, 222, 179) => Some("wheat"),
        (245, 245, 245) => Some("whitesmoke"),
        (154, 205, 50) => Some("yellowgreen"),
        _ => None,
    }
}

/// Returns `true` if `lower` is in Stylelint's `namedColorsKeywords` set.
#[inline]
#[must_use]
fn is_named_color(lower: &str) -> bool {
    matches!(
        lower,
        "aliceblue"
            | "antiquewhite"
            | "aqua"
            | "aquamarine"
            | "azure"
            | "beige"
            | "bisque"
            | "black"
            | "blanchedalmond"
            | "blue"
            | "blueviolet"
            | "brown"
            | "burlywood"
            | "cadetblue"
            | "chartreuse"
            | "chocolate"
            | "coral"
            | "cornflowerblue"
            | "cornsilk"
            | "crimson"
            | "cyan"
            | "darkblue"
            | "darkcyan"
            | "darkgoldenrod"
            | "darkgray"
            | "darkgreen"
            | "darkgrey"
            | "darkkhaki"
            | "darkmagenta"
            | "darkolivegreen"
            | "darkorange"
            | "darkorchid"
            | "darkred"
            | "darksalmon"
            | "darkseagreen"
            | "darkslateblue"
            | "darkslategray"
            | "darkslategrey"
            | "darkturquoise"
            | "darkviolet"
            | "deeppink"
            | "deepskyblue"
            | "dimgray"
            | "dimgrey"
            | "dodgerblue"
            | "firebrick"
            | "floralwhite"
            | "forestgreen"
            | "fuchsia"
            | "gainsboro"
            | "ghostwhite"
            | "gold"
            | "goldenrod"
            | "gray"
            | "green"
            | "greenyellow"
            | "grey"
            | "honeydew"
            | "hotpink"
            | "indianred"
            | "indigo"
            | "ivory"
            | "khaki"
            | "lavender"
            | "lavenderblush"
            | "lawngreen"
            | "lemonchiffon"
            | "lightblue"
            | "lightcoral"
            | "lightcyan"
            | "lightgoldenrodyellow"
            | "lightgray"
            | "lightgreen"
            | "lightgrey"
            | "lightpink"
            | "lightsalmon"
            | "lightseagreen"
            | "lightskyblue"
            | "lightslategray"
            | "lightslategrey"
            | "lightsteelblue"
            | "lightyellow"
            | "lime"
            | "limegreen"
            | "linen"
            | "magenta"
            | "maroon"
            | "mediumaquamarine"
            | "mediumblue"
            | "mediumorchid"
            | "mediumpurple"
            | "mediumseagreen"
            | "mediumslateblue"
            | "mediumspringgreen"
            | "mediumturquoise"
            | "mediumvioletred"
            | "midnightblue"
            | "mintcream"
            | "mistyrose"
            | "moccasin"
            | "navajowhite"
            | "navy"
            | "oldlace"
            | "olive"
            | "olivedrab"
            | "orange"
            | "orangered"
            | "orchid"
            | "palegoldenrod"
            | "palegreen"
            | "paleturquoise"
            | "palevioletred"
            | "papayawhip"
            | "peachpuff"
            | "peru"
            | "pink"
            | "plum"
            | "powderblue"
            | "purple"
            | "rebeccapurple"
            | "red"
            | "rosybrown"
            | "royalblue"
            | "saddlebrown"
            | "salmon"
            | "sandybrown"
            | "seagreen"
            | "seashell"
            | "sienna"
            | "silver"
            | "skyblue"
            | "slateblue"
            | "slategray"
            | "slategrey"
            | "snow"
            | "springgreen"
            | "steelblue"
            | "tan"
            | "teal"
            | "thistle"
            | "tomato"
            | "turquoise"
            | "violet"
            | "wheat"
            | "white"
            | "whitesmoke"
            | "yellow"
            | "yellowgreen"
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ColorNamed, parse_color_string};
    use crate::{
        rules::CssRule,
        tester::{Tester, reject},
    };

    const NAME: &str = ColorNamed::NAME;

    fn expected(actual: &str, named: &str) -> String {
        ColorNamed::expected_message(actual, named)
    }

    fn rejected(keyword: &str) -> String {
        ColorNamed::rejected_message(keyword)
    }

    #[test]
    fn stylelint_never() {
        let pass = &[
            "a { color: #000; }",
            "a { color: #ababab; }",
            "a { color: #AbAbAb; }",
            "a { color: #ABABAB; }",
            "a { color: rgba(0, 0, 0, 0); }",
            "a { background: #000, #fff, #333; }",
            "/** color: black; */",
            "a::before { content: \"orange\" }",
            "a::before { content: 'orange' }",
            "a { background-image: url(./black.png); }",
            "a { padding: 000; }",
            "a::before { content: \"#ababa\"; }",
            "a { color: $black; }",
            "a { color: var(--some-color-blue); }",
            "a { animation: spin-blue 2s linear; }",
            "a { animation: blue 2s linear; }",
            "a { font-family: blue; }",
            "a { font: 10px/14px Brown, sans-serif; }",
            "$colors: (white: #fff, blue: #00f);",
            "a { color: transparent; }",
        ];
        let fail = &[
            reject("a { color: red; }", None, rejected("red"), (1, 12, 1, 15)),
            reject("a { color: rEd; }", None, rejected("rEd"), (1, 12, 1, 15)),
            reject("a { color: RED; }", None, rejected("RED"), (1, 12, 1, 15)),
            reject(
                "a { color: rebeccapurple; }",
                None,
                rejected("rebeccapurple"),
                (1, 12, 1, 25),
            ),
            reject(
                "a { background: #00c, red, #fff; }",
                None,
                rejected("red"),
                (1, 23, 1, 26),
            ),
            reject(
                "a { background: #fff1a1, rgb(250, 250, 0), black; }",
                None,
                rejected("black"),
                (1, 44, 1, 49),
            ),
            reject(
                "a { background:#cccccc,white,#12345a; }",
                None,
                rejected("white"),
                (1, 24, 1, 29),
            ),
            reject(
                "a { background: color(green); }",
                None,
                rejected("green"),
                (1, 23, 1, 28),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail).test();
    }

    #[test]
    fn stylelint_always_where_possible() {
        let pass = &[
            "a { color: black; }",
            "a { color: bLaCk; }",
            "a { color: BLACK; }",
            "a { color: rgb(0,0,1); }",
            "a { color: rgba(0,0,0,0.5); }",
            "a { color: rgb(0,0,0,50%); }",
            "a { color: color(black, a(50%)) }",
            "a { color: rgb(0, calc(0 + 0), 0, 0) }",
            "/** color: #000; */",
            "a::before { content: \"#000\" }",
            "a::before { content: '#000' }",
            "a { background-image: url(./thing.png#000); }",
            ".a { color: #fff0ffff; };",
            "a { color: rgba(0, 0, 0, 0); }",
        ];
        let fail = &[
            reject(
                "a { color: #000 }",
                None,
                expected("#000", "black"),
                (1, 12, 1, 16),
            ),
            reject(
                "a { color: #fFfFfF }",
                None,
                expected("#fFfFfF", "white"),
                (1, 12, 1, 19),
            ),
            reject(
                "a { color: #FFFFFF }",
                None,
                expected("#FFFFFF", "white"),
                (1, 12, 1, 19),
            ),
            reject(
                "a { background: #000f }",
                None,
                expected("#000f", "black"),
                (1, 17, 1, 22),
            ),
            reject(
                "a { color: #000000ff }",
                None,
                expected("#000000ff", "black"),
                (1, 12, 1, 21),
            ),
            reject(
                "a { color: rgb(0, 0, 0) }",
                None,
                expected("rgb(0,0,0)", "black"),
                (1, 12, 1, 24),
            ),
            reject(
                "a { color: rGb(0, 0, 0) }",
                None,
                expected("rGb(0,0,0)", "black"),
                (1, 12, 1, 24),
            ),
            reject(
                "a { color: RGB(0, 0, 0) }",
                None,
                expected("RGB(0,0,0)", "black"),
                (1, 12, 1, 24),
            ),
            reject(
                "a { color: rgba(0, 0, 0, 1) }",
                None,
                expected("rgba(0,0,0,1)", "black"),
                (1, 12, 1, 28),
            ),
            reject(
                "a { color: rgba(0 0 0 / 1) }",
                None,
                expected("rgba(0 0 0/1)", "black"),
                (1, 12, 1, 27),
            ),
            reject(
                "a { color: rgba(0, 0, 0, 100%) }",
                None,
                expected("rgba(0,0,0,100%)", "black"),
                (1, 12, 1, 31),
            ),
            reject(
                "a { color: rgb(0%,0%, 0%) }",
                None,
                expected("rgb(0%,0%,0%)", "black"),
                (1, 12, 1, 26),
            ),
            reject(
                "a { color: rgba(0%,0%, 0%  ,1) }",
                None,
                expected("rgba(0%,0%,0%,1)", "black"),
                (1, 12, 1, 31),
            ),
            reject(
                "a { color: rgba(0%,0%, 0%\n,100%) }",
                None,
                expected("rgba(0%,0%,0%,100%)", "black"),
                (1, 12, 2, 7),
            ),
            reject(
                "a { color: hsl(0,0%, 0%) }",
                None,
                expected("hsl(0,0%,0%)", "black"),
                (1, 12, 1, 25),
            ),
            reject(
                "a { color: hsla(0,0%, 0%  ,1) }",
                None,
                expected("hsla(0,0%,0%,1)", "black"),
                (1, 12, 1, 30),
            ),
            reject(
                "a { color: hsla(0,0%, 0%\n,100%) }",
                None,
                expected("hsla(0,0%,0%,100%)", "black"),
                (1, 12, 2, 7),
            ),
            reject(
                "a { color: hwb(0,0%, 0%) }",
                None,
                expected("hwb(0,0%,0%)", "red"),
                (1, 12, 1, 25),
            ),
            reject(
                "a { color: hwb(0,0%, 0%  ,1) }",
                None,
                expected("hwb(0,0%,0%,1)", "red"),
                (1, 12, 1, 29),
            ),
            reject(
                "a { color: hwb(0,0%, 0%\n,100%) }",
                None,
                expected("hwb(0,0%,0%,100%)", "red"),
                (1, 12, 2, 7),
            ),
            reject(
                "a { color: gray(0) }",
                None,
                expected("gray(0)", "black"),
                (1, 12, 1, 19),
            ),
            reject(
                "a { color: gray(0%) }",
                None,
                expected("gray(0%)", "black"),
                (1, 12, 1, 20),
            ),
            reject(
                "a { color: gray(0, 1) }",
                None,
                expected("gray(0,1)", "black"),
                (1, 12, 1, 22),
            ),
            reject(
                "a { color: gray(0, 100%) }",
                None,
                expected("gray(0,100%)", "black"),
                (1, 12, 1, 25),
            ),
            reject(
                "a { color: rgb(\n0 ,\n 0 ,\r\n 0) }",
                None,
                expected("rgb(0,0,0)", "black"),
                (1, 12, 4, 4),
            ),
            reject(
                "a { background: #302, rgb(\n0 ,\n 0 ,\r\n 0) }",
                None,
                expected("rgb(0,0,0)", "black"),
                (1, 23, 4, 4),
            ),
            reject(
                "a { color: color(#000 a(50%)) }",
                None,
                expected("#000", "black"),
                (1, 18, 1, 22),
            ),
        ];
        Tester::new(NAME, json!(["always-where-possible"]), pass, fail).test();
    }

    #[test]
    fn stylelint_never_ignore_properties() {
        let pass = &[
            "a { composes: blue from 'lib/index.css'; }",
            "a { composes: grey blue from 'lib/index.css'; }",
            "a { my-property: red; }",
            "a { my-other-property: blue; }",
        ];
        let fail = &[
            reject(
                "a { color: rebeccapurple; }",
                None,
                rejected("rebeccapurple"),
                (1, 12, 1, 25),
            ),
            reject(
                "a { not-my-property: red; }",
                None,
                rejected("red"),
                (1, 22, 1, 25),
            ),
        ];
        Tester::new(
            NAME,
            json!(["never", { "ignoreProperties": ["composes", "/^my-/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_never_ignore_properties_regexp() {
        // The upstream test passes a RegExp object; JSON configs spell it as "/re/" (D1).
        let pass = &["a { my-property: red; }"];
        let fail = &[reject(
            "a { color: rebeccapurple; }",
            None,
            rejected("rebeccapurple"),
            (1, 12, 1, 25),
        )];
        Tester::new(
            NAME,
            json!(["never", { "ignoreProperties": ["/^my-/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_never_ignore_inside_function() {
        let pass = &[
            "a { color: #000; }",
            "a { color: gray(70%); }",
            "a { background-image: url(red); }",
            "a { color: map-get($color, blue(60%)); }",
            "a { color: map-get($color, blue); }",
            "a { background: color(blue); }",
        ];
        let fail = &[
            reject(
                "a { background: url(red) no-repeat rebeccapurple; }",
                None,
                rejected("rebeccapurple"),
                (1, 36, 1, 49),
            ),
            reject("a { color: red; }", None, rejected("red"), (1, 12, 1, 15)),
        ];
        Tester::new(
            NAME,
            json!(["never", { "ignore": ["inside-function"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_never_ignore_functions() {
        let pass = &[
            "a { color: #000; }",
            "a { color: var(--foo, red); }",
            "a { color: --foo(red); }",
        ];
        let fail = &[
            reject("a { color: red; }", None, rejected("red"), (1, 12, 1, 15)),
            reject(
                "a { color: red var(--foo, blue); }",
                None,
                rejected("red"),
                (1, 12, 1, 15),
            ),
        ];
        Tester::new(
            NAME,
            json!(["never", { "ignoreFunctions": ["var", "/^--/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_always_where_possible_ignore_functions() {
        let pass = &[
            "a { color: black; }",
            "a { color: var(--foo, #000); }",
            "a { color: --foo(#000); }",
        ];
        let fail = &[reject(
            "a { color: #000; }",
            None,
            expected("#000", "black"),
            (1, 12, 1, 16),
        )];
        Tester::new(
            NAME,
            json!(["always-where-possible", { "ignoreFunctions": ["var", "/^--/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_colord_gray() {
        let valid_cases = &[
            ("gray(100)", "#ffffff"),
            ("gray(0)", "#000000"),
            ("gray(10)", "#1b1b1b"),
            ("gray(100%)", "#ffffff"),
            ("gray(0%)", "#000000"),
            ("gray(10%)", "#1b1b1b"),
            ("gray(100, 1)", "#ffffff"),
            ("gray(0, 1)", "#000000"),
            ("gray(10, 1)", "#1b1b1b"),
            ("gray(100%, 1)", "#ffffff"),
            ("gray(0%, 1)", "#000000"),
            ("gray(10%, 1)", "#1b1b1b"),
            ("gray(100, 100%)", "#ffffff"),
            ("gray(0, 100%)", "#000000"),
            ("gray(10, 100%)", "#1b1b1b"),
            ("gray(100%, 100%)", "#ffffff"),
            ("gray(0%, 100%)", "#000000"),
            ("gray(10%, 100%)", "#1b1b1b"),
            ("gray(100, .5)", "#ffffff80"),
            ("gray(0, .5)", "#00000080"),
            ("gray(10, 0.5)", "#1b1b1b80"),
            ("gray(100%, .5)", "#ffffff80"),
            ("gray(0%, .5)", "#00000080"),
            ("gray(10%, .5)", "#1b1b1b80"),
            ("gray(100, 50%)", "#ffffff80"),
            ("gray(0, 50%)", "#00000080"),
            ("gray(10, 50%)", "#1b1b1b80"),
            ("gray(100%, 50%)", "#ffffff80"),
            ("gray(0%, 50%)", "#00000080"),
            ("gray(10%, 50%)", "#1b1b1b80"),
        ];
        for (input, expected_hex) in valid_cases {
            let rgba = parse_color_string(input)
                .unwrap_or_else(|| panic!("expected valid gray() input: {input}"));
            assert_eq!(&rgba.to_hex(), expected_hex, "input: {input}");
        }
        let invalid_cases = &[
            "gray(0% / 50%)",
            "gray(100 / 50%)",
            "gray(100 , 50px)",
            "gray(100px , 1)",
            "gray()",
            "gray(    )",
            "gray( , )",
            "gray(100, 1, 1)",
        ];
        for input in invalid_cases {
            assert!(
                parse_color_string(input).is_none(),
                "expected invalid gray() input: {input}"
            );
        }
    }

    #[test]
    fn stylelint_colord_hwb_with_comma() {
        let valid_cases = &[
            ("hwb(0, 0%, 0%)", "#ff0000"),
            ("hwb(0, 0%, 0% , 0)", "#ff000000"),
        ];
        for (input, expected_hex) in valid_cases {
            let rgba = parse_color_string(input)
                .unwrap_or_else(|| panic!("expected valid hwb() input: {input}"));
            assert_eq!(&rgba.to_hex(), expected_hex, "input: {input}");
        }
        let invalid_cases = &[
            "hwb(0, 0%, 0% / 0%)",
            "hwb(0, 0%)",
            "hwb(0 0% 0% , , )",
            "hwb( , , )",
            "hwb()",
            "hwb(    )",
            "hwb(0px, 0%, 0%)",
            "hwb(0, 0%, 0% , 0, 0)",
        ];
        for input in invalid_cases {
            assert!(
                parse_color_string(input).is_none(),
                "expected invalid hwb() input: {input}"
            );
        }
    }

    #[test]
    fn non_standard_syntax_and_non_ascii_text_keep_columns_correct() {
        let pass = &[
            "a { color: -$red; }",
            "a { color: #{red}; }",
            "a { color: __MSG_red__; }",
            "a { content: \"🎨 \\ä red\"; color: #123456; }",
        ];
        let fail = &[
            reject(
                "a { /* 🎨 */ color: $fn(red); }",
                None,
                rejected("red"),
                (1, 24, 1, 27),
            ),
            reject(
                "a { color: \\ä(red); }",
                None,
                rejected("red"),
                (1, 15, 1, 18),
            ),
        ];
        Tester::new(NAME, json!(["never"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
        Tester::new(NAME, json!(["never"]), ["a { color: @{red}; }"], &[])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn lab_and_lch_are_converted_before_the_name_lookup() {
        let pass = &[
            "a { color: lab(50% 40 59.5); }",
            "a { color: lch(52.2% 72.2 50); }",
        ];
        let fail = &[
            reject(
                "a { color: lab(0% 0 0); }",
                None,
                expected("lab(0% 0 0)", "black"),
                (1, 12, 1, 23),
            ),
            reject(
                "a { color: lch(0% 0 0); }",
                None,
                expected("lch(0% 0 0)", "black"),
                (1, 12, 1, 23),
            ),
        ];
        Tester::new(NAME, json!(["always-where-possible"]), pass, fail).test();
    }

    #[test]
    fn sass_variable_declarations_are_checked() {
        let never_fail = &[reject("$c: red;", None, rejected("red"), (1, 5, 1, 8))];
        Tester::new(NAME, json!(["never"]), [], never_fail)
            .with_custom_syntax("postcss-scss")
            .test();
        let always_fail = &[reject(
            "$c: #000;",
            None,
            expected("#000", "black"),
            (1, 5, 1, 9),
        )];
        Tester::new(NAME, json!(["always-where-possible"]), [], always_fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn ignore_inside_function_takes_a_string_or_an_array() {
        let pass = &["a { background: color(blue); }"];
        let fail = &[reject(
            "a { color: red; }",
            None,
            rejected("red"),
            (1, 12, 1, 15),
        )];
        Tester::new(
            NAME,
            json!(["never", { "ignore": "inside-function" }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn function_names_and_longer_words_are_not_named_colors() {
        let pass = &[
            "a { color: red(1); }",
            "a { color: reddish; }",
            "a { color: my-red; }",
            "a { color: red-ish; }",
        ];
        Tester::new(NAME, json!(["never"]), pass, &[]).test();
    }

    #[test]
    fn only_known_modes_enable_the_rule() {
        for primary in [json!("always"), json!(true), json!(1)] {
            assert!(ColorNamed::from_configuration(Some(&primary), None).is_none());
        }
        assert!(ColorNamed::from_configuration(None, None).is_none());
    }
}
