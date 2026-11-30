//! Disallows invalid selectors (`selector-no-invalid`).
//!
//! # Checked Constructs
//!
//! 1. **Selector list syntax errors**: Validates the full rule selector prelude for
//!    syntax errors reported by `css-tree` (stray parentheses/brackets, leading or
//!    trailing commas, empty `[]`, attribute names starting with a digit `[0foo]`,
//!    doubled attribute operators `[foo==bar]`, doubled class dots `.foo..bar`, and
//!    trailing operators in `An+B` notation such as `:nth-child(2n+)`).
//! 2. **Unforgiving pseudo arguments (`checkUnforgivingArguments`)**: Checks
//!    `:not()`, `:has()`, `:nth-child()`, `:nth-last-child()`, `:host()`, and
//!    `::slotted()` for disallowed pseudo-elements, nested `:has()` inside `:has()`,
//!    and combinators inside `:host()` / `::slotted()`.
//! 3. **Top-level pseudo-element structure (`checkTopLevelSelector`)**: Disallows
//!    combinators after a pseudo-element (`a::after .foo`, `::slotted(a) .foo`) and
//!    invalid compounded sub-pseudo-elements (`::after::before`), while allowing
//!    `elementBackedPseudoElements` (`::part()`, `::slotted()`, `::details-content`,
//!    `::file-selector-button`) and `subPseudoElements` (`::marker`, `::placeholder`).
//! 4. **Direction pseudo-class (`checkDirPseudoClasses`)**: Requires `:dir()` to
//!    contain a single `ltr` or `rtl` identifier.
//! 5. **Non-standard and keyframe exclusions**: Skips `@keyframes` rules, SCSS
//!    interpolations (`#{$foo}`), SCSS placeholder selectors (`%foo`), and Less mixins.

use oxc_css_parser::{
    Span,
    ast::{QualifiedRule, UnknownQualifiedRule},
};

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{has_interpolation, is_standard_syntax_rule, is_standard_syntax_selector},
};

/// Element-backed pseudo-elements that may be followed by another pseudo-element.
const ELEMENT_BACKED_PSEUDO_ELEMENTS: &[&str] =
    &["details-content", "file-selector-button", "part", "slotted"];

/// Valid sub-pseudo-elements that may compound after a standard pseudo-element.
const SUB_PSEUDO_ELEMENTS: &[&str] = &["marker", "placeholder"];

/// Pseudo-classes and pseudo-elements whose selector arguments are unforgiving.
const UNFORGIVING_PSEUDO_SELECTORS: &[&str] = &[
    "has",
    "host",
    "not",
    "nth-child",
    "nth-last-child",
    "slotted",
];

/// Formats the diagnostic message when a selector is invalid.
#[must_use]
pub fn rejected_message(selector: &str, reason: &str) -> String {
    if reason.is_empty() {
        format!("Invalid selector \"{selector}\"")
    } else {
        format!("Invalid selector \"{selector}\", {reason}")
    }
}

crate::define_stx_lint! {
    /// Reports malformed selector syntax and invalid selector constructs.
    ///
    /// Set to `true`. Checks standard CSS style-rule selectors for issues such as
    /// malformed attribute selectors and invalid pseudo-class arguments. It is not
    /// a full selector validator and does not fix violations.
    ///
    /// Example: `:dir(foo) {}` is invalid because `:dir()` expects `ltr` or `rtl`.
    "selector-no-invalid", correctness;

    #[derive(Debug, Default, Clone, Copy)]
    pub struct SelectorNoInvalid;
}

impl Rule for SelectorNoInvalid {
    fn name(&self) -> &'static str {
        Self::NAME
    }
    fn check_stylesheet<'a>(
        &self,
        ast: &'a oxc_css_parser::ast::Stylesheet<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if !ast.statements.is_empty() {
            return;
        }
        if let Some(brace) = ctx.source.find('{') {
            self.check_prelude(
                Span {
                    start: 0,
                    end: brace as u32,
                },
                ctx,
            );
        }
    }
    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if ctx.in_keyframes() || ctx.less_detached_depth > 0 {
            return;
        }
        if !is_standard_syntax_rule(ctx.source, rule) {
            return;
        }
        let prelude_span = Span {
            start: rule.span.start,
            end: rule.block.span.start,
        };
        self.check_prelude(prelude_span, ctx);
    }
    fn check_unknown_qualified_rule<'a>(
        &self,
        rule: &'a UnknownQualifiedRule<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if ctx.in_keyframes() || ctx.less_detached_depth > 0 {
            return;
        }
        self.check_prelude(rule.prelude.span, ctx);
    }
}

