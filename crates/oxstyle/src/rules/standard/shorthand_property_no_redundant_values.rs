use crate::{
    context::LintContext,
    diagnostic::Fix,
    utils::{
        decl_value_raw, ident_name, is_standard_syntax_property, is_standard_syntax_value,
        secondary_str_list, unprefixed,
    },
};
use oxc_css_parser::{Span, ast::Declaration};
use serde_json::{Map, Value};

crate::define_oxstyle_rule! {
    /// Removes redundant values from supported shorthand properties.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/shorthand-property-no-redundant-values>
    ///
    /// ### What it does
    ///
    /// Set to `true`. Use `ignore: ["four-into-three-edge-values"]` to keep four values
    /// in directional shorthands when exactly three suffice. Auto-fix removes duplicates
    /// while keeping comments. Values with `var()` are not condensed; for slash-separated
    /// `border-radius`, this applies independently to each side of the slash.
    ///
    /// Example: `a { overflow: scroll scroll; }` is fixed to `a { overflow: scroll; }`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, require `margin: 1px` rather than
    /// `margin: 1px 1px 1px 1px`, as a shorthand
    /// [repeats the values you omit](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Cascade/Shorthand_properties#margin_and_padding_properties).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { margin: 1px 1px; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { margin: 1px; }
    /// ```
    "shorthand-property-no-redundant-values", style, fix = fix;
        #[derive(Debug, Clone)]
    pub struct ShorthandPropertyNoRedundantValues {
        ignore_four_into_three: bool,
    }
}

impl ShorthandPropertyNoRedundantValues {
    pub fn from_secondary(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore_four_into_three: secondary_str_list(secondary, "ignore")
                .iter()
                .any(|s| s == "four-into-three-edge-values"),
        }
    }
}

const SUPPORTED_SHORTHANDS: &[&str] = &[
    "margin",
    "margin-block",
    "margin-inline",
    "padding",
    "padding-block",
    "padding-inline",
    "border-color",
    "border-style",
    "border-width",
    "border-radius",
    "border-block-color",
    "border-block-style",
    "border-block-width",
    "border-inline-color",
    "border-inline-style",
    "border-inline-width",
    "gap",
    "grid-gap",
    "overflow",
    "overscroll-behavior",
    "scroll-margin",
    "scroll-margin-block",
    "scroll-margin-inline",
    "scroll-padding",
    "scroll-padding-block",
    "scroll-padding-inline",
    "inset",
    "inset-block",
    "inset-inline",
];

const FOUR_DIRECTIONAL_SHORTHAND_PROPERTIES: &[&str] = &[
    "margin",
    "padding",
    "border-color",
    "border-style",
    "border-width",
    "scroll-margin",
    "scroll-padding",
    "inset",
];

/// Top-level postcss-value-parser nodes; spaces and strings are dropped.
#[derive(Clone, Copy, PartialEq)]
enum Node<'a> {
    Word(&'a str),
    Function { raw: &'a str, var: bool },
    Div(u8),
    Comment(&'a str),
}

fn parse_nodes(value: &str) -> Vec<Node<'_>> {
    let bytes = value.as_bytes();
    let mut nodes = Vec::new();
    let mut i = 0;
    let skip_string = |mut j: usize| {
        let quote = bytes[j];
        j += 1;
        while j < bytes.len() && bytes[j] != quote {
            j += if bytes[j] == b'\\' { 2 } else { 1 };
        }
        (j + 1).min(bytes.len())
    };
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
        } else if value[i..].starts_with("/*") {
            let end = value[i + 2..]
                .find("*/")
                .map_or(bytes.len(), |e| i + 2 + e + 2);
            nodes.push(Node::Comment(&value[i..end]));
            i = end;
        } else if matches!(b, b'/' | b',' | b':') {
            nodes.push(Node::Div(b));
            i += 1;
        } else if matches!(b, b'"' | b'\'') {
            i = skip_string(i);
        } else {
            let start = i;
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && !matches!(bytes[i], b'/' | b',' | b':' | b'(' | b'"' | b'\'')
            {
                i += 1;
            }
            if bytes.get(i) == Some(&b'(') {
                let mut depth = 0usize;
                while i < bytes.len() {
                    if value[i..].starts_with("/*") {
                        i = value[i + 2..]
                            .find("*/")
                            .map_or(bytes.len(), |e| i + 2 + e + 2);
                        continue;
                    }
                    match bytes[i] {
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                i += 1;
                                break;
                            }
                        }
                        b'"' | b'\'' => {
                            i = skip_string(i);
                            continue;
                        }
                        _ => {}
                    }
                    i += 1;
                }
                let name = &value[start..value[start..].find('(').map_or(start, |p| start + p)];
                nodes.push(Node::Function {
                    raw: &value[start..i],
                    var: name.eq_ignore_ascii_case("var"),
                });
            } else if i == start {
                i += 1;
            } else {
                nodes.push(Node::Word(&value[start..i]));
            }
        }
    }
    nodes
}

