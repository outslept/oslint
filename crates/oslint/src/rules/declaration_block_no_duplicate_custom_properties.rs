//! Disallows duplicate custom properties within declaration blocks (`declaration-block-no-duplicate-custom-properties`).
//!
//! # Checked Constructs
//!
//! 1. **Declaration blocks (`eachDeclarationBlock`)**: Checks all direct child
//!    declarations of each declaration block (root, style rules, nested rules,
//!    and at-rules) before recursing into child blocks.
//! 2. **Case sensitivity**: Custom property names (`--*`) are compared
//!    case-sensitively (`--custom-property` and `--cUstOm-prOpErtY` are distinct).
//! 3. **Preprocessor interpolations**: Skips non-standard properties containing
//!    SCSS (`#{...}`), Less (`@{...}`), or PostCSS/JS (`$(...)`, `${...}`)
//!    interpolation (`isStandardSyntaxProperty`).

use std::collections::HashSet;

use oxc_css_parser::Span;
use oxc_css_parser::ast::Stylesheet;
use regex::Regex;
use serde_json::{Map, Value};

use crate::context::LintContext;
use crate::rules::Rule;
use crate::utils::scan::{scan_statement_head, skip_braces};
use crate::utils::syntax::{is_custom_property, is_standard_syntax_property};
use crate::utils::text::{parse_regex_literal, skip_comment, trim_comments};

/// Matcher for the `ignoreProperties` secondary option.
#[derive(Debug)]
enum IgnoreMatcher {
    /// Exact, case-sensitive custom property name match.
    Exact(String),
    /// Regular expression match.
    Regex(Regex),
}

impl IgnoreMatcher {
    /// Parses a string or `/pattern/flags` literal into an [`IgnoreMatcher`].
    #[must_use]
    fn from_str(s: &str) -> Self {
        parse_regex_literal(s).map_or_else(|| Self::Exact(s.to_string()), Self::Regex)
    }

    /// Returns `true` if `prop` matches this ignore pattern.
    #[inline]
    #[must_use]
    fn matches(&self, prop: &str) -> bool {
        match self {
            Self::Exact(s) => s == prop,
            Self::Regex(re) => re.is_match(prop),
        }
    }
}

crate::define_stx_lint! {
    /// Disallows repeated custom property names within the same declaration block.
    ///
    /// Set the primary option to `true`. Set `ignoreProperties` to a name, a
    /// `/regex/` (optionally with `i`), or an array of either. Literal names are
    /// case-sensitive.
    ///
    /// ```css
    /// a { --accent: red; --accent: blue; } /* reported */
    /// ```
    "declaration-block-no-duplicate-custom-properties", suspicious, recommended = true, short_description = "Disallow duplicate custom properties within declaration blocks";
    #[derive(Debug, Default)]
    pub struct DeclarationBlockNoDuplicateCustomProperties {
        /// Patterns configured via `ignoreProperties`.
        ignore_properties: Vec<IgnoreMatcher>,
    }
}

impl DeclarationBlockNoDuplicateCustomProperties {
    /// Constructs the rule from the primary and secondary configuration options.
    #[must_use]
    pub fn from_config(primary: &Value, secondary: Option<&Map<String, Value>>) -> Option<Self> {
        if primary.as_bool() != Some(true) {
            return None;
        }
        let mut ignore_properties = Vec::new();
        if let Some(sec) = secondary
            && let Some(ig) = sec.get("ignoreProperties")
        {
            match ig {
                Value::String(s) => {
                    ignore_properties.push(IgnoreMatcher::from_str(s));
                }
                Value::Array(arr) => {
                    for s in arr.iter().filter_map(Value::as_str) {
                        ignore_properties.push(IgnoreMatcher::from_str(s));
                    }
                }
                _ => {}
            }
        }
        Some(Self { ignore_properties })
    }

    /// Returns `true` if `prop` matches any entry in `ignoreProperties`.
    #[inline]
    #[must_use]
    fn is_ignored(&self, prop: &str) -> bool {
        self.ignore_properties.iter().any(|m| m.matches(prop))
    }

    /// Recursively checks each declaration block in `eachDeclarationBlock` order.
    fn check_block<'a>(
        &self,
        block_idx: usize,
        blocks: &[BlockNode<'a>],
        source: &'a str,
        seen: &mut HashSet<&'a str>,
        ctx: &mut LintContext<'a>,
    ) {
        let block = &blocks[block_idx];
        if !block.decls.is_empty() {
            seen.clear();
            for &prop in &block.decls {
                if !is_standard_syntax_property(prop) || !is_custom_property(prop) {
                    continue;
                }
                if self.is_ignored(prop) {
                    continue;
                }
                if !seen.insert(prop) {
                    let start = (prop.as_ptr() as usize - source.as_ptr() as usize) as u32;
                    let end = start + prop.len() as u32;
                    ctx.report(self.name(), Span { start, end }, rejected_message(prop));
                }
            }
        }
        for &child_idx in &block.children {
            self.check_block(child_idx, blocks, source, seen, ctx);
        }
    }
}