impl SelectorNoInvalid {
    /// Checks a rule's full selector prelude for syntax and semantic errors.
    fn check_prelude(&self, prelude_span: Span, ctx: &mut LintContext<'_>) {
        let (sel_span, selector) = strip_selector_span(ctx.source, prelude_span);
        if !is_standard_selector_prelude(selector) {
            return;
        }
        // Phase 1: Syntax validation on the full rule selector list (`parse(selector, { context: 'selectorList' })`).
        if let Some((reason, offset)) = syntax_error(selector) {
            let span = offset.map_or(sel_span, |off| {
                let start = sel_span.start + off as u32;
                Span {
                    start,
                    end: (start + 1).min(sel_span.end),
                }
            });
            ctx.report(self.name(), span, rejected_message(selector, reason));
            return;
        }
        if !selector.contains(':') {
            return;
        }
        // Phase 2: Semantic checks on each individual selector in the selector list.
        for (sub_span, sub_sel) in split_top_level_selectors(ctx.source, sel_span) {
            if !sub_sel.contains(':') {
                continue;
            }
            let mut reasons = Vec::new();
            check_unforgiving_arguments(sub_sel, &mut |r| reasons.push(r));
            check_top_level_selector(sub_sel, &mut |r| reasons.push(r));
            check_dir_pseudo_classes(sub_sel, &mut |r| reasons.push(r));
            for reason in reasons {
                ctx.report(self.name(), sub_span, rejected_message(sub_sel, &reason));
            }
        }
    }
}

/// Returns `true` if `selector` is a standard CSS selector prelude (excluding SCSS placeholders,
/// interpolations, custom property sets, and Less mixins).
fn is_standard_selector_prelude(selector: &str) -> bool {
    if selector.is_empty()
        || has_interpolation(selector)
        || selector.starts_with('%')
        || selector.ends_with(':')
        || selector.contains(":extend(")
    {
        return false;
    }
    if (selector.starts_with('.') || selector.starts_with('#'))
        && selector.ends_with(')')
        && !selector.contains(':')
    {
        return false;
    }
    let _ = is_standard_syntax_selector;
    true
}

/// Checks a selector list for `css-tree` syntax errors, returning `(reason, byte_offset)`.
fn syntax_error(selector: &str) -> Option<(&'static str, Option<usize>)> {
    let bytes = selector.as_bytes();
    let mut parens = 0usize;
    let mut brackets = 0usize;
    let mut bracket_start = 0usize;
    let mut quote = 0u8;
    let mut i = 0usize;
    let mut comma_needs_selector = true;

    while i < bytes.len() {
        let byte = bytes[i];
        if quote != 0 {
            if byte == b'\\' {
                i = skip_escape(selector, i);
                continue;
            }
            if byte == quote {
                quote = 0;
            }
            i += 1;
            continue;
        }
        if byte == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i = skip_comment(selector, i);
            continue;
        }
        if byte == b'\\' {
            i = skip_escape(selector, i);
            comma_needs_selector = false;
            continue;
        }
        if byte.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if byte == b'"' || byte == b'\'' {
            quote = byte;
            i += 1;
            continue;
        }
        match byte {
            b'[' => {
                brackets += 1;
                bracket_start = i;
                comma_needs_selector = false;
                i += 1;
                continue;
            }
            b']' => {
                if brackets == 0 {
                    return Some(("unexpected input", Some(i)));
                }
                if brackets == 1 && selector[bracket_start + 1..i].trim().is_empty() {
                    return Some(("identifier is expected", Some(i)));
                }
                brackets -= 1;
                i += 1;
                continue;
            }
            b'(' => {
                parens += 1;
                comma_needs_selector = false;
                i += 1;
                continue;
            }
            b')' if parens == 0 => return Some(("unexpected input", Some(i))),
            b')' => {
                parens -= 1;
                i += 1;
                continue;
            }
            b',' if brackets == 0 && parens == 0 => {
                if comma_needs_selector {
                    return Some(("selector is expected", Some(i)));
                }
                comma_needs_selector = true;
                i += 1;
                continue;
            }
            _ => {}
        }
        if brackets > 0 {
            if byte.is_ascii_digit()
                && (i == 0 || bytes[i - 1] == b'[' || bytes[i - 1].is_ascii_whitespace())
            {
                return Some(("identifier is expected", Some(i)));
            }
            if byte == b'=' && bytes.get(i + 1) == Some(&b'=') {
                return Some(("identifier is expected", Some(i + 1)));
            }
        } else {
            if byte == b'.'
                && (bytes.get(i + 1) == Some(&b'.') || !has_selector_ident(bytes, i + 1))
            {
                return Some(("identifier is expected", Some(i + 1)));
            }
            if byte == b'#' && !has_selector_ident(bytes, i + 1) {
                return Some(("identifier is expected", Some(i + 1)));
            }
            if byte == b':' {
                let name_start = i + if bytes.get(i + 1) == Some(&b':') {
                    2
                } else {
                    1
                };
                let name_end = selector_ident_end(selector, name_start);
                if name_end == name_start {
                    return Some(("identifier is expected", Some(name_start)));
                }
                let name = selector[name_start..name_end].to_ascii_lowercase();
                if matches!(
                    name.as_str(),
                    "nth-child"
                        | "nth-last-child"
                        | "nth-of-type"
                        | "nth-last-of-type"
                        | "nth-col"
                        | "nth-last-col"
                ) && bytes.get(name_end) == Some(&b'(')
                    && let Some(close_paren) = find_matching_paren(selector, name_end)
                {
                    let arg = selector[name_end + 1..close_paren].trim_end();
                    if arg.ends_with('+') || arg.ends_with('-') {
                        return Some(("integer is expected", Some(close_paren)));
                    }
                }
            }
        }
        comma_needs_selector = false;
        i += 1;
    }

    if brackets > 0 || parens > 0 {
        return Some(("unexpected input", None));
    }
    if comma_needs_selector && selector.contains(',') {
        return Some(("selector is expected", None));
    }
    None
}