fn can_condense<'a>(values: &[&'a str]) -> Vec<&'a str> {
    let get = |i: usize| values.get(i).copied().unwrap_or("");
    let (top, right, bottom, left) = (get(0), get(1), get(2), get(3));
    let [t, r, b, l] = [top, right, bottom, left].map(str::to_ascii_lowercase);
    let one = t == r && ((t == b && (b == l || l.is_empty())) || (b.is_empty() && l.is_empty()));
    let two = (t == b && r == l) || (t == b && l.is_empty() && t != r);
    let condensed = if one {
        vec![top]
    } else if two {
        vec![top, right]
    } else if r == l {
        vec![top, right, bottom]
    } else {
        vec![top, right, bottom, left]
    };
    condensed.into_iter().filter(|v| !v.is_empty()).collect()
}

/// The first values of each side of a slash, keeping comments in place.
fn condense_value(nodes: &[Node<'_>], counts: &[usize]) -> String {
    let mut tokens = Vec::new();
    let (mut side, mut kept) = (0, 0);
    for node in nodes {
        match *node {
            Node::Div(b'/') => {
                tokens.push("/");
                side += 1;
                kept = 0;
            }
            Node::Comment(raw) => tokens.push(raw),
            Node::Word(raw) | Node::Function { raw, .. }
                if kept < counts.get(side).copied().unwrap_or(0) =>
            {
                tokens.push(raw);
                kept += 1;
            }
            _ => {}
        }
    }
    tokens.join(" ")
}

fn value_of<'a>(node: &Node<'a>) -> Option<&'a str> {
    match *node {
        Node::Word(raw) | Node::Function { raw, .. } => Some(raw),
        _ => None,
    }
}

fn minimal_fix(base_offset: u32, old: &str, new: &str) -> Fix {
    let old_bytes = old.as_bytes();
    let new_bytes = new.as_bytes();
    let max_prefix = old_bytes.len().min(new_bytes.len());
    let mut prefix = 0;
    while prefix < max_prefix && old_bytes[prefix] == new_bytes[prefix] {
        prefix += 1;
    }
    while prefix > 0 && (!old.is_char_boundary(prefix) || !new.is_char_boundary(prefix)) {
        prefix -= 1;
    }

    let max_suffix = (old_bytes.len() - prefix).min(new_bytes.len() - prefix);
    let mut suffix = 0;
    while suffix < max_suffix
        && old_bytes[old_bytes.len() - 1 - suffix] == new_bytes[new_bytes.len() - 1 - suffix]
    {
        suffix += 1;
    }
    while suffix > 0
        && (!old.is_char_boundary(old_bytes.len() - suffix)
            || !new.is_char_boundary(new_bytes.len() - suffix))
    {
        suffix -= 1;
    }

    let start = base_offset + prefix as u32;
    let end = base_offset + (old_bytes.len() - suffix) as u32;
    let replacement = new[prefix..new_bytes.len() - suffix].to_string();
    Fix::single(Span { start, end }, replacement)
}