/// Formats the diagnostic message when a duplicate custom property is found.
#[must_use]
pub fn rejected_message(property: &str) -> String {
    format!("Duplicate custom property \"{property}\"")
}

/// Represents a declaration block and its nested child blocks.
#[derive(Default)]
struct BlockNode<'a> {
    /// Direct child declaration property slices within this block.
    decls: Vec<&'a str>,
    /// Indices of nested child blocks in the arena.
    children: Vec<usize>,
}

impl Rule for DeclarationBlockNoDuplicateCustomProperties {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        let bytes = source.as_bytes();
        let len = bytes.len();
        let mut blocks: Vec<BlockNode<'a>> = vec![BlockNode::default()];
        let mut stack: Vec<usize> = vec![0];
        let mut i = 0;

        while i < len {
            let b = bytes[i];
            if b.is_ascii_whitespace() {
                i += 1;
                continue;
            }
            if b == b'{' {
                let new_idx = blocks.len();
                blocks.push(BlockNode::default());
                if let Some(&parent_idx) = stack.last() {
                    blocks[parent_idx].children.push(new_idx);
                }
                stack.push(new_idx);
                i += 1;
                continue;
            }
            if b == b'}' {
                if stack.len() > 1 {
                    stack.pop();
                }
                i += 1;
                continue;
            }
            // Block comment `/* ... */`
            if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                i = skip_comment(bytes, i);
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
            let (end, first_colon) = scan_statement_head(source, stmt_start);
            i = end;

            if i < len && bytes[i] == b'{' {
                // Check if this is a custom property declaration with a block value (`--foo: { ... };`)
                if let Some(colon_pos) = first_colon {
                    let prop = trim_comments(&source[stmt_start..colon_pos]);
                    let after_colon = trim_comments(&source[colon_pos + 1..i]);
                    if prop.starts_with("--")
                        && !prop.contains(char::is_whitespace)
                        && after_colon.is_empty()
                    {
                        if let Some(&current_idx) = stack.last() {
                            blocks[current_idx].decls.push(prop);
                        }
                        i = skip_braces(source, i);
                        while i < len && bytes[i].is_ascii_whitespace() {
                            i += 1;
                        }
                        if i < len && bytes[i] == b';' {
                            i += 1;
                        }
                        continue;
                    }
                }
                let new_idx = blocks.len();
                blocks.push(BlockNode::default());
                if let Some(&parent_idx) = stack.last() {
                    blocks[parent_idx].children.push(new_idx);
                }
                stack.push(new_idx);
                i += 1;
            } else {
                let stmt_slice = trim_comments(&source[stmt_start..i]);
                if !stmt_slice.starts_with('@')
                    && let Some(colon_pos) = first_colon
                {
                    let prop = trim_comments(&source[stmt_start..colon_pos]);
                    if let Some(&current_idx) = stack.last() {
                        blocks[current_idx].decls.push(prop);
                    }
                }
                if i < len && bytes[i] == b';' {
                    i += 1;
                }
            }
        }

        let mut seen: HashSet<&'a str> = HashSet::new();
        self.check_block(0, &blocks, source, &mut seen, ctx);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::rejected_message;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = "declaration-block-no-duplicate-custom-properties";

    fn rejected(property: &str) -> String {
        rejected_message(property)
    }

