//! Disallows longhand properties that can be combined into one shorthand property
//! (`declaration-block-no-redundant-longhand-properties`).
//!

//!
//! # Checked Constructs
//!
//! 1. **Complete sets of longhand declarations**: reports when all non-ignored
//!    longhand sub-properties of a shorthand property (matching the same vendor
//!    prefix and `!important` status) are declared within the same declaration
//!    block.
//! 2. **Redundant longhand declarations after a shorthand**: reports when a
//!    longhand property is declared after its corresponding shorthand property
//!    with the exact same value.
//! 3. **Ignored constructs**: declarations whose values are CSS-wide keywords
//!    (`initial`, `inherit`, `unset`, `revert`, `revert-layer`), custom
//!    properties (`--*`), and non-standard preprocessor-interpolated properties
//!    are ignored. Autofixing is skipped inside descriptor blocks (e.g.
//!    `@font-face`) and when a shorthand value cannot be safely constructed
//!    (such as `background` with `background-size` or `grid-template` with
//!    `repeat()`).

use crate::lint::standard::is_descriptor_declaration_node;
use std::{collections::HashMap, sync::OnceLock};

use oxc_css_parser::{
    Span,
    ast::{Declaration, InterpolableIdent, Statement},
};
use serde_json::{Map, Value};

use crate::{
    context::LintContext,
    diagnostic::Edit,
    diagnostic::Fix,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        OptionMatcher, SHORTHAND_PROPERTIES, decl_value_raw, is_css_wide_keyword,
        longhand_sub_properties_of_shorthand, options_matches, parse_option_matchers,
        secondary_str_list, vendor_prefix,
    },
};

/// Canonical rule identifier matching Stylelint's rule registry.
const RULE_NAME: &str = DeclarationBlockNoRedundantLonghandProperties::NAME;

crate::define_oxstyle_rule! {
    /// Reports longhand declarations that can be combined into a shorthand or are redundant
    /// after one.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/declaration-block-no-redundant-longhand-properties>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `true`. Use `ignoreShorthands` to exclude
    /// shorthand names by literal string or `/regex/`, and `ignoreLonghands` to
    /// exclude longhands by literal name. Each accepts a string or an array.
    /// Match names without vendor prefixes.
    ///
    /// Auto-fix can remove a redundant longhand or combine a set of longhands.
    /// It does not combine descriptors or sets with a suppressed declaration,
    /// and reports without fixing if it cannot construct a shorthand value.
    ///
    /// ```css
    /// a { margin-top: 0; margin-right: 0; margin-bottom: 0; margin-left: 0; }
    /// /* fixes to margin: 0 */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, require the shorthand when every
    /// longhand is set.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    ///   margin-top: 1px;
    ///   margin-right: 2px;
    ///   margin-bottom: 3px;
    ///   margin-left: 4px;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    ///   margin: 1px 2px 3px 4px;
    /// }
    /// ```
    "declaration-block-no-redundant-longhand-properties", style, fix = conditional, short_description = "Disallow longhand properties that can be combined into one shorthand property";
    #[derive(Debug, Default, Clone)]
    pub struct DeclarationBlockNoRedundantLonghandProperties {
        /// Matchers for `ignoreShorthands` secondary option.
        ignore_shorthands: Vec<OptionMatcher>,
        /// Unprefixed longhand property names configured via `ignoreLonghands`.
        ignore_longhands: Vec<String>,
    }
}

impl DeclarationBlockNoRedundantLonghandProperties {
    /// Constructs the rule from its secondary configuration object.
    #[must_use]
    pub fn from_secondary(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore_shorthands: parse_option_matchers(secondary, "ignoreShorthands"),
            ignore_longhands: secondary_str_list(secondary, "ignoreLonghands"),
        }
    }
}

/// Mapping from a longhand property to one of its parent shorthands.
struct Membership {
    /// Canonical unprefixed shorthand property name.
    shorthand: &'static str,
    /// Total number of sub-properties belonging to `shorthand`.
    len: usize,
    /// Positional slot of the longhand within `shorthand`'s sub-property list.
    slot: usize,
}

/// Returns the static lookup table mapping each unprefixed longhand property to its parent shorthands.
fn memberships() -> &'static HashMap<&'static str, Vec<Membership>> {
    static MEMBERSHIPS: OnceLock<HashMap<&'static str, Vec<Membership>>> = OnceLock::new();
    MEMBERSHIPS.get_or_init(|| {
        let mut by_longhand = HashMap::<_, Vec<_>>::new();
        for &shorthand in SHORTHAND_PROPERTIES {
            let longhands = longhand_sub_properties_of_shorthand(shorthand).unwrap_or_default();
            for (slot, &longhand) in longhands.iter().enumerate() {
                by_longhand.entry(longhand).or_default().push(Membership {
                    shorthand,
                    len: longhands.len(),
                    slot,
                });
            }
        }
        by_longhand
    })
}

/// A collected longhand declaration participating in a candidate shorthand group.
struct Longhand<'a> {
    /// AST declaration node.
    decl: &'a Declaration<'a>,
    /// Raw declaration value slice (excluding `!important`).
    value: &'a str,
    /// Statement index within the parent `SimpleBlock`.
    index: usize,
    /// Positional slot of this longhand within the shorthand's sub-property list.
    slot: usize,
}

/// Per-shorthand state tracked while scanning a single declaration block.
#[derive(Default)]
struct Group<'a> {
    /// Most recent non-CSS-wide value declared for the shorthand itself, if any.
    shorthand_value: Option<&'a str>,
    /// Collected longhand declarations for this shorthand.
    parts: Vec<Longhand<'a>>,
}

/// Extends `end` through any trailing comments to include the terminating `;` of a declaration.
#[inline]
fn declaration_end(source: &str, end: u32) -> u32 {
    let mut rest = &source[end as usize..];
    loop {
        rest = rest.trim_ascii_start();
        if rest.starts_with(';') {
            return (source.len() - rest.len()) as u32 + 1;
        }
        let Some((_, after_comment)) = rest.strip_prefix("/*").and_then(|s| s.split_once("*/"))
        else {
            return end;
        };
        rest = after_comment;
    }
}

