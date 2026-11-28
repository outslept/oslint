//! Specifies a pattern for custom properties (`custom-property-pattern`).
//!
//! # Checked Constructs
//!
//! 1. **Declaration values (`var(...)`)**: Checks the first argument of every
//!    `var(...)` function call (case-insensitively) when it is a custom
//!    property (`--*`) with standard syntax.
//! 2. **Declaration properties**: Checks custom property declarations (`--*`)
//!    with standard syntax (`isStandardSyntaxProperty`), testing the name
//!    after stripping the leading `--`.
//! 3. **`@property` at-rules**: Checks every custom property word token in the
//!    prelude of `@property` at-rules.
//! 4. **Preprocessor interpolations**: Skips non-standard properties containing
//!    SCSS (`#{...}`), Less (`@{...}`), or PostCSS/JS (`$(...)`, `${...}`)
//!    interpolation, as well as `$var` and `@var` tokens.

use oxc_css_parser::Span;
use oxc_css_parser::ast::Stylesheet;
use regex::{Regex, RegexBuilder};
use serde_json::{Map, Value};

use crate::context::LintContext;
use crate::rules::Rule;

crate::define_stx_lint! {
    /// Require custom property names to match a regular expression.
    ///
    /// Supply a bare regex string or `/pattern/` with optional `i` as the
    /// primary option. There are no secondary options. The match excludes
    /// the initial `--` and checks declarations, `@property` registrations,
    /// and names used as the first argument to `var()`. Nonstandard property
    /// syntax, such as preprocessor interpolation, is skipped.
    ///
    /// With `"^[a-z-]+$"`:
    /// ```css
    /// :root { --AccentColor: red; } /* reported */
    /// :root { --accent-color: red; } /* accepted */
    /// ```
    "custom-property-pattern", style, short_description = "Specify a pattern for custom properties";
    #[derive(Debug)]
    pub struct CustomPropertyPattern {
        /// Compiled regular expression tested against the custom property name without `--`.
        regex: Regex,
        /// Original pattern string used in diagnostic messages.
        raw_pattern: String,
    }
}

impl CustomPropertyPattern {
    /// Constructs the rule from the primary and secondary configuration options.
    #[must_use]
    pub fn from_config(primary: &Value, _secondary: Option<&Map<String, Value>>) -> Option<Self> {
        let raw_pattern = primary.as_str()?.to_string();
        let regex = compile_pattern(&raw_pattern)?;
        Some(Self { regex, raw_pattern })
    }

    /// Returns `true` if `property` is either not a standard custom property or
    /// matches the configured pattern after stripping the leading `--`.
    #[inline]
    #[must_use]
    fn check_prop(&self, property: &str) -> bool {
        if !property.starts_with("--") {
            return true;
        }
        if !is_standard_syntax_property(property) {
            return true;
        }
        self.regex.is_match(&property[2..])
    }
}

/// Compiles a raw pattern string or `/pattern/flags` literal into a [`Regex`].
#[must_use]
fn compile_pattern(raw: &str) -> Option<Regex> {
    if let Some(rest) = raw.strip_prefix('/')
        && let Some(rel_last_slash) = rest.rfind('/')
    {
        let pattern = &rest[..rel_last_slash];
        let flags = &rest[rel_last_slash + 1..];
        if flags
            .bytes()
            .all(|b| matches!(b, b'd' | b'g' | b'i' | b'm' | b's' | b'u' | b'v' | b'y'))
        {
            let mut builder = RegexBuilder::new(pattern);
            builder.case_insensitive(flags.contains('i'));
            builder.multi_line(flags.contains('m'));
            builder.dot_matches_new_line(flags.contains('s'));
            return builder.build().ok();
        }
    }
    Regex::new(raw).ok()
}

/// Formats the diagnostic message when a custom property does not match `pattern`.
#[must_use]
pub fn expected_message(property: &str, pattern: &str) -> String {
    format!("Expected \"{property}\" to match pattern \"{pattern}\"")
}

