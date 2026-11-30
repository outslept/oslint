//! Disallows missing `var` function for custom properties (`custom-property-no-missing-var-function`).
//!
//! # Checked Constructs
//!
//! 1. **Known custom property collection (`getDeclaredCustomPropertyNames`)**:
//!    Collects all custom property names (`--*`) declared as declaration
//!    properties or registered via `@property` at-rules within the same
//!    stylesheet.
//! 2. **Skipped properties (`isPropertyAcceptingDashedIdent`)**:
//!    Skips declarations whose property grammar natively accepts a
//!    `<dashed-ident>` or `<custom-ident>` (such as `transition`,
//!    `animation-name`, `container-name`, `scroll-timeline-name`,
//!    `view-transition-name`, `position-try`, `anchor-name`, `grid-area`, etc.).
//! 3. **Special function argument positions**:
//!    - `var(--foo, <fallback>)`: Skips the first argument (`--foo`) and
//!      recursively checks fallback arguments.
//!    - `running(...)`: Skips `<custom-ident>` arguments such as
//!      `running(--foo)`, only drilling into fallback arguments when the first
//!      argument is `var(...)` (`running(var(--foo, --bar))`).
//!    - `anchor(...)` and `anchor-size(...)`: Skips `<anchor-name>` dashed
//!      identifiers appearing before the fallback comma, while still checking
//!      expressions (e.g. `calc(50% + --foo)`) and fallback arguments after
//!      the comma.
//!    - `style(...)`: Skips the custom property name before `:` in container
//!      style queries (`style(--foo: ...)`), while checking the value after `:`.

use std::collections::HashSet;

use oxc_css_parser::Span;
use oxc_css_parser::ast::Stylesheet;

use crate::context::LintContext;
use crate::rules::Rule;

crate::define_stx_lint! {
    /// Flag references to known custom properties that omit `var()`.
    ///
    /// Enable with `true`; there are no rule-specific secondary options. The
    /// rule only knows names declared or registered in the same stylesheet.
    /// It skips properties that accept dashed identifiers, such as `animation-name`,
    /// and dashed names in special function positions, such as an `anchor()` name.
    ///
    /// ```css
    /// :root { --accent: red; }
    /// a { color: --accent; }      /* reported */
    /// a { color: var(--accent); } /* accepted */
    /// ```
    "custom-property-no-missing-var-function", correctness, recommended = true, short_description = "Disallow missing var function for custom properties";
    #[derive(Debug, Default)]
    pub struct CustomPropertyNoMissingVarFunction;
}

/// Formats the diagnostic message when a known custom property is used without `var()`.
#[must_use]
pub fn rejected_message(custom_property: &str) -> String {
    format!("Missing var function for \"{custom_property}\"")
}

/// CSS properties whose grammar accepts `<dashed-ident>` or `<custom-ident>`
/// when matched against `--test` by `css-tree`.
const PROPERTIES_ACCEPTING_DASHED_IDENT: &[&str] = &[
    "transition",
    "transition-property",
    "-webkit-transition",
    "-webkit-transition-property",
    "-moz-transition",
    "-moz-transition-property",
    "-o-transition",
    "-o-transition-property",
    "animation",
    "animation-name",
    "-webkit-animation",
    "-webkit-animation-name",
    "-moz-animation",
    "-moz-animation-name",
    "-o-animation",
    "-o-animation-name",
    "animation-timeline",
    "view-transition-name",
    "view-transition-class",
    "container",
    "container-name",
    "scroll-timeline",
    "scroll-timeline-name",
    "view-timeline",
    "view-timeline-name",
    "timeline-scope",
    "position-try",
    "position-try-fallbacks",
    "position-anchor",
    "anchor-name",
    "anchor-scope",
    "counter-reset",
    "counter-increment",
    "counter-set",
    "list-style",
    "list-style-type",
    "grid",
    "grid-row",
    "grid-row-start",
    "grid-row-end",
    "grid-column",
    "grid-column-start",
    "grid-column-end",
    "grid-area",
    "grid-template",
    "grid-template-areas",
    "grid-template-rows",
    "grid-template-columns",
    "will-change",
    "font-palette",
    "font-family",
    "color-profile",
    "voice-family",
    "page",
];

/// Returns `true` if `prop` natively accepts a `<dashed-ident>` or `<custom-ident>`.
#[inline]
#[must_use]
fn is_property_accepting_dashed_ident(prop: &str) -> bool {
    PROPERTIES_ACCEPTING_DASHED_IDENT
        .iter()
        .any(|p| p.eq_ignore_ascii_case(prop))
}