/// Checks unforgiving pseudo-classes and pseudo-elements (`:not()`, `:has()`, `:nth-child()`,
/// `:nth-last-child()`, `:host()`, `::slotted()`).
fn check_unforgiving_arguments(selector: &str, complain: &mut impl FnMut(String)) {
    for pseudo in scan_all_pseudos(selector) {
        let name_lower = pseudo.name.to_ascii_lowercase();
        if !UNFORGIVING_PSEUDO_SELECTORS.contains(&name_lower.as_str()) {
            continue;
        }
        let Some(args) = pseudo.args else {
            continue;
        };
        if has_argument_pseudo_element(args) {
            complain(format!(
                "pseudo-elements are invalid within \"{}\"",
                pseudo.formatted_name()
            ));
        } else if name_lower == "has" && has_nested_has(args) {
            complain("\":has()\" is invalid within \":has()\"".to_string());
        } else if matches!(name_lower.as_str(), "host" | "slotted")
            && has_top_level_combinator(args)
        {
            complain(format!(
                "combinators are invalid within \"{}\"",
                pseudo.formatted_name()
            ));
        }
    }
}

/// Checks top-level pseudo-element structure (`checkTopLevelSelector` in Stylelint).
fn check_top_level_selector(selector: &str, complain: &mut impl FnMut(String)) {
    if !selector.contains("::") || has_top_level_nesting_selector(selector) {
        return;
    }

    let bytes = selector.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut last_pseudo_element: Option<PseudoToken<'_>> = None;
    let mut prev_pseudo_element: Option<PseudoToken<'_>> = None;
    let mut seen_selector_token = false;
    let mut pending_whitespace = false;

    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            if seen_selector_token {
                pending_whitespace = true;
            }
            i += 1;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i = skip_comment(selector, i);
            continue;
        }

        // Explicit combinators at top level.
        if matches!(b, b'>' | b'+' | b'~') || (b == b'|' && bytes.get(i + 1) == Some(&b'|')) {
            if let Some(pe) = &last_pseudo_element {
                complain(format!(
                    "combinators are invalid after \"{}\"",
                    pe.formatted_name()
                ));
                return;
            }
            prev_pseudo_element = None;
            pending_whitespace = false;
            seen_selector_token = false;
            i += if b == b'|' { 2 } else { 1 };
            continue;
        }

        // Descendant combinator (whitespace before the next top-level selector token).
        if pending_whitespace {
            if let Some(pe) = &last_pseudo_element {
                complain(format!(
                    "combinators are invalid after \"{}\"",
                    pe.formatted_name()
                ));
                return;
            }
            prev_pseudo_element = None;
            pending_whitespace = false;
        }

        if b == b'\\' {
            i = skip_escape(selector, i);
            prev_pseudo_element = None;
            seen_selector_token = true;
            continue;
        }
        if b == b'[' {
            i = skip_brackets(selector, i);
            prev_pseudo_element = None;
            seen_selector_token = true;
            continue;
        }
        if b == b':' {
            let is_double = bytes.get(i + 1) == Some(&b':');
            let name_start = i + if is_double { 2 } else { 1 };
            let name_end = selector_ident_end(selector, name_start);
            let name = &selector[name_start..name_end];
            let (args, next_i) = if bytes.get(name_end) == Some(&b'(')
                && let Some(close) = find_matching_paren(selector, name_end)
            {
                (Some(&selector[name_end + 1..close]), close + 1)
            } else {
                (None, name_end.max(i + 1))
            };

            let token = PseudoToken {
                is_element: is_double,
                name,
                args,
            };

            if is_double {
                if let Some(prev) = &prev_pseudo_element
                    && is_invalid_sub_pseudo_element(prev.name, token.name)
                {
                    complain(format!(
                        "\"{}\" is invalid after \"{}\"",
                        token.formatted_name(),
                        prev.formatted_name()
                    ));
                    return;
                }
                last_pseudo_element = Some(token);
                prev_pseudo_element = Some(token);
            } else {
                prev_pseudo_element = None;
            }
            seen_selector_token = true;
            i = next_i;
            continue;
        }

        prev_pseudo_element = None;
        seen_selector_token = true;
        i += selector[i..].chars().next().map_or(1, char::len_utf8);
    }
}