/// Emulates PostCSS `decl.value.trim()`: strips block comments and trims surrounding whitespace.
fn clean_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// Splits a declaration value on top-level commas (`postcss-value-parser` `isComma` equivalent).
fn comma_separated(value: Option<&str>) -> Vec<&str> {
    let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Vec::new();
    };
    if !value.contains(',') {
        return vec![value];
    }

    let mut parts = Vec::new();
    let bytes = value.as_bytes();
    let (mut depth, mut start, mut i) = (0usize, 0usize, 0usize);

    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i += 1;
                if i < bytes.len() {
                    i += value[i..].chars().next().map_or(1, char::len_utf8);
                }
            }
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 1;
                        if i < bytes.len() {
                            i += value[i..].chars().next().map_or(1, char::len_utf8);
                        }
                    } else if bytes[i] == quote {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b',' if depth == 0 => {
                let part = value[start..i].trim();
                if !part.is_empty() {
                    parts.push(part);
                }
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }

    let last = value[start..].trim();
    if !last.is_empty() {
        parts.push(last);
    }
    parts
}

/// Extracts non-empty double-quoted strings matching `/"[^"]+"/g` for `grid-template-areas`.
fn extract_quoted_areas(areas: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = areas.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            if i < bytes.len() && i > start + 1 {
                out.push(&areas[start..=i]);
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Port of upstream `resolveShorthandValue`; `values` maps unprefixed longhands to cleaned values.
fn resolve_shorthand_value(
    name: &str,
    shorthand: &str,
    ordered: &[&str],
    values: &HashMap<&str, String>,
) -> Option<String> {
    let get = |p: &str| values.get(p).map(String::as_str).filter(|v| !v.is_empty());
    match name {
        "font" => {
            let [style, variant, weight, stretch, size, line_height, family] = [
                "font-style",
                "font-variant",
                "font-weight",
                "font-stretch",
                "font-size",
                "line-height",
                "font-family",
            ]
            .map(get);
            Some(format!(
                "{} {} {} {} {}/{} {}",
                style?, variant?, weight?, stretch?, size?, line_height?, family?
            ))
        }
        "font-synthesis" => {
            let parts = [
                ("font-synthesis-weight", "weight"),
                ("font-synthesis-style", "style"),
                ("font-synthesis-small-caps", "small-caps"),
            ];
            let mut auto = Vec::new();
            for (property, keyword) in parts {
                match get(property)? {
                    "auto" => auto.push(keyword),
                    "none" => {}
                    _ => return None,
                }
            }
            Some(if auto.is_empty() {
                "none".into()
            } else {
                auto.join(" ")
            })
        }
        "grid-column" | "grid-row" => Some(format!(
            "{} / {}",
            get(&format!("{name}-start"))?,
            get(&format!("{name}-end"))?
        )),
        "grid-template" => {
            let areas = get("grid-template-areas")?;
            let columns = get("grid-template-columns")?;
            let rows = get("grid-template-rows")?;
            if columns.contains("repeat(") || rows.contains("repeat(") {
                return None;
            }
            let split_areas = extract_quoted_areas(areas);
            let split_rows: Vec<&str> = rows.split(' ').collect();
            if split_areas.is_empty() || split_areas.len() != split_rows.len() {
                return None;
            }
            let zipped: Vec<String> = split_areas
                .iter()
                .zip(&split_rows)
                .map(|(area, row)| format!("{area} {row}"))
                .collect();
            Some(format!("{} / {columns}", zipped.join(" ")))
        }
        "transition" => {
            let [delays, durations, timings, properties] = [
                "transition-delay",
                "transition-duration",
                "transition-timing-function",
                "transition-property",
            ]
            .map(|p| comma_separated(get(p)));
            if delays.is_empty() || durations.is_empty() || timings.is_empty() {
                return None;
            }
            let items: Vec<String> = properties
                .iter()
                .enumerate()
                .map(|(i, &property)| {
                    [
                        property,
                        durations[i % durations.len()],
                        timings[i % timings.len()],
                        delays[i % delays.len()],
                    ]
                    .join(" ")
                })
                .collect();
            (!items.is_empty()).then(|| items.join(", "))
        }
        _ if shorthand == "background" && values.contains_key("background-size") => None,
        _ => Some(
            ordered
                .iter()
                .filter_map(|p| get(p))
                .collect::<Vec<_>>()
                .join(" "),
        ),
    }
}

/// Byte range PostCSS drops with `decl.remove()`: the whitespace before it through its `;`.
#[inline]
fn removal_span(source: &str, decl: &Declaration<'_>) -> Span {
    let before =
        source[..decl.span.start as usize].trim_end_matches(|c: char| c.is_ascii_whitespace());
    Span {
        start: before.len() as u32,
        end: declaration_end(source, decl.span.end),
    }
}

/// Builds the autofix combining `parts` into a single shorthand declaration on the first node.
fn shorthand_fix(
    ctx: &LintContext<'_>,
    name: &str,
    shorthand: &str,
    ordered: &[&str],
    parts: &[Longhand<'_>],
    descriptor_block: bool,
) -> Option<Fix> {
    if descriptor_block
        || parts.iter().any(|part| {
            let (line, _) = ctx.line_index.line_col(ctx.source, part.decl.span.start);
            ctx.disables.is_suppressed(RULE_NAME, line)
        })
    {
        return None;
    }
    let mut values = HashMap::new();
    for part in parts {
        let InterpolableIdent::Literal(ident) = &part.decl.name else {
            return None;
        };
        let lower = ident.span.slice(ctx.source).to_ascii_lowercase();
        let prefix = vendor_prefix(&lower).unwrap_or_default().len();
        let property = ordered.iter().find(|p| **p == &lower[prefix..])?;
        values.insert(*property, clean_value(part.value));
    }
    let value = resolve_shorthand_value(name, shorthand, ordered, &values)?;
    if value.is_empty() {
        return None;
    }
    let first = parts.iter().min_by_key(|part| part.index)?;
    let (_, value_span) = decl_value_raw(ctx.source, first.decl)?;
    let InterpolableIdent::Literal(ident) = &first.decl.name else {
        return None;
    };
    let mut edits = vec![
        Edit {
            span: ident.span,
            replacement: name.to_string(),
        },
        Edit {
            span: value_span,
            replacement: value,
        },
    ];
    edits.extend(
        parts
            .iter()
            .filter(|part| part.index != first.index)
            .map(|part| Edit {
                span: removal_span(ctx.source, part.decl),
                replacement: String::new(),
            }),
    );
    Some(Fix::from_edits(edits))
}

impl CssRule for DeclarationBlockNoRedundantLonghandProperties {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true))
            .then(|| Self::from_secondary(secondary.and_then(Value::as_object)))
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::SimpleBlock(block) = node.kind() else {
            return;
        };
        if block.statements.len() < 2 {
            return;
        }
        let descriptor_block = is_descriptor_declaration_node(ctx, node);
        let mut groups = HashMap::<String, Group<'a>>::new();
        for (index, statement) in block.statements.iter().enumerate() {
            let Statement::Declaration(decl) = statement else {
                continue;
            };
            let InterpolableIdent::Literal(ident) = &decl.name else {
                continue;
            };
            if ident.span.slice(ctx.source).starts_with("--")
                || decl.name_prefix
                || decl.name_suffix
                || decl.less_property_merge.is_some()
            {
                continue;
            }
            let Some((value, _)) = decl_value_raw(ctx.source, decl) else {
                continue;
            };
            let lower = ident.span.slice(ctx.source).to_ascii_lowercase();
            let prefix = vendor_prefix(&lower).unwrap_or_default();
            let property = &lower[prefix.len()..];
            let is_wide = is_css_wide_keyword(value);
            if longhand_sub_properties_of_shorthand(property).is_some() {
                let group = groups.entry(lower.clone()).or_default();
                group.shorthand_value = (!is_wide).then_some(value);
                group.parts.clear();
            }
            if is_wide
                || self
                    .ignore_longhands
                    .iter()
                    .any(|ignored| ignored == property)
            {
                continue;
            }
            let Some(memberships) = memberships().get(property) else {
                continue;
            };
            for &Membership {
                shorthand,
                len,
                slot,
            } in memberships
            {
                if options_matches(&self.ignore_shorthands, shorthand) {
                    continue;
                }
                let ignored = longhand_sub_properties_of_shorthand(shorthand)
                    .unwrap_or_default()
                    .iter()
                    .filter(|p| self.ignore_longhands.iter().any(|ignored| ignored == *p))
                    .count();
                let len = len - ignored;
                let name = format!("{prefix}{shorthand}");
                let group = groups.entry(name.clone()).or_default();
                if group.shorthand_value == Some(value) {
                    let (line, _) = ctx.line_index.line_col(ctx.source, decl.span.start);
                    let fix = (!ctx.disables.is_suppressed(RULE_NAME, line)).then(|| {
                        Fix::single(removal_span(ctx.source, decl), "").with_node(block.span)
                    });
                    ctx.report_with_fix(
                        Self::NAME,
                        ident.span,
                        format!(
                            "Redundant longhand property \"{}\" after shorthand property \"{name}\"",
                            ident.span.slice(ctx.source)
                        ),
                        fix,
                    );
                    break;
                }
                let parts = &mut group.parts;
                parts.push(Longhand {
                    decl,
                    value,
                    index,
                    slot,
                });
                if parts.len() != len
                    || parts.iter().enumerate().any(|(i, part)| {
                        part.decl.important.is_some() != decl.important.is_some()
                            || parts[..i].iter().any(|previous| previous.slot == part.slot)
                    })
                {
                    continue;
                }
                let first = &parts[0];
                let contiguous = index - first.index + 1 == len
                    && parts.windows(2).all(|pair| {
                        let end = declaration_end(ctx.source, pair[0].decl.span.end);
                        ctx.comments_in_range(end, pair[1].decl.span.start)
                            .is_empty()
                    });
                let span = Span {
                    start: if contiguous {
                        first.decl.span.start
                    } else {
                        decl.span.start
                    },
                    end: declaration_end(ctx.source, decl.span.end),
                };
                let ordered: Vec<&str> = longhand_sub_properties_of_shorthand(shorthand)
                    .unwrap_or_default()
                    .iter()
                    .copied()
                    .filter(|p| !self.ignore_longhands.iter().any(|ignored| ignored == p))
                    .collect();
                let fix = shorthand_fix(ctx, &name, shorthand, &ordered, parts, descriptor_block)
                    .map(|fix| fix.with_node(block.span));
                ctx.report_with_fix(
                    Self::NAME,
                    span,
                    format!("Expected shorthand property \"{name}\""),
                    fix,
                );
                let consumed = std::mem::take(parts);
                for group in groups.values_mut() {
                    group.parts.retain(|part| {
                        !consumed.iter().any(|longhand| longhand.index == part.index)
                    });
                }
                break;
            }
        }
    }
}