/// Advances past a backslash escape sequence in `s` starting at byte index `i`,
/// respecting UTF-8 character boundaries.
#[inline]
#[must_use]
fn skip_escape(s: &str, i: usize) -> usize {
    if i + 1 >= s.len() {
        s.len()
    } else {
        i + 1 + s[i + 1..].chars().next().map_or(1, char::len_utf8)
    }
}

/// A parsed declaration value node modeled after `postcss-value-parser`.
#[derive(Debug)]
enum ValNode<'a> {
    /// A word token and its byte offset relative to the start of the declaration value.
    Word { value: &'a str, offset: usize },
    /// A divider token (`,`, `/`, or `:`).
    Div { value: &'a str },
    /// A function call or parenthesized group and its child nodes.
    Function {
        name: &'a str,
        args: Vec<ValNode<'a>>,
    },
}

impl ValNode<'_> {
    /// Returns `true` if this node is a word starting with `--`.
    #[inline]
    #[must_use]
    fn is_dashed_ident(&self) -> bool {
        matches!(self, Self::Word { value, .. } if value.starts_with("--"))
    }

    /// Returns `true` if this node is a comma divider (`,`).
    #[inline]
    #[must_use]
    fn is_comma(&self) -> bool {
        matches!(self, Self::Div { value: "," })
    }
}

/// Advances from an opening `(` at `i` to the byte index immediately following
/// its matching `)` (or `s.len()` if unclosed), skipping escapes, strings, and comments.
#[must_use]
fn skip_parens(s: &str, mut i: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut depth = 0usize;

    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if b == b'"' || b == b'\'' {
            let quote = b;
            i += 1;
            while i < len {
                if bytes[i] == b'\\' {
                    i = skip_escape(s, i);
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                i += 1;
                break;
            }
        }
        i += 1;
    }

    i.min(len)
}

/// Parses a CSS value string into a tree of [`ValNode`]s with byte offsets relative to `base_offset`.
#[must_use]
fn parse_value_nodes<'a>(s: &'a str, base_offset: usize) -> Vec<ValNode<'a>> {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut nodes = Vec::new();

    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }

        // Block comment `/* ... */`
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }

        // Quoted string
        if b == b'"' || b == b'\'' {
            let quote = b;
            i += 1;
            while i < len {
                if bytes[i] == b'\\' {
                    i = skip_escape(s, i);
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }

        // Dividers: `,`, `/`, `:`
        if b == b',' || b == b'/' || b == b':' {
            nodes.push(ValNode::Div {
                value: &s[i..i + 1],
            });
            i += 1;
            continue;
        }

        // Standalone parenthesized group `(...)`
        if b == b'(' {
            let open_paren = i;
            let close_paren = skip_parens(s, open_paren);
            let inner_end = if close_paren > open_paren + 1 && bytes[close_paren - 1] == b')' {
                close_paren - 1
            } else {
                close_paren
            };
            let args =
                parse_value_nodes(&s[open_paren + 1..inner_end], base_offset + open_paren + 1);
            nodes.push(ValNode::Function { name: "", args });
            i = close_paren;
            continue;
        }

        if b == b')' {
            i += 1;
            continue;
        }

        // Word or Function
        let start = i;
        while i < len {
            let c = bytes[i];
            if c == b'\\' {
                i = skip_escape(s, i);
                continue;
            }
            if c.is_ascii_whitespace()
                || c == b','
                || c == b'/'
                || c == b':'
                || c == b'('
                || c == b')'
                || c == b'"'
                || c == b'\''
            {
                break;
            }
            i += 1;
        }

        if i < len && bytes[i] == b'(' {
            let func_name = &s[start..i];
            let open_paren = i;
            let close_paren = skip_parens(s, open_paren);
            let inner_end = if close_paren > open_paren + 1 && bytes[close_paren - 1] == b')' {
                close_paren - 1
            } else {
                close_paren
            };

            // In `postcss-value-parser`, `url(...)` with an unquoted URL keeps the
            // entire URL as a single word token rather than splitting on `:` or `/`.
            let args = if func_name.eq_ignore_ascii_case("url") {
                let inner = &s[open_paren + 1..inner_end];
                let trimmed_inner = trim_whitespace_and_comments(inner);
                if trimmed_inner.is_empty()
                    || trimmed_inner.starts_with('"')
                    || trimmed_inner.starts_with('\'')
                {
                    Vec::new()
                } else {
                    let offset_in_inner = trimmed_inner.as_ptr() as usize - inner.as_ptr() as usize;
                    vec![ValNode::Word {
                        value: trimmed_inner,
                        offset: base_offset + open_paren + 1 + offset_in_inner,
                    }]
                }
            } else {
                parse_value_nodes(&s[open_paren + 1..inner_end], base_offset + open_paren + 1)
            };

            nodes.push(ValNode::Function {
                name: func_name,
                args,
            });
            i = close_paren;
        } else if i > start {
            nodes.push(ValNode::Word {
                value: &s[start..i],
                offset: base_offset + start,
            });
        }
    }

    nodes
}