/// Checks `:dir()` pseudo-classes (`checkDirPseudoClasses` in Stylelint).
fn check_dir_pseudo_classes(selector: &str, complain: &mut impl FnMut(String)) {
    for pseudo in scan_all_pseudos(selector) {
        if pseudo.is_element || !pseudo.name.eq_ignore_ascii_case("dir") {
            continue;
        }
        let valid = pseudo.args.is_some_and(|args| {
            let trimmed = strip_comments_and_whitespace(args);
            trimmed.eq_ignore_ascii_case("ltr") || trimmed.eq_ignore_ascii_case("rtl")
        });
        if !valid {
            complain(format!(
                "expected \"ltr\" or \"rtl\" within \"{}\"",
                pseudo.formatted_name()
            ));
        }
    }
}

/// Returns `true` if `second` is not a valid sub-pseudo-element after `first`.
fn is_invalid_sub_pseudo_element(first: &str, second: &str) -> bool {
    let first_lower = first.to_ascii_lowercase();
    if ELEMENT_BACKED_PSEUDO_ELEMENTS.contains(&first_lower.as_str()) {
        return false;
    }
    let second_lower = second.to_ascii_lowercase();
    !SUB_PSEUDO_ELEMENTS.contains(&second_lower.as_str())
}

/// A parsed pseudo-class or pseudo-element token in a selector.
#[derive(Debug, Clone, Copy)]
struct PseudoToken<'a> {
    is_element: bool,
    name: &'a str,
    args: Option<&'a str>,
}

impl PseudoToken<'_> {
    /// Formats the pseudo name in Stylelint's `formatPseudoName` style (`:not()`, `::slotted()`, `::before`).
    fn formatted_name(&self) -> String {
        let colons = if self.is_element { "::" } else { ":" };
        let parens = if self.args.is_some() { "()" } else { "" };
        format!("{colons}{}{parens}", self.name.to_ascii_lowercase())
    }
}

/// Recursively scans all pseudo-classes and pseudo-elements in `selector` in pre-order.
fn scan_all_pseudos<'a>(selector: &'a str) -> Vec<PseudoToken<'a>> {
    let mut out = Vec::new();
    scan_pseudos_into(selector, &mut out);
    out
}