    #[test]
    fn declaration_block_no_duplicate_custom_properties_default() {
        let pass = [
            "a { --custom-property: 1 }",
            "a { --custom-property: 1; --cUstOm-prOpErtY: 1 }",
            "a { --custom-property: 1; color: pink; --cUstOm-prOpErtY: 1 }",
            "a { color: var(--custom-property, --custom-property) }",
            "a { --custom-property: pink; @media { --custom-property: orange; } }",
            "a { --custom-property: pink; @media { --custom-property: orange; &::before { --custom-property: black; } } }",
            "a { --custom-property: pink; { &:hover { --custom-property: orange; --cUstOm-prOpErtY: black; } } }",
            "a { --cUstOm-prOpErtY: pink; { &:hover { --custom-property: orange; --cUstOm-prOpErtY: black; } } }",
        ];
        let fail = [
            reject(
                "a { --custom-property: 1; --custom-property: 2; }",
                None,
                rejected("--custom-property"),
                (1, 27, 1, 44),
            ),
            reject(
                "a { --custom-property: 1; color: pink; --custom-property: 1; }",
                None,
                rejected("--custom-property"),
                (1, 40, 1, 57),
            ),
            reject(
                "a { --custom-property: 1; --cUstOm-prOpErtY: 1; color: pink; --cUstOm-prOpErtY: 1; }",
                None,
                rejected("--cUstOm-prOpErtY"),
                (1, 62, 1, 79),
            ),
            reject(
                "a { --custom-property: pink; { &:hover { --custom-property: orange; --custom-property: black; } } }",
                None,
                rejected("--custom-property"),
                (1, 69, 1, 86),
            ),
            reject(
                "a { --custom-property: pink; @media { --custom-property: orange; --custom-property: black; } }",
                None,
                rejected("--custom-property"),
                (1, 66, 1, 83),
            ),
            reject(
                "@media { --custom-property: orange; .foo { --custom-property: black; --custom-property: white; } }",
                None,
                rejected("--custom-property"),
                (1, 70, 1, 87),
            ),
            reject(
                "a { --custom-property: pink; @media { --custom-property: orange; &::before { --custom-property: black; --custom-property: white; } } }",
                None,
                rejected("--custom-property"),
                (1, 104, 1, 121),
            ),
            reject(
                "a { --custom-property: pink; @media { --custom-property: orange; .foo { --custom-property: black; --custom-property: white; } } }",
                None,
                rejected("--custom-property"),
                (1, 99, 1, 116),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail).test();
    }

    #[test]
    #[ignore = "postcss-html syntax is not supported"]
    fn declaration_block_no_duplicate_custom_properties_html() {
        let pass = [
            "<style>a { --custom-property: pink; }</style>",
            "<a style=\"--custom-property: pink;\"></a>",
            "<style>a { --custom-property: pink; }</style><style>a { --custom-property: pink; }</style>",
            "<a style=\"--custom-property: pink;\"></a><a style=\"--custom-property: pink;\"></a>",
        ];
        let fail = [
            reject(
                "<a style=\"--custom-property: pink; --custom-property: orange\"></a>",
                None,
                rejected("--custom-property"),
                (1, 36, 1, 53),
            ),
            reject(
                "<style>p { color: pink; --custom-property: orange; --custom-property: white; }</style>",
                None,
                rejected("--custom-property"),
                (1, 52, 1, 69),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_custom_syntax("postcss-html")
            .test();
    }

    #[test]
    #[ignore = "naive-css-in-js syntax is not supported"]
    fn declaration_block_no_duplicate_custom_properties_css_in_js() {
        let pass = [
            "css` --custom-property: pink; `;",
            "css` --custom-property: pink; --cUstOm-prOpErtY: orange; `;",
        ];
        let fail = [
            reject(
                "css` --custom-property: pink; --custom-property: orange; `;",
                None,
                rejected("--custom-property"),
                (1, 31, 1, 48),
            ),
            reject(
                "css` --custom-property: pink;\n--custom-property: orange; `;",
                None,
                rejected("--custom-property"),
                (2, 1, 2, 18),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_custom_syntax("naive-css-in-js")
            .test();
    }

    #[test]
    fn declaration_block_no_duplicate_custom_properties_ignore_properties() {
        let pass = [
            "a { --custom-property: 1; --custom-property: 1; }",
            "a { --custom-ignored-property: 1; --custom-ignored-property: 1; }",
        ];
        let fail = [reject(
            "a { --another-custom-property: 1; --another-custom-property: 1; }",
            None,
            rejected("--another-custom-property"),
            (1, 35, 1, 60),
        )];
        Tester::new(
            NAME,
            json!([true, { "ignoreProperties": ["--custom-property", "/ignored/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn declaration_block_no_duplicate_custom_properties_edge_cases() {
        let pass = [
            // Multi-byte UTF-8 escapes in selectors and strings
            "a.\\ä { content: \"\\🎨\"; --цвет: 1; --ЦВЕТ: 2; }",
        ];
        let fail = [
            // `eachDeclarationBlock` reports outer block duplicates before nested block duplicates
            reject_warnings(
                "a {\n  --outer: 1;\n  .nested {\n    --inner: 1;\n    --inner: 2;\n  }\n  --outer: 2;\n}",
                None,
                vec![
                    (rejected("--outer"), (7, 3, 7, 10)),
                    (rejected("--inner"), (5, 5, 5, 12)),
                ],
            ),
            // Comments around custom property names
            reject(
                "a { /* c */ --foo /* c */: 1; /* c */ --foo /* c */: 2; }",
                None,
                rejected("--foo"),
                (1, 39, 1, 44),
            ),
            // Multi-byte UTF-8 custom property name
            reject(
                "a { --цвет: 1; --цвет: 2; }",
                None,
                rejected("--цвет"),
                (1, 16, 1, 22),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail).test();

        // Case-insensitive regex in `ignoreProperties`
        Tester::new(
            NAME,
            json!([true, { "ignoreProperties": "/^--ignored-/i" }]),
            ["a { --IGNORED-PROP: 1; --IGNORED-PROP: 2; }"],
            [],
        )
        .test();

        // SCSS custom property block values, interpolation, and single-line `//` comments
        let scss_pass = [
            "a { --#{$var}: 1; --#{$var}: 2; }",
            "a {\n  --foo: 1;\n  // --foo: 2;\n}",
        ];
        let scss_fail = [reject(
            "a { --foo: { color: red; }; --foo: 2; }",
            None,
            rejected("--foo"),
            (1, 29, 1, 34),
        )];
        Tester::new(NAME, json!([true]), scss_pass, scss_fail)
            .with_custom_syntax("postcss-scss")
            .test();

        // Less interpolation and single-line `//` comments
        let less_pass = [
            "a { --@{var}: 1; --@{var}: 2; }",
            "a {\n  --foo: 1;\n  // --foo: 2;\n}",
        ];
        Tester::new(NAME, json!([true]), less_pass, [])
            .with_custom_syntax("postcss-less")
            .test();
    }
}