/// Mirrors Stylelint's `isStandardSyntaxProperty`.
#[inline]
#[must_use]
fn is_standard_syntax_property(prop: &str) -> bool {
    !prop.starts_with('$')
        && !prop.starts_with('@')
        && !prop.ends_with('+')
        && !prop.ends_with("+_")
        && !prop.contains("#{")
        && !prop.contains("@{")
        && !prop.contains("$(")
        && !prop.contains("${")
}

/// Fast, zero-allocation check for `/var\(/i` (`mayIncludeRegexes.varFunction`).
#[inline]
#[must_use]
fn contains_var_function(s: &str) -> bool {
    s.as_bytes()
        .windows(4)
        .any(|w| w.eq_ignore_ascii_case(b"var("))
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

/// A parsed declaration value node modeled after `postcss-value-parser`.
#[derive(Debug)]
enum ValNode<'a> {
    /// A word token and its byte offset relative to the start of the value.
    Word { value: &'a str, offset: usize },
    /// A divider token (`,`, `/`, or `:`).
    Div,
    /// A function call or parenthesized group and its child nodes.
    Function {
        name: &'a str,
        args: Vec<ValNode<'a>>,
    },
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

/// Advances from an opening `{` at `i` (such as `#{...}` or `@{...}`) to the byte
/// index immediately following its matching `}`, respecting UTF-8 escapes and strings.
#[must_use]
fn skip_braces(s: &str, mut i: usize) -> usize {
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
        if b == b'{' {
            depth += 1;
        } else if b == b'}' {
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
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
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
        if b == b',' || b == b'/' || b == b':' {
            nodes.push(ValNode::Div);
            i += 1;
            continue;
        }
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

        let start = i;
        while i < len {
            let c = bytes[i];
            if c == b'\\' {
                i = skip_escape(s, i);
                continue;
            }
            if c == b'{' && i > start && (bytes[i - 1] == b'#' || bytes[i - 1] == b'@') {
                i = skip_braces(s, i);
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
            let args =
                parse_value_nodes(&s[open_paren + 1..inner_end], base_offset + open_paren + 1);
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

/// Recorded `@property` prelude slice and its starting byte offset in the stylesheet.
struct AtPropertyRecord<'a> {
    params: &'a str,
    params_start: usize,
}

impl CustomPropertyPattern {
    /// Recursively walks a parsed value node tree and checks the first argument of `var(...)` calls.
    fn walk_value_node<'a>(
        &self,
        node: &ValNode<'a>,
        value_start: usize,
        ctx: &mut LintContext<'a>,
    ) {
        if let ValNode::Function { name, args } = node {
            if name.eq_ignore_ascii_case("var")
                && let Some(ValNode::Word { value, offset }) = args.first()
                && !self.check_prop(value)
            {
                let start = (value_start + *offset) as u32;
                let end = start + value.len() as u32;
                ctx.report(
                    self.name(),
                    Span { start, end },
                    expected_message(value, &self.raw_pattern),
                );
            }
            for arg in args {
                self.walk_value_node(arg, value_start, ctx);
            }
        }
    }
}

impl Rule for CustomPropertyPattern {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        let bytes = source.as_bytes();
        let len = bytes.len();

        let mut at_properties: Vec<AtPropertyRecord<'a>> = Vec::new();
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
                if c == b'{' && i > stmt_start && (bytes[i - 1] == b'#' || bytes[i - 1] == b'@') {
                    i = skip_braces(source, i);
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
            if let Some(rest) = stmt_slice.strip_prefix('@') {
                let name_len = rest
                    .bytes()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == b'-' || *c == b'_')
                    .count();
                let at_name = &rest[..name_len];
                if at_name.eq_ignore_ascii_case("property") {
                    let raw_params = &rest[name_len..];
                    let trimmed_start = raw_params.len() - raw_params.trim_start().len();
                    let params_trimmed = raw_params.trim();
                    let params_abs_start = stmt_start + 1 + name_len + trimmed_start;
                    at_properties.push(AtPropertyRecord {
                        params: params_trimmed,
                        params_start: params_abs_start,
                    });
                }
            }

            if i < len && bytes[i] == b'{' {
                block_depth += 1;
                i += 1;
            } else {
                if block_depth > 0
                    && !stmt_slice.starts_with('@')
                    && let Some(colon_pos) = first_colon
                {
                    let prop_raw = &source[stmt_start..colon_pos];
                    let prop = trim_whitespace_and_comments(prop_raw);
                    let raw_val = &source[colon_pos + 1..i];
                    let val_trimmed_start = raw_val.len() - raw_val.trim_start().len();
                    let val_trimmed = raw_val.trim();
                    let val_start = colon_pos + 1 + val_trimmed_start;

                    if contains_var_function(val_trimmed) {
                        let nodes = parse_value_nodes(val_trimmed, 0);
                        for node in &nodes {
                            self.walk_value_node(node, val_start, ctx);
                        }
                    }

                    if !self.check_prop(prop) {
                        let prop_offset = prop.as_ptr() as usize - source.as_ptr() as usize;
                        let start = prop_offset as u32;
                        let end = start + prop.len() as u32;
                        ctx.report(
                            self.name(),
                            Span { start, end },
                            expected_message(prop, &self.raw_pattern),
                        );
                    }
                }
                if i < len && bytes[i] == b';' {
                    i += 1;
                }
            }
        }

        // Stylelint runs `root.walkAtRules(atRuleRegexes.propertyName, ...)` after `root.walkDecls`.
        for at_prop in at_properties {
            for node in parse_value_nodes(at_prop.params, 0) {
                if let ValNode::Word { value, offset } = node
                    && !self.check_prop(value)
                {
                    let start = (at_prop.params_start + offset) as u32;
                    let end = start + value.len() as u32;
                    ctx.report(
                        self.name(),
                        Span { start, end },
                        expected_message(value, &self.raw_pattern),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::expected_message;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = "custom-property-pattern";

    fn expected(property: &str, pattern: &str) -> String {
        expected_message(property, pattern)
    }

    #[test]
    fn custom_property_pattern_regex_foo() {
        let pattern = "/foo-.+/";
        let pass = [
            ":root { --foo-bar: 0; }",
            ":root { --boo-foo-bar: 0; }",
            ":root { --foo-color: #f00; } a { color: var(--foo-color); }",
            ":root { --foo-sub-color: #f00; } a { color: var(--foo-color, var(--foo-sub-color)); }",
            "a { --foo-color: var(); }",
        ];
        let fail = [
            reject(
                ":root { --boo-bar: 0; }",
                None,
                expected("--boo-bar", pattern),
                (1, 9, 1, 18),
            ),
            reject(
                ":root { --foo-: 0; }",
                None,
                expected("--foo-", pattern),
                (1, 9, 1, 15),
            ),
            reject(
                ":root { --foo-color: #f00; } a { color: var(--boo-color); }",
                None,
                expected("--boo-color", pattern),
                (1, 45, 1, 56),
            ),
            reject(
                ":root { --foo-sub-color: #f00; } a { color: var(--foo-color, var(--boo-sub-color)); }",
                None,
                expected("--boo-sub-color", pattern),
                (1, 66, 1, 81),
            ),
            reject(
                ":root { --foo-color: #f00; } a { color: VAR(--boo-color)); }",
                None,
                expected("--boo-color", pattern),
                (1, 45, 1, 56),
            ),
            reject_warnings(
                ":root { --foo-color: #f00; } a { color: var(--boo-color), var(--boo-sub-color)); }",
                None,
                vec![
                    (expected("--boo-color", pattern), (1, 45, 1, 56)),
                    (expected("--boo-sub-color", pattern), (1, 63, 1, 78)),
                ],
            ),
        ];
        Tester::new(NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn custom_property_pattern_string_foo() {
        let pattern = "foo-.+";
        let pass = [":root { --foo-bar: 0; }", ":root { --boo-foo-bar: 0; }"];
        let fail = [
            reject(
                ":root { --boo-bar: 0; }",
                None,
                expected("--boo-bar", pattern),
                (1, 9, 1, 18),
            ),
            reject(
                ":root { --foo-: 0; }",
                None,
                expected("--foo-", pattern),
                (1, 9, 1, 15),
            ),
        ];
        Tester::new(NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn custom_property_pattern_case_sensitive() {
        let pattern = "/^[A-Z][a-z]+-[a-z][a-zA-Z]+$/";
        let pass = [":root { --Foo-bar: 0; }", ":root { --Foo-barBaz: 0; }"];
        let fail = [
            reject(
                ":root { --boo-Foo-bar: 0; }",
                None,
                expected("--boo-Foo-bar", pattern),
                (1, 9, 1, 22),
            ),
            reject(
                ":root { --foo-bar: 0; }",
                None,
                expected("--foo-bar", pattern),
                (1, 9, 1, 18),
            ),
            reject(
                ":root { --Foo-Bar: 0; }",
                None,
                expected("--Foo-Bar", pattern),
                (1, 9, 1, 18),
            ),
        ];
        Tester::new(NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn custom_property_pattern_scss() {
        let pass = [
            "a { color: var($foo-color); }",
            "a { color: var(bar.$baz); }",
            "a { --#{$bar}: 0; }",
            "a { color: var( #{$bar} ); }",
            "a { color: var( --#{$bar} ); }",
        ];
        Tester::new(NAME, json!(["/foo-.+/"]), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn custom_property_pattern_at_property() {
        let pattern = "/^[a-z]+(?:-[a-z]+)*$/";
        let pass = ["@property --foo-bar {}", "@property --foo, --bar {}"];
        let fail = [
            reject(
                "@property --Foo-bar {}",
                None,
                expected("--Foo-bar", pattern),
                (1, 11, 1, 20),
            ),
            reject(
                "@property --foo- {}",
                None,
                expected("--foo-", pattern),
                (1, 11, 1, 17),
            ),
            reject(
                "@property --foo, --Bar {}",
                None,
                expected("--Bar", pattern),
                (1, 18, 1, 23),
            ),
        ];
        Tester::new(NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn custom_property_pattern_edge_cases() {
        // Case-insensitive regex flag `/i`
        let ci_pattern = "/^foo-[a-z]+$/i";
        let ci_pass = [":root { --FOO-BAR: 0; }", "a { color: var(--Foo-Bar); }"];
        let ci_fail = [reject(
            ":root { --BAR-FOO: 0; }",
            None,
            expected("--BAR-FOO", ci_pattern),
            (1, 9, 1, 18),
        )];
        Tester::new(NAME, json!([ci_pattern]), ci_pass, ci_fail).test();

        // Comments around custom property declaration and `@property` prelude, plus reporting order
        let pattern = "/^foo-.+$/";
        let pass = [
            // Multi-byte UTF-8 escapes in selectors and strings
            ":root { --foo-цвет: 1; } a.\\ä { content: \"\\🎨\"; color: var(--foo-цвет); }",
        ];
        let fail = [
            reject(
                ":root { /* c */ --boo-bar /* c */: 0; }",
                None,
                expected("--boo-bar", pattern),
                (1, 17, 1, 26),
            ),
            reject_warnings(
                "@property --Bad-one {}\na { --bad-two: 0; }",
                None,
                vec![
                    (expected("--bad-two", pattern), (2, 5, 2, 14)),
                    (expected("--Bad-one", pattern), (1, 11, 1, 20)),
                ],
            ),
        ];
        Tester::new(NAME, json!([pattern]), pass, fail).test();

        // Less interpolation and single-line `//` comments
        let less_pass = [
            "a { --@{bar}: 0; }",
            "a { color: var(--@{bar}); }",
            "// :root { --boo-bar: 0; }\n:root { --foo-bar: 0; }",
        ];
        Tester::new(NAME, json!([pattern]), less_pass, [])
            .with_custom_syntax("postcss-less")
            .test();
    }
}