fn scan_pseudos_into<'a>(selector: &'a str, out: &mut Vec<PseudoToken<'a>>) {
    let bytes = selector.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(selector, i);
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i = skip_comment(selector, i);
            continue;
        }
        if b == b'\'' || b == b'"' {
            i = skip_string(selector, i);
            continue;
        }
        if b == b'[' {
            i = skip_brackets(selector, i);
            continue;
        }
        if b == b':' {
            let is_double = bytes.get(i + 1) == Some(&b':');
            let name_start = i + if is_double { 2 } else { 1 };
            let name_end = selector_ident_end(selector, name_start);
            if name_end > name_start {
                let name = &selector[name_start..name_end];
                if bytes.get(name_end) == Some(&b'(')
                    && let Some(close) = find_matching_paren(selector, name_end)
                {
                    let args = &selector[name_end + 1..close];
                    out.push(PseudoToken {
                        is_element: is_double,
                        name,
                        args: Some(args),
                    });
                    scan_pseudos_into(args, out);
                    i = close + 1;
                    continue;
                }
                out.push(PseudoToken {
                    is_element: is_double,
                    name,
                    args: None,
                });
                i = name_end;
                continue;
            }
        }
        i += selector[i..].chars().next().map_or(1, char::len_utf8);
    }
}

/// Returns `true` if `args` contains a `::` pseudo-element outside nested functional pseudo-classes.
fn has_argument_pseudo_element(args: &str) -> bool {
    let bytes = args.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(args, i);
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i = skip_comment(args, i);
            continue;
        }
        if b == b'\'' || b == b'"' {
            i = skip_string(args, i);
            continue;
        }
        if b == b'[' {
            i = skip_brackets(args, i);
            continue;
        }
        if b == b':' {
            if bytes.get(i + 1) == Some(&b':') {
                return true;
            }
            let name_end = selector_ident_end(args, i + 1);
            if bytes.get(name_end) == Some(&b'(')
                && let Some(close) = find_matching_paren(args, name_end)
            {
                // Skip nested functional pseudo-classes (`walk.skip` in Stylelint).
                i = close + 1;
                continue;
            }
            i = name_end.max(i + 1);
            continue;
        }
        i += args[i..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// Returns `true` if `args` contains a `:has(...)` pseudo-class at any nesting depth.
fn has_nested_has(args: &str) -> bool {
    scan_all_pseudos(args)
        .iter()
        .any(|p| !p.is_element && p.name.eq_ignore_ascii_case("has"))
}

/// Returns `true` if `args` contains a top-level combinator (`>`, `+`, `~`, `||`, or descendant whitespace).
fn has_top_level_combinator(args: &str) -> bool {
    let bytes = args.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut seen_token = false;
    let mut pending_space = false;

    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            if seen_token {
                pending_space = true;
            }
            i += 1;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i = skip_comment(args, i);
            continue;
        }
        if matches!(b, b'>' | b'+' | b'~') || (b == b'|' && bytes.get(i + 1) == Some(&b'|')) {
            return true;
        }
        if pending_space {
            return true;
        }
        if b == b'\\' {
            i = skip_escape(args, i);
            seen_token = true;
            continue;
        }
        if b == b'\'' || b == b'"' {
            i = skip_string(args, i);
            seen_token = true;
            continue;
        }
        if b == b'[' {
            i = skip_brackets(args, i);
            seen_token = true;
            continue;
        }
        if b == b'('
            && let Some(close) = find_matching_paren(args, i)
        {
            i = close + 1;
            seen_token = true;
            continue;
        }
        seen_token = true;
        i += args[i..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// Returns `true` if `selector` contains a top-level `&` nesting selector.
fn has_top_level_nesting_selector(selector: &str) -> bool {
    let bytes = selector.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(selector, i);
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i = skip_comment(selector, i);
            continue;
        }
        if b == b'\'' || b == b'"' {
            i = skip_string(selector, i);
            continue;
        }
        if b == b'[' {
            i = skip_brackets(selector, i);
            continue;
        }
        if b == b'('
            && let Some(close) = find_matching_paren(selector, i)
        {
            i = close + 1;
            continue;
        }
        if b == b'&' {
            return true;
        }
        i += 1;
    }
    false
}

/// Splits a selector list by top-level `,` into `(Span, &str)` pairs with surrounding trivia stripped.
fn split_top_level_selectors(source: &str, list_span: Span) -> Vec<(Span, &str)> {
    let raw = &source[list_span.start as usize..list_span.end as usize];
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut seg_start = 0usize;
    let mut i = 0usize;

    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(raw, i);
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i = skip_comment(raw, i);
            continue;
        }
        if b == b'\'' || b == b'"' {
            i = skip_string(raw, i);
            continue;
        }
        if b == b'[' {
            i = skip_brackets(raw, i);
            continue;
        }
        if b == b'('
            && let Some(close) = find_matching_paren(raw, i)
        {
            i = close + 1;
            continue;
        }
        if b == b',' {
            let sub_raw_span = Span {
                start: list_span.start + seg_start as u32,
                end: list_span.start + i as u32,
            };
            out.push(strip_selector_span(source, sub_raw_span));
            seg_start = i + 1;
        }
        i += 1;
    }

    let last_span = Span {
        start: list_span.start + seg_start as u32,
        end: list_span.end,
    };
    out.push(strip_selector_span(source, last_span));
    out
}