impl crate::rules::CssRule for ShorthandPropertyNoRedundantValues {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(ShorthandPropertyNoRedundantValues::from_secondary(
            secondary_map,
        ))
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

crate::impl_rule_runner!(ShorthandPropertyNoRedundantValues, run = [Declaration]);

impl ShorthandPropertyNoRedundantValues {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        let Some((value, span)) = decl_value_raw(ctx.source, decl) else {
            return;
        };
        if !value.contains(|c: char| c.is_whitespace())
            || !ctx.is_standard_declaration(decl)
            || !is_standard_syntax_property(prop)
            || !is_standard_syntax_value(value)
        {
            return;
        }
        let lower = prop.to_ascii_lowercase();
        let normalized = unprefixed(&lower);
        if !SUPPORTED_SHORTHANDS.contains(&normalized) {
            return;
        }
        let nodes = parse_nodes(value);
        let (shortest, counts, values_form) =
            if normalized == "border-radius" && nodes.contains(&Node::Div(b'/')) {
                let mut sides: [Vec<&str>; 2] = [Vec::new(), Vec::new()];
                let mut has_var = [false; 2];
                let mut side = 0;
                for node in &nodes {
                    match *node {
                        Node::Div(b'/') if side == 0 => side = 1,
                        Node::Div(_) => return,
                        Node::Function { raw, var } => {
                            has_var[side] |= var;
                            sides[side].push(raw);
                        }
                        Node::Word(raw) => sides[side].push(raw),
                        Node::Comment(_) => {}
                    }
                }
                let condensed = [0, 1].map(|s| {
                    if has_var[s] {
                        sides[s].clone()
                    } else {
                        can_condense(&sides[s])
                    }
                });
                let shortest = format!("{} / {}", condensed[0].join(" "), condensed[1].join(" "))
                    .trim()
                    .to_string();
                let values_form = [sides[0].join(" "), sides[1].join(" ")].join(" / ");
                (
                    shortest,
                    vec![condensed[0].len(), condensed[1].len()],
                    values_form,
                )
            } else {
                if nodes
                    .iter()
                    .any(|node| matches!(node, Node::Div(_) | Node::Function { var: true, .. }))
                {
                    return;
                }
                let values: Vec<&str> = nodes.iter().filter_map(value_of).collect();
                if values.len() <= 1 || values.len() > 4 {
                    return;
                }
                let shortest = can_condense(&values);
                if self.ignore_four_into_three
                    && FOUR_DIRECTIONAL_SHORTHAND_PROPERTIES.contains(&normalized)
                    && values.len() == 4
                    && shortest.len() == 3
                {
                    return;
                }
                (shortest.join(" "), vec![shortest.len()], values.join(" "))
            };
        if shortest.eq_ignore_ascii_case(&values_form) {
            return;
        }
        let (line, _) = ctx.line_index.line_col(ctx.source, span.start);
        if ctx.disables.is_suppressed(Self::NAME, line) {
            return;
        }
        let condensed = condense_value(&nodes, &counts);
        let decl_end = decl.span.end.max(span.end);
        let old_tail = &ctx.source[span.start as usize..decl_end as usize];
        let suffix_after_val = &ctx.source[span.end as usize..decl_end as usize];
        let new_tail = format!("{condensed}{suffix_after_val}");
        let fix = minimal_fix(span.start, old_tail, &new_tail);