/// Trims leading and trailing ASCII whitespace and `/* ... */` block comments from `s`.
#[must_use]
fn trim_whitespace_and_comments(mut s: &str) -> &str {
    loop {
        s = s.trim_start();
        if let Some(rest) = s.strip_prefix("/*") {
            if let Some(end) = rest.find("*/") {
                s = &rest[end + 2..];
                continue;
            }
            return "";
        }
        break;
    }
    loop {
        s = s.trim_end();
        if s.ends_with("*/")
            && let Some(start) = s.rfind("/*")
        {
            s = &s[..start];
            continue;
        }
        break;
    }
    s
}

/// Strips a trailing `!important` annotation (and any surrounding whitespace) from a raw value slice.
#[must_use]
fn strip_trailing_important(s: &str) -> &str {
    let trimmed = s.trim_end();
    if trimmed.len() >= 9 {
        let (head, tail) = trimmed.split_at(trimmed.len() - 9);
        if tail.eq_ignore_ascii_case("important") {
            let head_trimmed = head.trim_end();
            if let Some(before_bang) = head_trimmed.strip_suffix('!') {
                return before_bang.trim_end();
            }
        }
    }
    trimmed
}

/// A scanned declaration record within the stylesheet.
struct DeclRecord<'a> {
    prop: &'a str,
    value: &'a str,
    value_start: usize,
}

/// Recursively checks a parsed value node for known custom properties missing `var()`.
fn check_node<'a>(
    node: &ValNode<'a>,
    value_start: usize,
    known: &HashSet<&'a str>,
    rule_name: &'static str,
    ctx: &mut LintContext<'a>,
) {
    match node {
        ValNode::Function { name, args } => {
            if name.eq_ignore_ascii_case("var") {
                for arg in args.iter().skip(1) {
                    check_node(arg, value_start, known, rule_name, ctx);
                }
                return;
            }
            if name.eq_ignore_ascii_case("running") {
                if let Some(ValNode::Function {
                    name: child_name,
                    args: child_args,
                }) = args.first()
                    && child_name.eq_ignore_ascii_case("var")
                {
                    for arg in child_args.iter().skip(1) {
                        check_node(arg, value_start, known, rule_name, ctx);
                    }
                }
                return;
            }
            if name.eq_ignore_ascii_case("anchor") || name.eq_ignore_ascii_case("anchor-size") {
                let comma_index = args.iter().position(ValNode::is_comma);
                for (idx, arg) in args.iter().enumerate() {
                    let is_anchor_name =
                        arg.is_dashed_ident() && comma_index.is_none_or(|c| idx < c);
                    if !is_anchor_name {
                        check_node(arg, value_start, known, rule_name, ctx);
                    }
                }
                return;
            }
            if name.eq_ignore_ascii_case("style") {
                let mut found_colon = false;
                for arg in args {
                    if let ValNode::Div { value: ":" } = arg {
                        found_colon = true;
                    } else if !found_colon && arg.is_dashed_ident() {
                        // Skip the custom property name before `:` in a `style()` query.
                    } else if found_colon {
                        check_node(arg, value_start, known, rule_name, ctx);
                    }
                }
                return;
            }
            for arg in args {
                check_node(arg, value_start, known, rule_name, ctx);
            }
        }
        ValNode::Word { value, offset } => {
            if !value.starts_with("--") {
                return;
            }
            // `postcss-value-parser` includes trailing semicolons in word tokens (e.g. inside `if(...)`).
            let clean_value = value.trim_end_matches(';');
            if !known.contains(clean_value) {
                return;
            }
            let start = (value_start + *offset) as u32;
            let end = start + clean_value.len() as u32;
            ctx.report(
                rule_name,
                Span { start, end },
                rejected_message(clean_value),
            );
        }
        ValNode::Div { .. } => {}
    }
}