/// Strips leading/trailing whitespace and `/* ... */` comments from `span`.
fn strip_selector_span(source: &str, span: Span) -> (Span, &str) {
    let raw = &source[span.start as usize..span.end as usize];
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut start = 0usize;
    loop {
        while start < len && bytes[start].is_ascii_whitespace() {
            start += 1;
        }
        if start + 1 < len
            && bytes[start] == b'/'
            && bytes[start + 1] == b'*'
            && let Some(close) = raw[start + 2..].find("*/")
        {
            start += 2 + close + 2;
            continue;
        }
        break;
    }

    let mut end = len;
    loop {
        while end > start && bytes[end - 1].is_ascii_whitespace() {
            end -= 1;
        }
        if end >= start + 4
            && bytes[end - 2] == b'*'
            && bytes[end - 1] == b'/'
            && let Some(open) = raw[start..end - 2].rfind("/*")
        {
            end = start + open;
            continue;
        }
        break;
    }

    let slice = &raw[start..end];
    (
        Span {
            start: span.start + start as u32,
            end: span.start + end as u32,
        },
        slice,
    )
}

/// Strips leading/trailing whitespace and `/* ... */` comments from a string slice.
fn strip_comments_and_whitespace(s: &str) -> &str {
    strip_selector_span(
        s,
        Span {
            start: 0,
            end: s.len() as u32,
        },
    )
    .1
}

/// Finds the matching `)` for an opening `(` at `open_idx`.
fn find_matching_paren(s: &str, open_idx: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 1usize;
    let mut i = open_idx + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i = skip_comment(s, i);
            continue;
        }
        if b == b'\'' || b == b'"' {
            i = skip_string(s, i);
            continue;
        }
        if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

/// Skips a `[...]` attribute group starting at `open_idx`, returning the index after `]`.
fn skip_brackets(s: &str, open_idx: usize) -> usize {
    let bytes = s.as_bytes();
    let mut depth = 1usize;
    let mut i = open_idx + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i = skip_comment(s, i);
            continue;
        }
        if b == b'\'' || b == b'"' {
            i = skip_string(s, i);
            continue;
        }
        if b == b'[' {
            depth += 1;
        } else if b == b']' {
            depth -= 1;
            if depth == 0 {
                return i + 1;
            }
        }
        i += 1;
    }
    bytes.len()
}

/// Skips a quoted string starting at `quote_idx`.
fn skip_string(s: &str, quote_idx: usize) -> usize {
    let bytes = s.as_bytes();
    let quote = bytes[quote_idx];
    let mut i = quote_idx + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

/// Skips a `/* ... */` block comment starting at `open_idx`.
fn skip_comment(s: &str, open_idx: usize) -> usize {
    if let Some(close) = s[open_idx + 2..].find("*/") {
        open_idx + 2 + close + 2
    } else {
        s.len()
    }
}

/// Skips a backslash escape at `backslash_idx` without splitting multi-byte UTF-8 characters.
fn skip_escape(s: &str, backslash_idx: usize) -> usize {
    if backslash_idx + 1 >= s.len() {
        return s.len();
    }
    backslash_idx
        + 1
        + s[backslash_idx + 1..]
            .chars()
            .next()
            .map_or(1, char::len_utf8)
}

/// Returns `true` if `bytes[start..]` starts with a valid CSS selector identifier character.
fn has_selector_ident(bytes: &[u8], start: usize) -> bool {
    bytes.get(start).is_some_and(|byte| {
        byte.is_ascii_alphabetic() || matches!(byte, b'_' | b'-' | b'\\') || *byte >= 0x80
    })
}

/// Scans to the end of a CSS identifier starting at `i`.
fn selector_ident_end(s: &str, mut i: usize) -> usize {
    let bytes = s.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
        } else if bytes[i].is_ascii_alphanumeric()
            || matches!(bytes[i], b'-' | b'_')
            || bytes[i] >= 0x80
        {
            i += s[i..].chars().next().map_or(1, char::len_utf8);
        } else {
            break;
        }
    }
    i
}