        ctx.report_with_fix(
            Self::NAME,
            span,
            format!("Expected \"{value}\" to be \"{shortest}\""),
            Some(fix),
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::tester::{Tester, reject, reject_start};
    use serde_json::json;

    fn expected(actual: &str, expected: &str) -> String {
        format!("Expected \"{actual}\" to be \"{expected}\"")
    }

    #[test]
    fn default_options() {
        Tester::new(
            "shorthand-property-no-redundant-values",
            json!(true),
            [
                "a { margin: 1px; }",
                "a { margin: -1px; }",
                "a { margin: 1px 2px; }",
                "a { margin: 1px 1px 2px; }",
                "a { margin: 1px 2px 2px; }",
                "a { margin: 1px 2px 3px; }",
                "a { margin: 1px 1px 2px 2px; }",
                "a { margin: 1px 1px 1px 2px; }",
                "a { margin: 1px 2px 2px 1px; }",
                "a { margin: 1px 2px 3px 1px; }",
                "a { margin: 1px 2px 2px 3px; }",
                "a { margin: 1px 2px 3px 3px; }",
                "a { margin: 1px 2px 3px 4px; }",
                "a { margin: 1px 1em 1pt 1pc; }",
                "a { padding: 1px 2px 3px 4px; }",
                "a { padding: 1px 1em 1pt 1pc; }",
                "a { margin: calc(2px + 1px) calc(1px + 1px); }",
                "a { inset: 0; }",
                "a { inset: 1px 2px; }",
                "a { inset: 1px 2px 3px; }",
                "a { inset: 1px 2px 3px 4px; }",
                "a { margin: 1px 1px 1px 1px 1px; }",
                "a { property: 1px 1px 1px 1px; }",
                "a { border-radius: 1px / 1px; }",
                "a { border-radius: 1px /* foo */ 2px / 3px; }",
                "a { margin: var(--margin) var(--margin); }",
                "a { border-radius: var(--foo) var(--foo) / var(--foo) var(--foo); }",
                "a { border-radius: 1px 1px , 1px 1px; }",
                "a { border-radius: 0 / 0 / 0; }",
                "a { border-color: #FFFFFF transparent transparent; }",
                "a { background: url(img.gif), url(img.gif); }",
                "a { font: 12pt/10pt 'Font', 'Font', 'Font'; }",
                "a { border: 5px solid red; }",
                "a { list-style: square outside; }",
                "a { transition: opacity 0.35s, transform 0.35s; }",
            ],
            [
                reject(
                    "a { margin: 1px /* foo */ 1px; }",
                    "a { margin: 1px /* foo */; }",
                    expected("1px /* foo */ 1px", "1px"),
                    (1, 13, 1, 30),
                )
                .with_edit_info(0, (25, 29, "")),
                reject(
                    "a { border-radius: 1px /* foo */ 1px / 2px 2px; }",
                    "a { border-radius: 1px /* foo */ / 2px; }",
                    expected("1px /* foo */ 1px / 2px 2px", "1px / 2px"),
                    (1, 20, 1, 47),
                )
                .with_edit_info(0, (33, 42, "/")),
                reject(
                    "a { overflow: scroll scroll; }",
                    "a { overflow: scroll; }",
                    expected("scroll scroll", "scroll"),
                    (1, 15, 1, 28),
                )
                .with_edit_info(0, (20, 27, "")),
                reject(
                    "a { gap: 1rem 1rem; }",
                    "a { gap: 1rem; }",
                    expected("1rem 1rem", "1rem"),
                    (1, 10, 1, 19),
                )
                .with_edit_info(0, (13, 18, "")),
                reject(
                    "a { margin: 1px 1px; }",
                    "a { margin: 1px; }",
                    expected("1px 1px", "1px"),
                    (1, 13, 1, 20),
                )
                .with_edit_info(0, (15, 19, "")),
                reject_start(
                    "a { margin: 1Px 1pX; }",
                    "a { margin: 1Px; }",
                    expected("1Px 1pX", "1Px"),
                    (1, 13),
                )
                .with_edit_info(0, (15, 19, "")),
                reject_start(
                    "a { margin: 1PX 1PX; }",
                    "a { margin: 1PX; }",
                    expected("1PX 1PX", "1PX"),
                    (1, 13),
                )
                .with_edit_info(0, (15, 19, "")),
                reject_start(
                    "a { mArGiN: 1px 1px; }",
                    "a { mArGiN: 1px; }",
                    expected("1px 1px", "1px"),
                    (1, 13),
                )
                .with_edit_info(0, (15, 19, "")),
                reject_start(
                    "a { MARGIN: 1px 1px; }",
                    "a { MARGIN: 1px; }",
                    expected("1px 1px", "1px"),
                    (1, 13),
                )
                .with_edit_info(0, (15, 19, "")),
                reject_start(
                    "a { margin: 1px 1px 1px; }",
                    "a { margin: 1px; }",
                    expected("1px 1px 1px", "1px"),
                    (1, 13),
                )
                .with_edit_info(0, (15, 23, "")),
                reject_start(
                    "a { margin: 1px 2px 1px; }",
                    "a { margin: 1px 2px; }",
                    expected("1px 2px 1px", "1px 2px"),
                    (1, 13),
                )
                .with_edit_info(0, (19, 23, "")),
                reject_start(
                    "a { margin: 1px 2pX 1px; }",
                    "a { margin: 1px 2pX; }",
                    expected("1px 2pX 1px", "1px 2pX"),
                    (1, 13),
                )
                .with_edit_info(0, (19, 23, "")),
                reject_start(
                    "a { margin: 1px 2PX 1px; }",
                    "a { margin: 1px 2PX; }",
                    expected("1px 2PX 1px", "1px 2PX"),
                    (1, 13),
                )
                .with_edit_info(0, (19, 23, "")),
                reject_start(
                    "a { margin: 1px 1px 1px 1px; }",
                    "a { margin: 1px; }",
                    expected("1px 1px 1px 1px", "1px"),
                    (1, 13),
                )
                .with_edit_info(0, (15, 27, "")),
                reject_start(
                    "a { margin: 1px 2px 1px 2px; }",
                    "a { margin: 1px 2px; }",
                    expected("1px 2px 1px 2px", "1px 2px"),
                    (1, 13),
                )
                .with_edit_info(0, (19, 27, "")),
                reject_start(
                    "a { margin: 1px 2px 2px 2px; }",
                    "a { margin: 1px 2px 2px; }",
                    expected("1px 2px 2px 2px", "1px 2px 2px"),
                    (1, 13),
                )
                .with_edit_info(0, (23, 27, "")),
                reject_start(
                    "a { margin: 1px 2px 3px 2px; }",
                    "a { margin: 1px 2px 3px; }",
                    expected("1px 2px 3px 2px", "1px 2px 3px"),
                    (1, 13),
                )
                .with_edit_info(0, (23, 27, "")),
                reject(
                    "a { margin: 1px  1px   1px    1px; }",
                    "a { margin: 1px; }",
                    expected("1px  1px   1px    1px", "1px"),
                    (1, 13, 1, 34),
                )
                .with_edit_info(0, (15, 33, "")),
                reject_start(
                    "a { margin: 100% 100% 100% 100%; }",
                    "a { margin: 100%; }",
                    expected("100% 100% 100% 100%", "100%"),
                    (1, 13),
                )
                .with_edit_info(0, (16, 31, "")),
                reject(
                    "a { margin: 1px 1px !important; }",
                    "a { margin: 1px !important; }",
                    expected("1px 1px", "1px"),
                    (1, 13, 1, 20),
                )
                .with_edit_info(0, (16, 20, "")),
                reject(
                    "a { margin: 1px 1px 1px 1px !important; }",
                    "a { margin: 1px !important; }",
                    expected("1px 1px 1px 1px", "1px"),
                    (1, 13, 1, 28),
                )
                .with_edit_info(0, (16, 28, "")),
                reject_start(
                    "a { padding: 1px 1px 1px 1px; }",
                    "a { padding: 1px; }",
                    expected("1px 1px 1px 1px", "1px"),
                    (1, 14),
                )
                .with_edit_info(0, (16, 28, "")),
                reject_start(
                    "a { border-color: transparent transparent transparent transparent; }",
                    "a { border-color: transparent; }",
                    expected(
                        "transparent transparent transparent transparent",
                        "transparent",
                    ),
                    (1, 19),
                )
                .with_edit_info(0, (29, 65, "")),
                reject_start(
                    "a { border-color: transparent tRaNsPaReNt TRANSPARENT transparent; }",
                    "a { border-color: transparent; }",
                    expected(
                        "transparent tRaNsPaReNt TRANSPARENT transparent",
                        "transparent",
                    ),
                    (1, 19),
                )
                .with_edit_info(0, (29, 65, "")),
                reject_start(
                    "a { border-color: tRaNsPaReNt TRANSPARENT TRANSPARENT transparent; }",
                    "a { border-color: tRaNsPaReNt; }",
                    expected(
                        "tRaNsPaReNt TRANSPARENT TRANSPARENT transparent",
                        "tRaNsPaReNt",
                    ),
                    (1, 19),
                )
                .with_edit_info(0, (29, 65, "")),
                reject_start(
                    "a { border-color: tRaNsPaReNt tRaNsPaReNt tRaNsPaReNt tRaNsPaReNt; }",
                    "a { border-color: tRaNsPaReNt; }",
                    expected(
                        "tRaNsPaReNt tRaNsPaReNt tRaNsPaReNt tRaNsPaReNt",
                        "tRaNsPaReNt",
                    ),
                    (1, 19),
                )
                .with_edit_info(0, (29, 65, "")),
                reject_start(
                    "a { border-color: TRANSPARENT TRANSPARENT TRANSPARENT TRANSPARENT; }",
                    "a { border-color: TRANSPARENT; }",
                    expected(
                        "TRANSPARENT TRANSPARENT TRANSPARENT TRANSPARENT",
                        "TRANSPARENT",
                    ),
                    (1, 19),
                )
                .with_edit_info(0, (29, 65, "")),
                reject_start(
                    "a { border-color: inherit inherit inherit inherit; }",
                    "a { border-color: inherit; }",
                    expected("inherit inherit inherit inherit", "inherit"),
                    (1, 19),
                )
                .with_edit_info(0, (25, 49, "")),
                reject_start(
                    "a { border-color: #fff #fff #fff #fff; }",
                    "a { border-color: #fff; }",
                    expected("#fff #fff #fff #fff", "#fff"),
                    (1, 19),
                )
                .with_edit_info(0, (22, 37, "")),
                reject_start(
                    "a { border-radius: 1px 1px 1px 1px; }",
                    "a { border-radius: 1px; }",
                    expected("1px 1px 1px 1px", "1px"),
                    (1, 20),
                )
                .with_edit_info(0, (22, 34, "")),
                reject_start(
                    "a { -webkit-border-radius: 1px 1px 1px 1px; }",
                    "a { -webkit-border-radius: 1px; }",
                    expected("1px 1px 1px 1px", "1px"),
                    (1, 28),
                )
                .with_edit_info(0, (30, 42, "")),
                reject_start(
                    "a { border-style: solid solid solid solid; }",
                    "a { border-style: solid; }",
                    expected("solid solid solid solid", "solid"),
                    (1, 19),
                )
                .with_edit_info(0, (23, 41, "")),
                reject_start(
                    "a { border-width: 1px 1px 1px 1px; }",
                    "a { border-width: 1px; }",
                    expected("1px 1px 1px 1px", "1px"),
                    (1, 19),
                )
                .with_edit_info(0, (21, 33, "")),
                reject_start(
                    "a { border-width: thin thin thin thin; }",
                    "a { border-width: thin; }",
                    expected("thin thin thin thin", "thin"),
                    (1, 19),
                )
                .with_edit_info(0, (22, 37, "")),
                reject_start(
                    "a { margin: 1em 0 2em 0; }",
                    "a { margin: 1em 0 2em; }",
                    expected("1em 0 2em 0", "1em 0 2em"),
                    (1, 13),
                )
                .with_edit_info(0, (21, 23, "")),
                reject_start(
                    "a { margin: -1px -1px -1px -1px; }",
                    "a { margin: -1px; }",
                    expected("-1px -1px -1px -1px", "-1px"),
                    (1, 13),
                )
                .with_edit_info(0, (16, 31, "")),
                reject_start(
                    "a { margin: -1px -1px -1px; }",
                    "a { margin: -1px; }",
                    expected("-1px -1px -1px", "-1px"),
                    (1, 13),
                )
                .with_edit_info(0, (16, 26, "")),
                reject_start(
                    "a { margin: 0 -1px 0 -1px; }",
                    "a { margin: 0 -1px; }",
                    expected("0 -1px 0 -1px", "0 -1px"),
                    (1, 13),
                )
                .with_edit_info(0, (18, 25, "")),
                reject_start(
                    "a { margin: -1em 0 2em 0; }",
                    "a { margin: -1em 0 2em; }",
                    expected("-1em 0 2em 0", "-1em 0 2em"),
                    (1, 13),
                )
                .with_edit_info(0, (22, 24, "")),
                reject_start(
                    "a { inset: 0 0 0 0; }",
                    "a { inset: 0; }",
                    expected("0 0 0 0", "0"),
                    (1, 12),
                )
                .with_edit_info(0, (12, 18, "")),
                reject_start(
                    "a { inset: 1px 0 1px 0; }",
                    "a { inset: 1px 0; }",
                    expected("1px 0 1px 0", "1px 0"),
                    (1, 12),
                )
                .with_edit_info(0, (16, 22, "")),
                reject(
                    "a { margin: calc(1px + 1px) calc(1px + 1px); }",
                    "a { margin: calc(1px + 1px); }",
                    expected("calc(1px + 1px) calc(1px + 1px)", "calc(1px + 1px)"),
                    (1, 13, 1, 44),
                )
                .with_edit_info(0, (27, 43, "")),
                reject(
                    "a { margin: some-function(1px + 1px) some-function(1px + 1px); }",
                    "a { margin: some-function(1px + 1px); }",
                    expected(
                        "some-function(1px + 1px) some-function(1px + 1px)",
                        "some-function(1px + 1px)",
                    ),
                    (1, 13, 1, 62),
                )
                .with_edit_info(0, (36, 61, "")),
                reject(
                    "a { border-radius: 1px 1px / 1px; }",
                    "a { border-radius: 1px / 1px; }",
                    expected("1px 1px / 1px", "1px / 1px"),
                    (1, 20, 1, 33),
                )
                .with_edit_info(0, (23, 27, "")),
                reject(
                    "a { border-radius: 1px 1px 1px 1px / 2px 2px 2px 2px; }",
                    "a { border-radius: 1px / 2px; }",
                    expected("1px 1px 1px 1px / 2px 2px 2px 2px", "1px / 2px"),
                    (1, 20, 1, 53),
                )
                .with_edit_info(0, (23, 48, "/")),
                reject(
                    "a { border-radius: 1px 1px 1px 1px / 2px; }",
                    "a { border-radius: 1px / 2px; }",
                    expected("1px 1px 1px 1px / 2px", "1px / 2px"),
                    (1, 20, 1, 41),
                )
                .with_edit_info(0, (23, 35, "")),
                reject(
                    "a { border-radius: 1px 2px / 2px 2px 2px 2px; }",
                    "a { border-radius: 1px 2px / 2px; }",
                    expected("1px 2px / 2px 2px 2px 2px", "1px 2px / 2px"),
                    (1, 20, 1, 45),
                )
                .with_edit_info(0, (32, 44, "")),
                reject(
                    "a { border-radius: calc(1px + 1px) calc(1px + 1px) / calc(1px + 1px) calc(1px + 1px); }",
                    "a { border-radius: calc(1px + 1px) / calc(1px + 1px); }",
                    expected(
                        "calc(1px + 1px) calc(1px + 1px) / calc(1px + 1px) calc(1px + 1px)",
                        "calc(1px + 1px) / calc(1px + 1px)",
                    ),
                    (1, 20, 1, 85),
                )
                .with_edit_info(0, (35, 68, "/")),
                reject(
                    "a { border-radius: 1px 1px / calc(1px + 1px) calc(1px + 1px); }",
                    "a { border-radius: 1px / calc(1px + 1px); }",
                    expected(
                        "1px 1px / calc(1px + 1px) calc(1px + 1px)",
                        "1px / calc(1px + 1px)",
                    ),
                    (1, 20, 1, 61),
                )
                .with_edit_info(0, (23, 44, "/")),
                reject(
                    "a { border-radius: 1px 1px / var(--foo) var(--foo); }",
                    "a { border-radius: 1px / var(--foo) var(--foo); }",
                    expected(
                        "1px 1px / var(--foo) var(--foo)",
                        "1px / var(--foo) var(--foo)",
                    ),
                    (1, 20, 1, 51),
                )
                .with_edit_info(0, (23, 27, "")),
                reject(
                    "a { border-radius: var(--foo) var(--foo) / calc(1px + 1px) calc(1px + 1px); }",
                    "a { border-radius: var(--foo) var(--foo) / calc(1px + 1px); }",
                    expected(
                        "var(--foo) var(--foo) / calc(1px + 1px) calc(1px + 1px)",
                        "var(--foo) var(--foo) / calc(1px + 1px)",
                    ),
                    (1, 20, 1, 75),
                )
                .with_edit_info(0, (58, 74, "")),
            ],
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn less_syntax() {
        Tester::new(
            "shorthand-property-no-redundant-values",
            json!(true),
            [
                "@margin: 1px 1px 1px 1px;",
                "a { margin: @variable @variable @variable @variable; }",
                "a { @margin: 1px 1px 1px 1px; }",
                "a { @margin: @variable + 10 @variable + 10; }",
            ],
            [],
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_syntax() {
        Tester::new(
            "shorthand-property-no-redundant-values",
            json!(true),
            [
                "$margin: 1px 1px 1px 1px;",
                "a { margin: $variable $variable $variable $variable; }",
                "a { $margin: 1px 1px 1px 1px; }",
                "a { $margin: $variable + 10 $variable + 10; }",
                "a { #{$margin}: 1px 1px 1px 1px; }",
                "a { margin-#{$margin}: 1px 1px 1px 1px; }",
                "a { #{$margin}-margin: 1px 1px 1px 1px; }",
            ],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn ignore_four_into_three_edge_values() {
        Tester::new(
            "shorthand-property-no-redundant-values",
            json!([true, { "ignore": ["four-into-three-edge-values"] }]),
            ["a { margin: 1px 2px 3px 2px; }", "a { inset: auto 0 0 0; }"],
            [
                reject_start(
                    "a { margin: 1px 1px; }",
                    "a { margin: 1px; }",
                    expected("1px 1px", "1px"),
                    (1, 13),
                ),
                reject_start(
                    "a { margin: 1px 1px 1px 1px; }",
                    "a { margin: 1px; }",
                    expected("1px 1px 1px 1px", "1px"),
                    (1, 13),
                ),
                reject_start(
                    "a { margin: 1px 2px 1px 2px; }",
                    "a { margin: 1px 2px; }",
                    expected("1px 2px 1px 2px", "1px 2px"),
                    (1, 13),
                ),
                reject_start(
                    "a { margin: 1px 1px 1px; }",
                    "a { margin: 1px; }",
                    expected("1px 1px 1px", "1px"),
                    (1, 13),
                ),
                reject_start(
                    "a { border-radius: 1px 2px 3px 2px; }",
                    "a { border-radius: 1px 2px 3px; }",
                    expected("1px 2px 3px 2px", "1px 2px 3px"),
                    (1, 20),
                ),
            ],
        )
        .with_fix(true)
        .test();
    }
}