crate::impl_rule_runner!(
    DeclarationBlockNoRedundantLonghandProperties,
    run = [SimpleBlock]
);

#[cfg(test)]
mod tests {
    use super::RULE_NAME;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    fn expected(property: &str) -> String {
        format!("Expected shorthand property \"{property}\"")
    }

    fn unexpected_longhand(longhand: &str, shorthand: &str) -> String {
        format!(
            "Redundant longhand property \"{longhand}\" after shorthand property \"{shorthand}\""
        )
    }

    #[test]
    fn stylelint_default_options() {
        let pass = vec![
            "a { margin-right: 10px; margin-top: 20px; }",
            "a { margin-right: 10px; margin-top: 20px; margin-bottom: 30px; }",
            "a { margin-left: inherit; margin-right: 10px; margin-top: 20px; margin-bottom: 30px; }",
            "a { padding-left: 10px; margin-right: 10px; margin-top: 20px; margin-bottom: 30px; }",
            "a { padding-top: 1px; padding-bottom: 1px; } b { padding-left: 1px; padding-right: 1px; }",
            "a { transition-delay: 0.5s; -webkit-transition-duration: 2s; -webkit-transition-property: top; -webkit-transition-timing-function: ease; }",
            "a { -webkit-transition-delay: 0.5s; transition-duration: 2s; transition-property: top; transition-timing-function: ease; }",
            "a { inset: 0; }",
            "a { inset: 1px 2px; }",
            "a { inset: 1px 2px 3px; }",
            "a { inset: 1px 2px 3px 4px; }",
            "a { top: 0; right: 0; bottom: 0; }",
            "a { top: 0; right: 0; bottom: initial; left: 0; }",
            "a { margin-top: 0; margin-right: 0; margin-bottom: unset; margin-left: 0; }",
            "a { transition-delay: 500ms, 1s; transition-duration: 250ms,2s; transition-timing-function: ease-in-out; transition-property: inherit; }",
            "a { text-decoration-line: underline; text-decoration-style: solid; text-decoration-color: purple; }",
            "a { background-repeat: repeat; background-attachment: scroll; background-position: 0% 0%; background-color: transparent; background-image: none; background-origin: border-box; background-clip: text; }",
            "a {\n\tfont-variant: foo1 foo2 foo3 foo4 foo5 foo6 foo7;\n}",
            "a { top: 0; right: 0; bottom: 0 !important; left: 0; }",
            "a { top: 0 !important; right: 0 !important; bottom: 0 !important; left: 0; }",
            "a { background: red; background-color: blue; }",
        ];

        let fail = vec![
            reject(
                "a {\n\tmargin-left: 40px;\n\tmargin-right: 10px;\n\tmargin-top: 20px;\n\tmargin-bottom: 30px;\n}",
                "a {\n\tmargin: 20px 10px 30px 40px;\n}",
                expected("margin"),
                (2, 2, 5, 22),
            )
            .with_edit_info(0, (11, 81, ": 20px 10px 30px 4")),
            reject(
                "a {\n\tmargin-left: 40px;\n\tmargin-right: 10px;\n\tmargin-top: 20px;\n\tcolor: blue;\n\tmargin-bottom: 30px;\n}",
                "a {\n\tmargin: 20px 10px 30px 40px;\n\tcolor: blue;\n}",
                expected("margin"),
                (6, 2, 6, 22),
            )
            .with_edit_info(0, (11, 98, ": 20px 10px 30px 40px;\n\tcolor: blue")),
            reject(
                "a { MARGIN-LEFT: 10px; MARGIN-RIGHT: 10px; margin-top: 20px; margin-bottom: 30px; }",
                "a { margin: 20px 10px 30px 10px; }",
                expected("margin"),
                (1, 5, 1, 82),
            )
            .with_edit_info(0, (4, 77, "margin: 20px 10px 30px 1")),
            reject(
                "a { MARGIN-LEFT: 10px; MARGIN-RIGHT: 10px; MARGIN-TOP: 20px; MARGIN-BOTTOM: 30px; }",
                "a { margin: 20px 10px 30px 10px; }",
                expected("margin"),
                (1, 5, 1, 82),
            )
            .with_edit_info(0, (4, 77, "margin: 20px 10px 30px 1")),
            reject(
                "a { padding-left: 10px; padding-right: 10px; padding-top: 20px; padding-bottom: 30px; }",
                "a { padding: 20px 10px 30px 10px; }",
                expected("padding"),
                (1, 5, 1, 86),
            )
            .with_edit_info(0, (11, 81, ": 20px 10px 30px 1")),
            reject(
                "a { font-style: italic; font-variant: normal; font-weight: bold; font-size: .8em; font-family: Arial; line-height: 1.2; font-stretch: normal; }",
                "a { font: italic normal bold normal .8em/1.2 Arial; }",
                expected("font"),
                (1, 5, 1, 142),
            )
            .with_edit_info(0, (8, 138, ": italic normal bold normal .8em/1.2 Ari")),
            reject(
                "a { font-style: normal; font-variant: normal; font-weight: 400; font-stretch: normal; font-size: 16px; line-height: normal; font-family: serif; }",
                "a { font: normal normal 400 normal 16px/normal serif; }",
                expected("font"),
                (1, 5, 1, 144),
            )
            .with_edit_info(0, (8, 136, ": normal normal 400 normal 16px/normal")),
            reject(
                "a { border-top-width: 7px; border-top-style: double; border-top-color: green; }",
                "a { border-top: 7px double green; }",
                expected("border-top"),
                (1, 5, 1, 78),
            )
            .with_edit_info(0, (14, 70, ": 7px double")),
            reject(
                "a { -webkit-transition-delay: 0.5s; -webkit-transition-duration: 2s; -webkit-transition-property: top; -webkit-transition-timing-function: ease; }",
                "a { -webkit-transition: top 2s ease 0.5s; }",
                expected("-webkit-transition"),
                (1, 5, 1, 145),
            )
            .with_edit_info(0, (22, 143, ": top 2s ease 0.5s")),
            reject(
                "a { -WEBKIT-transition-delay: 0.5s; -webKIT-transition-duration: 2s; -webkit-TRANSITION-property: top; -webkit-transition-timing-function: ease; }",
                "a { -webkit-transition: top 2s ease 0.5s; }",
                expected("-webkit-transition"),
                (1, 5, 1, 145),
            )
            .with_edit_info(0, (5, 143, "webkit-transition: top 2s ease 0.5s")),
            reject_warnings(
                "a {\n\tborder-top-width: 1px;\n\tborder-right-width: 2px;\n\tborder-bottom-width: 3px;\n\tborder-left-width: 4px;\n\tborder-top-color: red;\n\tborder-right-color: green;\n\tborder-bottom-color: blue;\n\tborder-left-color: yellow;\n\tborder-top-style: dotted;\n\tborder-right-style: solid;\n\tborder-bottom-style: dashed;\n\tborder-left-style: double;\n}",
                "a {\n\tborder-width: 1px 2px 3px 4px;\n\tborder-color: red green blue yellow;\n\tborder-style: dotted solid dashed double;\n}",
                vec![
                    (expected("border-width"), (2, 2, 5, 25)),
                    (expected("border-color"), (6, 2, 9, 28)),
                    (expected("border-style"), (10, 2, 13, 28)),
                ],
            )
            .with_edit_info(0, (12, 100, "width: 1px 2px 3px")),
            reject_warnings(
                "a {\n\tborder-top-width: 1px;\n\tborder-right-width: 2px;\n\tborder-bottom-width: 3px;\n\tborder-left-width: 4px;\n\tborder-top-style: dotted;\n\tborder-right-style: solid;\n\tborder-bottom-style: dashed;\n\tborder-left-style: double;\n\tborder-top-color: red;\n\tborder-right-color: green;\n\tborder-bottom-color: blue;\n\tborder-left-color: yellow;\n}",
                "a {\n\tborder-width: 1px 2px 3px 4px;\n\tborder-style: dotted solid dashed double;\n\tborder-color: red green blue yellow;\n}",
                vec![
                    (expected("border-width"), (2, 2, 5, 25)),
                    (expected("border-style"), (6, 2, 9, 28)),
                    (expected("border-color"), (10, 2, 13, 28)),
                ],
            )
            .with_edit_info(0, (12, 100, "width: 1px 2px 3px")),
            reject_warnings(
                "a {\n\tborder-top-width: 1px;\n\tborder-top-style: dotted;\n\tborder-top-color: red;\n\tborder-right-width: 2px;\n\tborder-right-style: solid;\n\tborder-right-color: green;\n\tborder-bottom-width: 3px;\n\tborder-bottom-style: dashed;\n\tborder-bottom-color: blue;\n\tborder-left-width: 4px;\n\tborder-left-style: double;\n\tborder-left-color: yellow;\n}",
                "a {\n\tborder-top: 1px dotted red;\n\tborder-right: 2px solid green;\n\tborder-bottom: 3px dashed blue;\n\tborder-left: 4px double yellow;\n}",
                vec![
                    (expected("border-top"), (2, 2, 4, 24)),
                    (expected("border-right"), (5, 2, 7, 28)),
                    (expected("border-bottom"), (8, 2, 10, 28)),
                    (expected("border-left"), (11, 2, 13, 28)),
                ],
            )
            .with_edit_info(0, (15, 73, ": 1px dotted")),
            reject_warnings(
                "a {\n\tborder-top-width: 1px;\n\tborder-top-style: dotted;\n\tborder-top-color: red;\n\tborder-bottom-width: 3px;\n\tborder-bottom-style: dashed;\n\tborder-bottom-color: blue;\n\tborder-right-width: 2px;\n\tborder-right-style: solid;\n\tborder-right-color: green;\n\tborder-left-width: 4px;\n\tborder-left-style: double;\n\tborder-left-color: yellow;\n}",
                "a {\n\tborder-top: 1px dotted red;\n\tborder-bottom: 3px dashed blue;\n\tborder-right: 2px solid green;\n\tborder-left: 4px double yellow;\n}",
                vec![
                    (expected("border-top"), (2, 2, 4, 24)),
                    (expected("border-bottom"), (5, 2, 7, 28)),
                    (expected("border-right"), (8, 2, 10, 28)),
                    (expected("border-left"), (11, 2, 13, 28)),
                ],
            )
            .with_edit_info(0, (15, 73, ": 1px dotted")),
            reject_warnings(
                "a {\n\tborder-top-width: 1px;\n\tborder-bottom-width: 3px;\n\tborder-right-width: 2px;\n\tborder-left-width: 4px;\n\tborder-top-style: dotted;\n\tborder-top-color: red;\n\tborder-bottom-style: dashed;\n\tborder-bottom-color: blue;\n\tborder-right-style: solid;\n\tborder-right-color: green;\n\tborder-left-style: double;\n\tborder-left-color: yellow;\n}",
                "a {\n\tborder-width: 1px 2px 3px 4px;\n\tborder-style: dotted solid dashed double;\n\tborder-color: red green blue yellow;\n}",
                vec![
                    (expected("border-width"), (2, 2, 5, 25)),
                    (expected("border-style"), (12, 2, 12, 28)),
                    (expected("border-color"), (13, 2, 13, 28)),
                ],
            )
            .with_edit_info(0, (12, 100, "width: 1px 2px 3px")),
            reject_warnings(
                "a {\n\tborder-top-width: 1px;\n\tborder-top-style: dotted;\n\tborder-top-color: red;\n\tborder-right-width: 2px;\n\tborder-bottom-width: 3px;\n\tborder-left-width: 4px;\n\tborder-right-style: solid;\n\tborder-bottom-style: dashed;\n\tborder-left-style: double;\n\tborder-right-color: green;\n\tborder-bottom-color: blue;\n\tborder-left-color: yellow;\n}",
                "a {\n\tborder-top: 1px dotted red;\n\tborder-right: 2px solid green;\n\tborder-bottom: 3px dashed blue;\n\tborder-left: 4px double yellow;\n}",
                vec![
                    (expected("border-top"), (2, 2, 4, 24)),
                    (expected("border-right"), (11, 2, 11, 28)),
                    (expected("border-bottom"), (12, 2, 12, 28)),
                    (expected("border-left"), (13, 2, 13, 28)),
                ],
            )
            .with_edit_info(0, (15, 73, ": 1px dotted")),
            reject(
                "a { border-top-width: 1px; border-bottom-width: 1px; border-left-width: 1px; border-right-width: 1px; }",
                "a { border-width: 1px 1px 1px 1px; }",
                expected("border-width"),
                (1, 5, 1, 102),
            )
            .with_edit_info(0, (11, 96, "width: 1px 1px 1px")),
            reject(
                "a { top: 1px; right: 2px; bottom: 3px; left: 4px; }",
                "a { inset: 1px 2px 3px 4px; }",
                expected("inset"),
                (1, 5, 1, 50),
            )
            .with_edit_info(0, (4, 44, "inset: 1px 2px 3px")),
            reject(
                "a { top: 1px !important; right: 2px !important; bottom: 3px !important; left: 4px !important; }",
                "a { inset: 1px 2px 3px 4px !important; }",
                expected("inset"),
                (1, 5, 1, 94),
            )
            .with_edit_info(0, (4, 77, "inset: 1px 2px 3px")),
            reject(
                "a { top: 0; right: 0; bottom: 0; left: 0; }",
                "a { inset: 0 0 0 0; }",
                expected("inset"),
                (1, 5, 1, 42),
            )
            .with_edit_info(0, (4, 38, "inset: 0 0 0")),
            reject(
                "a { grid-template-rows: var(--header-h) 1fr var(--footer-h); grid-template-columns: var(--toolbar-w) 1fr; grid-template-areas: \"header header\" \"toolbar main\" \"footer footer\"; }",
                "a { grid-template: \"header header\" var(--header-h) \"toolbar main\" 1fr \"footer footer\" var(--footer-h) / var(--toolbar-w) 1fr; }",
                expected("grid-template"),
                (1, 5, 1, 175),
            )
            .with_edit_info(
                0,
                (
                    17,
                    173,
                    ": \"header header\" var(--header-h) \"toolbar main\" 1fr \"footer footer\" var(--footer-h) / var(--toolbar-w) 1fr",
                ),
            ),
            reject(
                "a { transition-delay: 500ms,    1s; transition-duration: 250ms,2s; transition-timing-function: ease-in-out; transition-property: transform, visibility; }",
                "a { transition: transform 250ms ease-in-out 500ms, visibility 2s ease-in-out 1s; }",
                expected("transition"),
                (1, 5, 1, 152),
            )
            .with_edit_info(0, (14, 150, ": transform 250ms ease-in-out 500ms, visibility 2s ease-in-out 1s")),
            reject(
                "a { transition-delay: 500ms; transition-duration: 250ms; transition-timing-function: ease-in-out; transition-property: transform, visibility; }",
                "a { transition: transform 250ms ease-in-out 500ms, visibility 250ms ease-in-out 500ms; }",
                expected("transition"),
                (1, 5, 1, 142),
            )
            .with_edit_info(0, (14, 140, ": transform 250ms ease-in-out 500ms, visibility 250ms ease-in-out 500ms")),
            reject(
                "a { transition-delay: 500ms, 1s, 1.5s; transition-duration: 250ms, 0.5s; transition-timing-function: ease-in-out; transition-property: transform, visibility, padding; }",
                "a { transition: transform 250ms ease-in-out 500ms, visibility 0.5s ease-in-out 1s, padding 250ms ease-in-out 1.5s; }",
                expected("transition"),
                (1, 5, 1, 167),
            )
            .with_edit_info(
                0,
                (
                    14,
                    165,
                    ": transform 250ms ease-in-out 500ms, visibility 0.5s ease-in-out 1s, padding 250ms ease-in-out 1.5s",
                ),
            ),
            reject(
                "a { transition-delay: 500ms, 1s; transition-duration: 250ms,2s; transition-timing-function: ease-in-out; transition-property: none; }",
                "a { transition: none 250ms ease-in-out 500ms; }",
                expected("transition"),
                (1, 5, 1, 132),
            )
            .with_edit_info(0, (14, 130, ": none 250ms ease-in-out 500ms")),
            reject(
                "a { transition-delay: ; transition-duration: 1s; transition-timing-function: ease; transition-property: top; }",
                None,
                expected("transition"),
                (1, 5, 1, 109),
            ),
            reject(
                ".class-name { transition-delay: 25ms; transition-duration: 10ms; transition-property: margin; transition-timing-function: cubic-bezier(0, 1, 1, 1); }",
                ".class-name { transition: margin 10ms cubic-bezier(0, 1, 1, 1) 25ms; }",
                expected("transition"),
                (1, 15, 1, 148),
            )
            .with_edit_info(0, (24, 146, ": margin 10ms cubic-bezier(0, 1, 1, 1) 25ms")),
            reject(
                ".class-name { transition-delay: 25ms, 50ms; transition-duration: 10ms, 20ms; transition-property: margin, padding; transition-timing-function: cubic-bezier(0, 1, 1, 1), cubic-bezier(1, 0, 0, 1); }",
                ".class-name { transition: margin 10ms cubic-bezier(0, 1, 1, 1) 25ms, padding 20ms cubic-bezier(1, 0, 0, 1) 50ms; }",
                expected("transition"),
                (1, 15, 1, 195),
            )
            .with_edit_info(
                0,
                (
                    24,
                    193,
                    ": margin 10ms cubic-bezier(0, 1, 1, 1) 25ms, padding 20ms cubic-bezier(1, 0, 0, 1) 50ms",
                ),
            ),
            reject(
                "a { grid-column-start: 1; grid-column-end: 2; }",
                "a { grid-column: 1 / 2; }",
                expected("grid-column"),
                (1, 5, 1, 46),
            )
            .with_edit_info(0, (15, 42, ": 1 /")),
            reject(
                "a { grid-row-start: 1; grid-row-end: 2; }",
                "a { grid-row: 1 / 2; }",
                expected("grid-row"),
                (1, 5, 1, 40),
            )
            .with_edit_info(0, (12, 36, ": 1 /")),
            reject_warnings(
                "a {\n\tgrid-row-start: 1;\n\tgrid-row-end: 2;\n\tgrid-column-start: 3;\n\tgrid-column-end: 4;\n}",
                "a {\n\tgrid-row: 1 / 2;\n\tgrid-column: 3 / 4;\n}",
                vec![
                    (expected("grid-row"), (2, 2, 3, 18)),
                    (expected("grid-column"), (4, 2, 5, 21)),
                ],
            )
            .with_edit_info(0, (13, 38, ": 1 /")),
            reject(
                "a { border-top-left-radius: 1em; border-top-right-radius: 2em; border-bottom-right-radius: 3em; border-bottom-left-radius: 4em; }",
                "a { border-radius: 1em 2em 3em 4em; }",
                expected("border-radius"),
                (1, 5, 1, 128),
            )
            .with_edit_info(0, (11, 122, "radius: 1em 2em 3em")),
            reject(
                "a { border-top-width: 0px; border-right-width: 1px; border-bottom-width: 2px; border-left-width: 3px; }",
                "a { border-width: 0px 1px 2px 3px; }",
                expected("border-width"),
                (1, 5, 1, 102),
            )
            .with_edit_info(0, (11, 96, "width: 0px 1px 2px")),
            reject(
                "a { inset-block-start: 1px; inset-block-end: 2px; }",
                "a { inset-block: 1px 2px; }",
                expected("inset-block"),
                (1, 5, 1, 50),
            )
            .with_edit_info(0, (15, 44, ": 1px")),
            reject(
                "a { inset-inline-start: 1px; inset-inline-end: 2px; }",
                "a { inset-inline: 1px 2px; }",
                expected("inset-inline"),
                (1, 5, 1, 52),
            )
            .with_edit_info(0, (16, 46, ": 1px")),
            reject(
                "a { margin-block-start: 1px; margin-block-end: 2px; }",
                "a { margin-block: 1px 2px; }",
                expected("margin-block"),
                (1, 5, 1, 52),
            )
            .with_edit_info(0, (16, 46, ": 1px")),
            reject(
                "a { margin-inline-start: 1px; margin-inline-end: 2px; }",
                "a { margin-inline: 1px 2px; }",
                expected("margin-inline"),
                (1, 5, 1, 54),
            )
            .with_edit_info(0, (17, 48, ": 1px")),
            reject(
                "a { padding-block-start: 1px; padding-block-end: 2px; }",
                "a { padding-block: 1px 2px; }",
                expected("padding-block"),
                (1, 5, 1, 54),
            )
            .with_edit_info(0, (17, 48, ": 1px")),
            reject(
                "a { padding-inline-start: 1px; padding-inline-end: 2px; }",
                "a { padding-inline: 1px 2px; }",
                expected("padding-inline"),
                (1, 5, 1, 56),
            )
            .with_edit_info(0, (18, 50, ": 1px")),
            reject(
                "a { scroll-margin-block-start: 1px; scroll-margin-block-end: 2px; }",
                "a { scroll-margin-block: 1px 2px; }",
                expected("scroll-margin-block"),
                (1, 5, 1, 66),
            )
            .with_edit_info(0, (23, 60, ": 1px")),
            reject(
                "a { scroll-margin-inline-start: 1px; scroll-margin-inline-end: 2px; }",
                "a { scroll-margin-inline: 1px 2px; }",
                expected("scroll-margin-inline"),
                (1, 5, 1, 68),
            )
            .with_edit_info(0, (24, 62, ": 1px")),
            reject(
                "a { scroll-padding-block-start: 1px; scroll-padding-block-end: 2px; }",
                "a { scroll-padding-block: 1px 2px; }",
                expected("scroll-padding-block"),
                (1, 5, 1, 68),
            )
            .with_edit_info(0, (24, 62, ": 1px")),
            reject(
                "a { scroll-padding-inline-start: 1px; scroll-padding-inline-end: 2px; }",
                "a { scroll-padding-inline: 1px 2px; }",
                expected("scroll-padding-inline"),
                (1, 5, 1, 70),
            )
            .with_edit_info(0, (25, 64, ": 1px")),
            reject(
                "a { border-block-color: blue; border-block-style: dashed; border-block-width: medium; }",
                "a { border-block: medium dashed blue; }",
                expected("border-block"),
                (1, 5, 1, 86),
            )
            .with_edit_info(0, (16, 84, ": medium dashed blue")),
            reject(
                "a { border-inline-color: blue; border-inline-style: dashed; border-inline-width: medium; }",
                "a { border-inline: medium dashed blue; }",
                expected("border-inline"),
                (1, 5, 1, 89),
            )
            .with_edit_info(0, (17, 87, ": medium dashed blue")),
            reject(
                "a { font-synthesis-weight: none; font-synthesis-style: none; font-synthesis-small-caps: none; }",
                "a { font-synthesis: none; }",
                expected("font-synthesis"),
                (1, 5, 1, 94),
            )
            .with_edit_info(0, (18, 86, "")),
            reject(
                "a { font-synthesis-weight: auto; font-synthesis-style: auto; font-synthesis-small-caps: auto; }",
                "a { font-synthesis: weight style small-caps; }",
                expected("font-synthesis"),
                (1, 5, 1, 94),
            )
            .with_edit_info(0, (18, 92, ": weight style small-caps")),
            reject(
                "a { font-synthesis-weight: auto; font-synthesis-style: none; font-synthesis-small-caps: auto; }",
                "a { font-synthesis: weight small-caps; }",
                expected("font-synthesis"),
                (1, 5, 1, 94),
            )
            .with_edit_info(0, (18, 92, ": weight small-caps")),
            reject(
                "a { font-synthesis-weight: aut3; font-synthesis-style: none; font-synthesis-small-caps: auto; }",
                None,
                expected("font-synthesis"),
                (1, 5, 1, 94),
            ),
            reject(
                "div { overflow-y: visible; overflow-x: hidden; }",
                "div { overflow: hidden visible; }",
                expected("overflow"),
                (1, 7, 1, 47),
            )
            .with_edit_info(0, (14, 45, ": hidden visible")),
            reject(
                "div { overscroll-behavior-y: contain; overscroll-behavior-x: auto; }",
                "div { overscroll-behavior: auto contain; }",
                expected("overscroll-behavior"),
                (1, 7, 1, 67),
            )
            .with_edit_info(0, (25, 65, ": auto contain")),
            reject(
                "div { contain-intrinsic-height: auto 200px; contain-intrinsic-width: auto 300px; }",
                "div { contain-intrinsic-size: auto 300px auto 200px; }",
                expected("contain-intrinsic-size"),
                (1, 7, 1, 81),
            )
            .with_edit_info(0, (24, 75, "size: auto 300px auto 2")),
            reject(
                "div { column-gap: 20px; row-gap: 10px; }",
                "div { gap: 10px 20px; }",
                expected("gap"),
                (1, 7, 1, 39),
            )
            .with_edit_info(0, (6, 34, "gap: 10px 2")),
            reject(
                "div { justify-content: center; align-content: end; }",
                "div { place-content: end center; }",
                expected("place-content"),
                (1, 7, 1, 51),
            )
            .with_edit_info(0, (6, 49, "place-content: end center")),
            reject(
                "div { justify-items: center; align-items: end; }",
                "div { place-items: end center; }",
                expected("place-items"),
                (1, 7, 1, 47),
            )
            .with_edit_info(0, (6, 45, "place-items: end center")),
            reject(
                "div { justify-self: center; align-self: end; }",
                "div { place-self: end center; }",
                expected("place-self"),
                (1, 7, 1, 45),
            )
            .with_edit_info(0, (6, 43, "place-self: end center")),
            reject(
                "a { scroll-margin-left: 40px; scroll-margin-right: 10px; scroll-margin-top: 20px; scroll-margin-bottom: 30px; }",
                "a { scroll-margin: 20px 10px 30px 40px; }",
                expected("scroll-margin"),
                (1, 5, 1, 110),
            )
            .with_edit_info(0, (17, 105, ": 20px 10px 30px 4")),
            reject(
                "a { scroll-padding-left: 40px; scroll-padding-right: 10px; scroll-padding-top: 20px; scroll-padding-bottom: 30px; }",
                "a { scroll-padding: 20px 10px 30px 40px; }",
                expected("scroll-padding"),
                (1, 5, 1, 114),
            )
            .with_edit_info(0, (18, 109, ": 20px 10px 30px 4")),
            reject(
                "a { grid-template-columns: repeat(3, 1fr); grid-template-rows: auto; grid-template-areas: \"left center right\"; }",
                None,
                expected("grid-template"),
                (1, 5, 1, 111),
            ),
            reject(
                "a { grid-template-columns: auto; grid-template-rows: repeat(3, 1fr); grid-template-areas: \"left center right\"; }",
                None,
                expected("grid-template"),
                (1, 5, 1, 111),
            ),
            reject(
                "a { text-decoration-color: purple; text-decoration-thickness: 1px; text-decoration-style: solid; text-decoration-line: underline; }",
                "a { text-decoration: underline solid purple 1px; }",
                expected("text-decoration"),
                (1, 5, 1, 130),
            )
            .with_edit_info(0, (19, 128, ": underline solid purple 1px")),
            reject(
                "a {\n\tfont-variant-ligatures: foo1;\n\tfont-variant-position: foo2;\n\tfont-variant-caps: foo3;\n\tfont-variant-numeric: foo4;\n\tfont-variant-alternates: foo5;\n\tfont-variant-east-asian: foo6;\n\tfont-variant-emoji: foo7;\n}",
                "a {\n\tfont-variant: foo1 foo2 foo3 foo4 foo5 foo6 foo7;\n}",
                expected("font-variant"),
                (2, 2, 8, 27),
            )
            .with_edit_info(0, (17, 204, ": foo1 foo2 foo3 foo4 foo5 foo6")),
            reject(
                "a { background: red; background-color: red; }",
                "a { background: red; }",
                unexpected_longhand("background-color", "background"),
                (1, 22, 1, 38),
            )
            .with_edit_info(0, (21, 44, "")),
            reject(
                "a { background-image: url(x); background-position: 0 0; background-size: contain; background-repeat: repeat; background-origin: padding-box; background-clip: border-box; background-attachment: scroll; background-color: transparent; }",
                None,
                expected("background"),
                (1, 5, 1, 232),
            ),
            reject(
                "a { background-image: url(a), url(b); background-position: 0 0, 5px 5px; background-size: cover, contain; background-repeat: no-repeat, repeat; background-origin: border-box, padding-box; background-clip: text, border-box; background-attachment: fixed, scroll; background-color: red; }",
                None,
                expected("background"),
                (1, 5, 1, 284),
            ),
            reject_warnings(
                "a { margin: 1px; margin-left: 1px; margin-right: 1px; }",
                "a { margin: 1px; }",
                vec![
                    (unexpected_longhand("margin-left", "margin"), (1, 18, 1, 29)),
                    (unexpected_longhand("margin-right", "margin"), (1, 36, 1, 48)),
                ],
            )
            .with_edit_info(0, (24, 42, "")),
            reject(
                "a { margin: 1px; margin-left: 2px; margin-right: 1px; }",
                "a { margin: 1px; margin-left: 2px; }",
                unexpected_longhand("margin-right", "margin"),
                (1, 36, 1, 48),
            )
            .with_edit_info(0, (35, 54, "")),
        ];

        Tester::new(RULE_NAME, json!([true]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_ignore_longhands_background() {
        Tester::new(
            RULE_NAME,
            json!([
                true,
                {
                    "ignoreLonghands": ["background-size", "background-origin", "background-clip"]
                }
            ]),
            [],
            [reject(
                "a { background-repeat: repeat; background-attachment: scroll; background-position: 0% 0%; background-color: transparent; background-image: none; background-size: contain; background-origin: border-box; background-clip: text; }",
                "a { background: none 0% 0% repeat scroll transparent; background-size: contain; background-origin: border-box; background-clip: text; }",
                expected("background"),
                (1, 5, 1, 145),
            )],
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_ignore_longhands_text_decoration_thickness() {
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreLonghands": "text-decoration-thickness" }]),
            ["a { text-decoration: underline 1px; text-decoration-thickness: 1px; }"],
            [
                reject(
                    "a { text-decoration-line: underline; text-decoration-style: solid; text-decoration-color: purple; }",
                    "a { text-decoration: underline solid purple; }",
                    expected("text-decoration"),
                    (1, 5, 1, 98),
                ),
                reject(
                    "a { text-decoration-color: purple; text-decoration-thickness: 1px; text-decoration-style: solid; text-decoration-line: underline; text-decoration-width: 1px; }",
                    "a { text-decoration: underline solid purple; text-decoration-thickness: 1px; text-decoration-width: 1px; }",
                    expected("text-decoration"),
                    (1, 98, 1, 130),
                ),
            ],
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_ignore_shorthands() {
        let pass = vec![
            "a { border-top-width: 7px; border-top-style: double; border-top-color: green; }",
            "a { padding-left: 10px; padding-right: 10px; padding-top: 20px; padding-bottom: 30px; }",
            "a { padding: 5px; padding-top: 5px; }",
        ];
        let fail = vec![reject(
            "a { margin-left: 10px; margin-right: 10px; margin-top: 20px; margin-bottom: 30px; }",
            None,
            expected("margin"),
            (1, 5, 1, 82),
        )];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreShorthands": ["/border/", "padding"] }]),
            pass,
            fail,
        )
        .test();

        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreShorthands": ["/border/"] }]),
            ["a { border-top-width: 7px; border-top-style: double; border-top-color: green; }"],
            [reject(
                "a { margin-left: 10px; margin-right: 10px; margin-top: 20px; margin-bottom: 30px; }",
                None,
                expected("margin"),
                (1, 5, 1, 82),
            )],
        )
        .test();
    }

    #[test]
    fn additional_edge_cases_and_resolvers() {
        let pass = [
            "a { grid-row-start: 1; grid-row-end: 2 !important; }",
            "a { grid-row-start: 1; grid-row-start: 2; grid-row-end: 3; }",
            "a { -webkit-grid-row-start: 1; grid-row-end: 2; }",
            "a { grid-row-start: 1; & b { grid-row-end: 2; } }",
            "a { margin-left: inherit; margin-right: 1px; margin-top: 2px; margin-bottom: 3px; }",
        ];
        let fail = [
            reject(
                "a { margin: 1px; margin-left: 2px; margin-left: 1px !important; }",
                "a { margin: 1px; margin-left: 2px; }",
                unexpected_longhand("margin-left", "margin"),
                (1, 36, 1, 47),
            ),
            reject(
                "a {\n  padding-left: 4px !important;\n  padding-top: 1px !important;\n  padding-right: 2px !important;\n  padding-bottom: 3px !important;\n  padding-bottom: 5px;\n}",
                "a {\n  padding: 1px 2px 3px 4px !important;\n  padding-bottom: 5px;\n}",
                expected("padding"),
                (2, 3, 5, 34),
            ),
            reject(
                "a {\n  padding-top: var(--space);\n  padding-right: 2px;\n  padding-bottom: 3px;\n  padding-left: 4px;\n}",
                "a {\n  padding: var(--space) 2px 3px 4px;\n}",
                expected("padding"),
                (2, 3, 5, 21),
            ),
            reject(
                "a { grid-template-rows: var(--header-h) 1fr; grid-template-columns: 1fr; grid-template-areas: \"header header\"; }",
                None,
                expected("grid-template"),
                (1, 5, 1, 111),
            ),
            reject(
                "a { grid-row-start: span 2; grid-row-end: 3; }",
                "a { grid-row: span 2 / 3; }",
                expected("grid-row"),
                (1, 5, 1, 45),
            ),
            reject(
                "a { border-top-width: var(--w); border-top-style: solid; border-top-color: red; }",
                "a { border-top: var(--w) solid red; }",
                expected("border-top"),
                (1, 5, 1, 80),
            ),
        ];
        Tester::new(RULE_NAME, json!([true]), pass, fail)
            .with_fix(true)
            .test();

        Tester::new(
            RULE_NAME,
            json!([true, {"ignoreShorthands": ["/border/", "padding"], "ignoreLonghands": ["grid-row-end"]}]),
            [
                "a { border-top-width: 7px; border-top-style: double; border-top-color: green; }",
                "a { padding: 5px; padding-top: 5px; }",
            ],
            [reject(
                "a { grid-row-start: 1; grid-row-end: 2; }",
                None,
                expected("grid-row"),
                (1, 5, 1, 23),
            )],
        )
        .with_fix(true)
        .test();
    }
}