#[cfg(test)]
fn invalid_reason(selector: &str) -> Option<(String, Option<usize>)> {
    if let Some((reason, offset)) = syntax_error(selector) {
        return Some((reason.to_string(), offset));
    }
    let mut reason = None;
    check_unforgiving_arguments(selector, &mut |r| {
        if reason.is_none() {
            reason = Some(r);
        }
    });
    if reason.is_none() {
        check_top_level_selector(selector, &mut |r| {
            if reason.is_none() {
                reason = Some(r);
            }
        });
    }
    if reason.is_none() {
        check_dir_pseudo_classes(selector, &mut |r| {
            if reason.is_none() {
                reason = Some(r);
            }
        });
    }
    reason.map(|r| (r, None))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{invalid_reason, rejected_message as rejected};
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = super::SelectorNoInvalid::NAME;

    #[test]
    fn stylelint_suite() {
        let pass = [
            "a {}",
            ".foo {}",
            "a, b {}",
            "a > b {}",
            "a + b {}",
            "a ~ b {}",
            "[foo] {}",
            "[foo=\"bar\"] {}",
            ":hover {}",
            ":nth-child(2n+1) {}",
            ":not(.foo) {}",
            ":is(a, b) {}",
            ":has(> a) {}",
            "::before {}",
            "& a {}",
            "&:hover {}",
            ":dir(ltr) {}",
            ":dir(rtl) {}",
            ":dir(rtl), :lang(en) {}",
            "@keyframes foo { from {} 50% {} to {} }",
            ":nth-child(2n of .foo) {}",
            ":host {}",
            ":host(.foo) {}",
            ":host-context(::before) {}",
            "::slotted(.foo) {}",
            "::before::marker {}",
            "::part(foo)::before {}",
        ];

        let fail = [
            reject(
                "a ) b {}",
                None,
                rejected("a ) b", "unexpected input"),
                (1, 3, 1, 4),
            ),
            reject(
                ", a {}",
                None,
                rejected(", a", "selector is expected"),
                (1, 1, 1, 2),
            ),
            reject(
                ":nth-child(2n+) {}",
                None,
                rejected(":nth-child(2n+)", "integer is expected"),
                (1, 15, 1, 16),
            ),
            reject(
                "[0foo] {}",
                None,
                rejected("[0foo]", "identifier is expected"),
                (1, 2, 1, 3),
            ),
            reject(
                "[foo==bar] {}",
                None,
                rejected("[foo==bar]", "identifier is expected"),
                (1, 6, 1, 7),
            ),
            reject(
                ".foo..bar {}",
                None,
                rejected(".foo..bar", "identifier is expected"),
                (1, 6, 1, 7),
            ),
            reject(
                ":dir() {}",
                None,
                rejected(":dir()", "expected \"ltr\" or \"rtl\" within \":dir()\""),
                (1, 1, 1, 7),
            ),
            reject(
                ":dir(foo) {}",
                None,
                rejected(":dir(foo)", "expected \"ltr\" or \"rtl\" within \":dir()\""),
                (1, 1, 1, 10),
            ),
            reject_warnings(
                ":dir(foo), :DIR(bar) {}",
                None,
                vec![
                    (
                        rejected(":dir(foo)", "expected \"ltr\" or \"rtl\" within \":dir()\""),
                        (1, 1, 1, 10),
                    ),
                    (
                        rejected(":DIR(bar)", "expected \"ltr\" or \"rtl\" within \":dir()\""),
                        (1, 12, 1, 21),
                    ),
                ],
            ),
            reject(
                ":not(::before) {}",
                None,
                rejected(
                    ":not(::before)",
                    "pseudo-elements are invalid within \":not()\"",
                ),
                (1, 1, 1, 15),
            ),
            reject(
                ".foo:has(::before) {}",
                None,
                rejected(
                    ".foo:has(::before)",
                    "pseudo-elements are invalid within \":has()\"",
                ),
                (1, 1, 1, 19),
            ),
            reject(
                ":nth-child(2n of ::before) {}",
                None,
                rejected(
                    ":nth-child(2n of ::before)",
                    "pseudo-elements are invalid within \":nth-child()\"",
                ),
                (1, 1, 1, 27),
            ),
            reject(
                ":host(::before) {}",
                None,
                rejected(
                    ":host(::before)",
                    "pseudo-elements are invalid within \":host()\"",
                ),
                (1, 1, 1, 16),
            ),
            reject(
                "::slotted(::before) {}",
                None,
                rejected(
                    "::slotted(::before)",
                    "pseudo-elements are invalid within \"::slotted()\"",
                ),
                (1, 1, 1, 20),
            ),
            reject(
                ".foo:has(.bar:has(.baz)) {}",
                None,
                rejected(
                    ".foo:has(.bar:has(.baz))",
                    "\":has()\" is invalid within \":has()\"",
                ),
                (1, 1, 1, 25),
            ),
            reject(
                "::slotted(a .foo) {}",
                None,
                rejected(
                    "::slotted(a .foo)",
                    "combinators are invalid within \"::slotted()\"",
                ),
                (1, 1, 1, 18),
            ),
            reject(
                "::slotted(> a) {}",
                None,
                rejected(
                    "::slotted(> a)",
                    "combinators are invalid within \"::slotted()\"",
                ),
                (1, 1, 1, 15),
            ),
            reject(
                ":host(a .foo) {}",
                None,
                rejected(
                    ":host(a .foo)",
                    "combinators are invalid within \":host()\"",
                ),
                (1, 1, 1, 14),
            ),
            reject(
                "a::after .foo {}",
                None,
                rejected("a::after .foo", "combinators are invalid after \"::after\""),
                (1, 1, 1, 14),
            ),
            reject(
                "::slotted(a) .foo {}",
                None,
                rejected(
                    "::slotted(a) .foo",
                    "combinators are invalid after \"::slotted()\"",
                ),
                (1, 1, 1, 18),
            ),
            reject(
                "::after::before {}",
                None,
                rejected(
                    "::after::before",
                    "\"::before\" is invalid after \"::after\"",
                ),
                (1, 1, 1, 16),
            ),
            reject(
                ":is(:not(::before)) {}",
                None,
                rejected(
                    ":is(:not(::before))",
                    "pseudo-elements are invalid within \":not()\"",
                ),
                (1, 1, 1, 20),
            ),
            reject(
                ".foo:has(:where(.bar:has(.baz))) {}",
                None,
                rejected(
                    ".foo:has(:where(.bar:has(.baz)))",
                    "\":has()\" is invalid within \":has()\"",
                ),
                (1, 1, 1, 33),
            ),
            reject(
                ":NOT(::BEFORE) {}",
                None,
                rejected(
                    ":NOT(::BEFORE)",
                    "pseudo-elements are invalid within \":not()\"",
                ),
                (1, 1, 1, 15),
            ),
            reject_warnings(
                "::slotted(a .foo) .foo {}",
                None,
                vec![
                    (
                        rejected(
                            "::slotted(a .foo) .foo",
                            "combinators are invalid within \"::slotted()\"",
                        ),
                        (1, 1, 1, 23),
                    ),
                    (
                        rejected(
                            "::slotted(a .foo) .foo",
                            "combinators are invalid after \"::slotted()\"",
                        ),
                        (1, 1, 1, 23),
                    ),
                ],
            ),
        ];

        Tester::new(NAME, json!(true), pass, fail).test();
    }

    #[test]
    fn scss_syntax() {
        Tester::new(NAME, json!(true), ["#{$foo} {}", "%foo {}"], [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn selector_grammar_regressions() {
        let syntax = "identifier is expected";
        assert_eq!(
            invalid_reason(", a"),
            Some(("selector is expected".to_string(), Some(0)))
        );
        assert_eq!(
            invalid_reason("a ) b"),
            Some(("unexpected input".to_string(), Some(2)))
        );
        assert_eq!(
            invalid_reason(".foo..bar"),
            Some((syntax.to_string(), Some(5)))
        );
        assert_eq!(
            invalid_reason("[foo==bar]"),
            Some((syntax.to_string(), Some(5)))
        );
        assert_eq!(
            invalid_reason("[0foo]"),
            Some((syntax.to_string(), Some(1)))
        );
        assert_eq!(invalid_reason("[]").map(|r| r.0), Some(syntax.to_string()));
        assert_eq!(
            invalid_reason(":not(::before)"),
            Some((
                "pseudo-elements are invalid within \":not()\"".to_string(),
                None
            )),
        );
        assert_eq!(
            invalid_reason("::slotted(a .foo)"),
            Some((
                "combinators are invalid within \"::slotted()\"".to_string(),
                None
            )),
        );
        assert_eq!(invalid_reason("[data='.. ==']"), None);
    }
}