/// Extracts custom property names (`--*`) from an `@property` statement slice.
fn collect_at_property_names<'a>(stmt_slice: &'a str, known: &mut HashSet<&'a str>) {
    if let Some(rest) = stmt_slice.strip_prefix('@') {
        let name_len = rest
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == b'-' || *c == b'_')
            .count();
        let at_name = &rest[..name_len];
        if at_name.eq_ignore_ascii_case("property") {
            let params = &rest[name_len..];
            for node in parse_value_nodes(params, 0) {
                if let ValNode::Word { value, .. } = node
                    && value.starts_with("--")
                {
                    known.insert(value);
                }
            }
        }
    }
}

impl Rule for CustomPropertyNoMissingVarFunction {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        let bytes = source.as_bytes();
        let len = bytes.len();

        let mut known_custom_properties: HashSet<&'a str> = HashSet::new();
        let mut decls: Vec<DeclRecord<'a>> = Vec::new();
        let mut block_depth = 0usize;
        let mut i = 0;

        while i < len {
            let b = bytes[i];
            if b.is_ascii_whitespace() {
                i += 1;
                continue;
            }
            if b == b'}' {
                block_depth = block_depth.saturating_sub(1);
                i += 1;
                continue;
            }
            // Block comment `/* ... */`
            if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
                continue;
            }
            // Single-line comment `// ...` (SCSS / Less)
            if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }

            let stmt_start = i;
            let mut paren_depth = 0usize;
            let mut first_colon: Option<usize> = None;

            while i < len {
                let c = bytes[i];
                if c == b'\\' {
                    i = skip_escape(source, i);
                    continue;
                }
                if c == b'"' || c == b'\'' {
                    let quote = c;
                    i += 1;
                    while i < len {
                        if bytes[i] == b'\\' {
                            i = skip_escape(source, i);
                            continue;
                        }
                        if bytes[i] == quote {
                            i += 1;
                            break;
                        }
                        i += 1;
                    }
                    continue;
                }
                if c == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                    i += 2;
                    while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                        i += 1;
                    }
                    i = (i + 2).min(len);
                    continue;
                }
                if c == b'/'
                    && i + 1 < len
                    && bytes[i + 1] == b'/'
                    && paren_depth == 0
                    && (i == 0 || bytes[i - 1] != b':')
                {
                    while i < len && bytes[i] != b'\n' {
                        i += 1;
                    }
                    continue;
                }
                if c == b'(' {
                    paren_depth += 1;
                } else if c == b')' {
                    paren_depth = paren_depth.saturating_sub(1);
                } else if paren_depth == 0 {
                    if c == b':' && first_colon.is_none() {
                        first_colon = Some(i);
                    } else if c == b'{' || c == b';' || c == b'}' {
                        break;
                    }
                }
                i += 1;
            }

            let stmt_slice = &source[stmt_start..i];
            if stmt_slice.starts_with('@') {
                collect_at_property_names(stmt_slice, &mut known_custom_properties);
            }

            if i < len && bytes[i] == b'{' {
                block_depth += 1;
                i += 1;
            } else {
                // Declaration ending in `;` or before `}`
                if block_depth > 0
                    && !stmt_slice.starts_with('@')
                    && let Some(colon_pos) = first_colon
                {
                    let prop = trim_whitespace_and_comments(&source[stmt_start..colon_pos]);
                    if prop.starts_with("--") {
                        known_custom_properties.insert(prop);
                    }
                    let raw_val = &source[colon_pos + 1..i];
                    let trimmed_start = raw_val.len() - raw_val.trim_start().len();
                    let val_trimmed = strip_trailing_important(raw_val.trim_start());
                    let val_start = colon_pos + 1 + trimmed_start;
                    decls.push(DeclRecord {
                        prop,
                        value: val_trimmed,
                        value_start: val_start,
                    });
                }
                if i < len && bytes[i] == b';' {
                    i += 1;
                }
            }
        }

        if known_custom_properties.is_empty() {
            return;
        }

        for decl in decls {
            if !decl.value.contains("--") {
                continue;
            }
            if is_property_accepting_dashed_ident(decl.prop) {
                continue;
            }
            let nodes = parse_value_nodes(decl.value, 0);
            for node in &nodes {
                check_node(
                    node,
                    decl.value_start,
                    &known_custom_properties,
                    self.name(),
                    ctx,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::rejected_message;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = "custom-property-no-missing-var-function";

    fn rejected(custom_property: &str) -> String {
        rejected_message(custom_property)
    }

    #[test]
    fn custom_property_no_missing_var_function_default() {
        let pass = [
            "a { color: --foo; }",
            "a { color: var(--foo); }",
            "a { color: env(--foo); }",
            "a { color: color(--foo 0% 0% 0% 0%); }",
            "a { color: calc(var(--foo) + var(--bar)); }",
            "a { color: var(--foo, red); }",
            "a { color: var(--foo, var(--bar)); }",
            "a { --foo: var(--bar); }",
            ":root { --foo: red; } a { color: var(--foo); }",
            "@property --foo {} a { color: var(--foo); }",
            ":--foo {}",
            "@media(--foo) {}",
            "@property --foo {} a { transition: --foo; }",
            "@property --foo {} a { position: running(--foo); }",
            "@property --foo {} a { view-transition-name: --foo; }",
            "@property --qux {} a { container-name: --qux; }",
            "@property --foo {} a { scroll-timeline-name: --foo; }",
            "@property --foo {} a { SCROLL-TIMELINE-NAME: --foo; }",
            "a { color: calc(var(--foo) + 100px); }",
            "a { color: var(--foo, calc(var(--bar) + 20px)); }",
            "a { color: calc(100px + var(--foo)); }",
            "a { color: var(--foo, var(--bar, var(--foobar, #000))); }",
            "button { --state: normal; background-color: if(style(--state: hover): gray; else: white;); }",
            "@property --state {} button { background-color: if(style(--state: hover): gray; else: white;); }",
            ":root { --theme: dark; } a { color: if(style(--theme: light): black; else: white;); }",
            "a { --foo: 1; --bar: 2; color: if(style(--foo: 1): if(style(--bar: 2): red; else: blue;); else: green;); }",
            "a { --foo: 1; --bar: 2; color: if(style(--foo: var(--bar)): red; else: green;); }",
            "a { --foo: 1; --color: red; color: if(style(--foo: 1): var(--color); else: green;); }",
            "a { animation-timeline: --foo; }",
            "a { timeline-scope: --foo; }",
            "@property --foo {} a { position-try: most-width --foo; }",
            "@property --foo {} a { top: anchor(--foo bottom); }",
        ];

        let fail = [
            reject(
                "a { --foo: red; color: --foo; }",
                None,
                rejected("--foo"),
                (1, 24, 1, 29),
            ),
            reject(
                "@property --foo {} a { color: --foo; }",
                None,
                rejected("--foo"),
                (1, 31, 1, 36),
            ),
            reject(
                "@property --foo, --bar {} a { color: --bar; }",
                None,
                rejected("--bar"),
                (1, 38, 1, 43),
            ),
            reject(
                ":root { --bar: 0; } a { --foo: --bar; }",
                None,
                rejected("--bar"),
                (1, 32, 1, 37),
            ),
            reject(
                ":root { --bar: 0px; } a { color: calc(var(--foo) + --bar); }",
                None,
                rejected("--bar"),
                (1, 52, 1, 57),
            ),
            reject(
                ":root { --foo: pink; }  a { color: --foo, red; }",
                None,
                rejected("--foo"),
                (1, 36, 1, 41),
            ),
            reject(
                ":root { --bar: 0; } a { color: --foo(--bar); }",
                None,
                rejected("--bar"),
                (1, 38, 1, 43),
            ),
            reject_warnings(
                ":root {\n\t--bar: 0;\n\t--baz: 0;\n}\na {\n\t--foo: --bar;\n\tcolor: --baz;\n}",
                None,
                vec![
                    (rejected("--bar"), (6, 9, 6, 14)),
                    (rejected("--baz"), (7, 9, 7, 14)),
                ],
            ),
            reject_warnings(
                "@property --bar {}\n@property --baz {}\na {\n\t--foo: --bar;\n\tcolor: --baz;\n}",
                None,
                vec![
                    (rejected("--bar"), (4, 9, 4, 14)),
                    (rejected("--baz"), (5, 9, 5, 14)),
                ],
            ),
            reject(
                "a {\n\t--foo: red;\n\t--bar: blue;\n\tcolor: var(--foo, --bar);\n}",
                None,
                rejected("--bar"),
                (4, 20, 4, 25),
            ),
            reject(
                "a {\n\t--foo: qux;\n\t--bar: baz;\n\tposition: running(var(--foo, --bar));\n}",
                None,
                rejected("--bar"),
                (4, 31, 4, 36),
            ),
            reject(
                "a {\n\t--foo: red;\n\t--bar: blue;\n\t--baz: green;\n\tcolor: var(--foo, var(--bar, --baz));\n}",
                None,
                rejected("--baz"),
                (5, 31, 5, 36),
            ),
            reject(
                "a { --foo: 1; --bar: 2; color: if(style(--foo: --bar): red; else: green;); }",
                None,
                rejected("--bar"),
                (1, 48, 1, 53),
            ),
            reject(
                "a { --foo: 1; --color: red; color: if(style(--foo: 1): --color; else: green;); }",
                None,
                rejected("--color"),
                (1, 56, 1, 63),
            ),
            reject(
                "a { --foo: 10px; --bar: 0; top: anchor(--bar bottom, --foo); }",
                None,
                rejected("--foo"),
                (1, 54, 1, 59),
            ),
            reject(
                "a { --foo: 10px; --bar: 0; width: anchor-size(--bar width, --foo); }",
                None,
                rejected("--foo"),
                (1, 60, 1, 65),
            ),
            reject(
                "a { --foo: 10px; --bar: 0; top: anchor(--bar calc(50% + --foo)); }",
                None,
                rejected("--foo"),
                (1, 57, 1, 62),
            ),
        ];

        Tester::new(NAME, json!([true]), pass, fail).test();
    }

    #[test]
    #[ignore = "no effective language options in the legacy fixture"]
    fn custom_property_no_missing_var_function_language_options() {
        let pass = [":root { --foo: red; } a { color: --foo; }"];
        Tester::new(NAME, json!([true]), pass, []).test();
    }

    #[test]
    fn custom_property_no_missing_var_function_edge_cases() {
        let pass = [
            // Unquoted and quoted `url(...)` containing `--foo` must not be treated as a bare custom property
            ":root { --foo: red; } a { background: url(http://example.com/--foo); }",
            ":root { --foo: red; } a { background: url(\"--foo\"); }",
            // Vendor-prefixed and additional properties accepting `<dashed-ident>` / `<custom-ident>`
            "@property --foo {} a { -webkit-animation-name: --foo; }",
            "@property --foo {} a { -webkit-transition-property: --foo; }",
            "@property --foo {} a { font-family: --foo; }",
            // Case-insensitive special functions (`VAR`, `RUNNING`, `ANCHOR`, `ANCHOR-SIZE`, `STYLE`)
            ":root { --foo: red; } a { color: VAR(--foo); }",
            "@property --foo {} a { position: RUNNING(--foo); }",
            "@property --foo {} a { top: ANCHOR(--foo bottom); }",
            "@property --foo {} a { width: ANCHOR-SIZE(--foo width); }",
            ":root { --theme: dark; } a { color: if(STYLE(--theme: light): black; else: white;); }",
            // Multi-byte UTF-8 escapes in selectors, strings, and values
            ":root { --цвет: red; } a.\\ä { content: \"\\🎨 --цвет\"; color: var(--цвет); }",
        ];

        let fail = [
            // Trailing `!important` without whitespace before `!`
            reject(
                ":root { --foo: red; } a { color: --foo!important; }",
                None,
                rejected("--foo"),
                (1, 34, 1, 39),
            ),
            // Comments inside `@property` prelude and between property name and `:`
            reject(
                "@property /* c */ --foo {} a { --bar /* c */: 1; color: --foo; }",
                None,
                rejected("--foo"),
                (1, 57, 1, 62),
            ),
            // Multi-byte UTF-8 custom property name
            reject(
                ":root { --цвет: red; } a { color: --цвет; }",
                None,
                rejected("--цвет"),
                (1, 35, 1, 41),
            ),
        ];

        Tester::new(NAME, json!([true]), pass, fail).test();

        // SCSS single-line `//` comments should neither declare custom properties nor be checked
        let scss_pass = [
            "// :root { --foo: red; }\na { color: --foo; }",
            ":root { --foo: red; }\na {\n  // color: --foo;\n  color: var(--foo);\n}",
        ];
        Tester::new(NAME, json!([true]), scss_pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
