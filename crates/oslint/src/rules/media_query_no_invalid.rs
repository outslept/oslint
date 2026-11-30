//! Disallow invalid media queries (`media-query-no-invalid`).
//!
//! # Checked Constructs
//!
//! 1. **Top-level `<media-query>` grammar**: Reports media queries that fail to parse according to
//!    CSS Media Queries Level 4/5 (e.g., invalid media types, `or` after a media type, mixing `and`
//!    and `or` at the same condition level, or `not (a) and (b)` without outer parentheses).
//! 2. **`<general-enclosed>` nodes**: Reports parenthesized groups that fail to parse as a valid
//!    `<media-condition>` or `<media-feature>` (such as unknown functions `var(--foo)`, percentage
//!    values `50%`, or malformed range operators `=>` / `==`).
//! 3. **Feature-context constraints**:
//!    - Custom media queries (`--foo`) used in plain or range contexts (`custom media queries can only be used in boolean queries`).
//!    - `min-` or `max-` prefixed features used in range contexts (`"min-" and "max-" prefixes are not needed when using range queries`).
//!    - `min-` or `max-` prefixed features used in boolean contexts (`"min-" and "max-" prefixes are not needed in boolean queries`).
//!    - Discrete media features (not in `rangeTypeMediaFeatureNames`) used in range contexts
//!      (`discrete features can only be used in plain and boolean queries`).

use oxc_css_parser::{Span, ast::Stylesheet};

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        PatternMatcher, RANGE_TYPE_MEDIA_FEATURE_NAMES, ValueToken, ValueTokenKind,
        is_math_function, tokenize_value,
    },
};

/// Reason suffix when a custom media query (`--*`) is used outside a boolean context.
const REASON_CUSTOM: &str = "custom media queries can only be used in boolean queries";
/// Reason suffix when a `min-` or `max-` prefix is used in a range media feature.
const REASON_MIN_MAX_IN_RANGE: &str =
    "\"min-\" and \"max-\" prefixes are not needed when using range queries";
/// Reason suffix when a `min-` or `max-` prefix is used in a boolean media feature.
const REASON_MIN_MAX_IN_BOOLEAN: &str =
    "\"min-\" and \"max-\" prefixes are not needed in boolean queries";
/// Reason suffix when a discrete media feature is used in a range context.
const REASON_DISCRETE: &str = "discrete features can only be used in plain and boolean queries";

crate::define_stx_lint! {
    /// Disallow invalid media queries.
    ///
    /// Enable with `true`. The secondary `ignoreFunctions` array accepts
    /// literal function names or `/regex/` patterns (without parentheses).
    /// A matching function suppresses generic invalid-query and `<general-enclosed>`
    /// reports for its comma-separated query, but not feature-specific errors.
    /// This rule checks query structure, not whether media type or feature names are known.
    ///
    /// ```css
    /// /* Reported: */
    /// @media (min-width < 500px) {}
    /// ```
    "media-query-no-invalid", correctness,
    recommended = true,
    short_description = "Disallow invalid media queries";

    #[derive(Default)]
    pub struct MediaQueryNoInvalid {
        /// Function name matchers configured via `ignoreFunctions`.
        pub ignore_functions: Vec<PatternMatcher>,
    }
}

/// Formats the diagnostic message when a media query or feature is invalid.
#[inline]
#[must_use]
pub fn rejected_message(query: &str, reason: Option<&str>) -> String {
    match reason {
        Some(r) if !r.is_empty() => format!("Invalid media query \"{query}\", {r}"),
        _ => format!("Invalid media query \"{query}\""),
    }
}

impl MediaQueryNoInvalid {
    /// Parses secondary options (`ignoreFunctions`).
    #[must_use]
    pub fn from_secondary(secondary: Option<&serde_json::Map<String, serde_json::Value>>) -> Self {
        let mut ignore_functions = Vec::new();
        let mut push_str = |s: &str| {
            let pattern = if s.starts_with('/') && (s.ends_with('/') || s.ends_with("/i")) {
                s.to_string()
            } else {
                format!("^{}$", regex::escape(s))
            };
            ignore_functions.push(PatternMatcher::new(Some(&pattern)));
        };

        if let Some(val) = secondary.and_then(|m| m.get("ignoreFunctions")) {
            match val {
                serde_json::Value::String(s) => push_str(s),
                serde_json::Value::Array(arr) => {
                    for item in arr {
                        if let Some(s) = item.as_str() {
                            push_str(s);
                        }
                    }
                }
                _ => {}
            }
        }
        Self { ignore_functions }
    }

    /// Returns `true` if `text` contains a function call matching `self.ignore_functions`.
    fn has_ignored_function(&self, text: &str) -> bool {
        if self.ignore_functions.is_empty() {
            return false;
        }
        let bytes = text.as_bytes();
        let len = bytes.len();
        let mut i = 0;
        while i < len {
            let b = bytes[i];
            if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
                continue;
            }
            if b == b'\'' || b == b'"' {
                let quote = b;
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' {
                        i = (i + 2).min(len);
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
            if b.is_ascii_alphabetic() || b == b'_' || b == b'-' {
                let start = i;
                i += 1;
                while i < len
                    && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'-')
                {
                    i += 1;
                }
                if i < len && bytes[i] == b'(' {
                    let fn_name = &text[start..i];
                    if self.ignore_functions.iter().any(|m| m.is_match(fn_name)) {
                        return true;
                    }
                }
            } else {
                i += 1;
            }
        }
        false
    }

    /// Emits a diagnostic for an invalid media query or media feature node.
    fn report_invalid(
        &self,
        ctx: &mut LintContext<'_>,
        span: Span,
        query: &str,
        reason: Option<&str>,
    ) {
        ctx.report(Self::NAME, span, rejected_message(query, reason));
    }

    /// Validates a single comma-separated `<media-query>`.
    fn check_single_media_query(
        &self,
        src: &str,
        q_start: usize,
        q_end: usize,
        ctx: &mut LintContext<'_>,
    ) {
        let (q_start, q_end) = trim_bounds(src, q_start, q_end);
        if q_start >= q_end {
            return;
        }
        let q_str = &src[q_start..q_end];
        let q_span = Span {
            start: q_start as u32,
            end: q_end as u32,
        };
        let Some(items) = lex_top_level_items(src, q_start, q_end) else {
            if !self.has_ignored_function(q_str) {
                self.report_invalid(ctx, q_span, q_str, None);
            }
            return;
        };
        if items.is_empty() {
            return;
        }

        let starts_as_condition = match &items[0] {
            TopItem::Paren { .. } => true,
            TopItem::Word { text } if text.eq_ignore_ascii_case("not") => {
                matches!(items.get(1), Some(TopItem::Paren { .. }))
            }
            _ => false,
        };
        if starts_as_condition {
            self.validate_media_condition(src, &items, q_span, q_str, true, ctx);
            return;
        }

        let mut idx = 0;
        if let TopItem::Word { text } = &items[idx]
            && (text.eq_ignore_ascii_case("not") || text.eq_ignore_ascii_case("only"))
        {
            idx += 1;
        }
        if idx >= items.len() {
            if !self.has_ignored_function(q_str) {
                self.report_invalid(ctx, q_span, q_str, None);
            }
            return;
        }
        match &items[idx] {
            TopItem::Word { text } if is_valid_media_type(text) => {
                idx += 1;
            }
            _ => {
                if !self.has_ignored_function(q_str) {
                    self.report_invalid(ctx, q_span, q_str, None);
                }
                return;
            }
        }
        if idx == items.len() {
            return;
        }

        while idx < items.len() {
            match &items[idx] {
                TopItem::Word { text } if text.eq_ignore_ascii_case("and") => {
                    idx += 1;
                }
                _ => {
                    if !self.has_ignored_function(q_str) {
                        self.report_invalid(ctx, q_span, q_str, None);
                    }
                    return;
                }
            }
            if idx >= items.len() {
                if !self.has_ignored_function(q_str) {
                    self.report_invalid(ctx, q_span, q_str, None);
                }
                return;
            }
            match &items[idx] {
                TopItem::Paren { start, end } => {
                    self.validate_media_in_parens(src, *start, *end, q_str, ctx);
                    idx += 1;
                }
                _ => {
                    if !self.has_ignored_function(q_str) {
                        self.report_invalid(ctx, q_span, q_str, None);
                    }
                    return;
                }
            }
        }
    }

    /// Validates a `<media-condition>` (`not <media-in-parens>` or `<media-in-parens>` list).
    fn validate_media_condition(
        &self,
        src: &str,
        items: &[TopItem<'_>],
        container_span: Span,
        full_query_str: &str,
        allow_or: bool,
        ctx: &mut LintContext<'_>,
    ) {
        if items.is_empty() {
            if !self.has_ignored_function(full_query_str) {
                self.report_invalid(
                    ctx,
                    container_span,
                    &src[container_span.start as usize..container_span.end as usize],
                    None,
                );
            }
            return;
        }
        if let TopItem::Word { text } = &items[0]
            && text.eq_ignore_ascii_case("not")
        {
            if items.len() == 2
                && let TopItem::Paren { start, end } = &items[1]
            {
                self.validate_media_in_parens(src, *start, *end, full_query_str, ctx);
                return;
            }
            if !self.has_ignored_function(full_query_str) {
                self.report_invalid(
                    ctx,
                    container_span,
                    &src[container_span.start as usize..container_span.end as usize],
                    None,
                );
            }
            return;
        }

        let mut idx = 0;
        let mut combinator: Option<&str> = None;
        loop {
            match items.get(idx) {
                Some(TopItem::Paren { .. }) => {
                    idx += 1;
                    if idx < items.len() {
                        match &items[idx] {
                            TopItem::Word { text }
                                if text.eq_ignore_ascii_case("and")
                                    || (allow_or && text.eq_ignore_ascii_case("or")) =>
                            {
                                let cur_comb = if text.eq_ignore_ascii_case("and") {
                                    "and"
                                } else {
                                    "or"
                                };
                                if let Some(prev) = combinator {
                                    if prev != cur_comb {
                                        if !self.has_ignored_function(full_query_str) {
                                            self.report_invalid(
                                                ctx,
                                                container_span,
                                                &src[container_span.start as usize
                                                    ..container_span.end as usize],
                                                None,
                                            );
                                        }
                                        return;
                                    }
                                } else {
                                    combinator = Some(cur_comb);
                                }
                                idx += 1;
                                if idx >= items.len() {
                                    if !self.has_ignored_function(full_query_str) {
                                        self.report_invalid(
                                            ctx,
                                            container_span,
                                            &src[container_span.start as usize
                                                ..container_span.end as usize],
                                            None,
                                        );
                                    }
                                    return;
                                }
                            }
                            _ => {
                                if !self.has_ignored_function(full_query_str) {
                                    self.report_invalid(
                                        ctx,
                                        container_span,
                                        &src[container_span.start as usize
                                            ..container_span.end as usize],
                                        None,
                                    );
                                }
                                return;
                            }
                        }
                    } else {
                        break;
                    }
                }
                _ => {
                    if !self.has_ignored_function(full_query_str) {
                        self.report_invalid(
                            ctx,
                            container_span,
                            &src[container_span.start as usize..container_span.end as usize],
                            None,
                        );
                    }
                    return;
                }
            }
        }

        for item in items {
            if let TopItem::Paren { start, end } = item {
                self.validate_media_in_parens(src, *start, *end, full_query_str, ctx);
            }
        }
    }

    /// Validates a parenthesized `<media-in-parens>` group `( ... )`.
    fn validate_media_in_parens(
        &self,
        src: &str,
        p_start: usize,
        p_end: usize,
        full_query_str: &str,
        ctx: &mut LintContext<'_>,
    ) {
        let p_span = Span {
            start: p_start as u32,
            end: p_end as u32,
        };
        let p_str = &src[p_start..p_end];
        let (inner_start, inner_end) = trim_bounds(src, p_start + 1, p_end - 1);
        if inner_start >= inner_end {
            if !self.has_ignored_function(full_query_str) {
                self.report_invalid(ctx, p_span, p_str, None);
            }
            return;
        }

        if let Some(inner_items) = lex_top_level_items(src, inner_start, inner_end) {
            let is_nested_cond = match inner_items.first() {
                Some(TopItem::Paren { .. }) => true,
                Some(TopItem::Word { text }) if text.eq_ignore_ascii_case("not") => {
                    matches!(inner_items.get(1), Some(TopItem::Paren { .. }))
                }
                _ => false,
            };
            if is_nested_cond {
                self.validate_media_condition(src, &inner_items, p_span, full_query_str, true, ctx);
                return;
            }
        }

        let inner_span = Span {
            start: inner_start as u32,
            end: inner_end as u32,
        };
        let tokens = tokenize_value(src, inner_span);
        match classify_media_feature(&tokens) {
            FeatureKind::Plain { name } => {
                if name.starts_with("--") {
                    self.report_invalid(ctx, p_span, p_str, Some(REASON_CUSTOM));
                }
            }
            FeatureKind::Range { name } => {
                let name_lower = name.to_ascii_lowercase();
                if name_lower.starts_with("--") {
                    self.report_invalid(ctx, p_span, p_str, Some(REASON_CUSTOM));
                } else if name_lower.starts_with("min-") || name_lower.starts_with("max-") {
                    self.report_invalid(ctx, p_span, p_str, Some(REASON_MIN_MAX_IN_RANGE));
                } else if !RANGE_TYPE_MEDIA_FEATURE_NAMES.contains(&name_lower.as_str()) {
                    self.report_invalid(ctx, p_span, p_str, Some(REASON_DISCRETE));
                }
            }
            FeatureKind::Boolean { name } => {
                let name_lower = name.to_ascii_lowercase();
                if name_lower.starts_with("min-") || name_lower.starts_with("max-") {
                    self.report_invalid(ctx, p_span, p_str, Some(REASON_MIN_MAX_IN_BOOLEAN));
                }
            }
            FeatureKind::GeneralEnclosed => {
                if !self.has_ignored_function(full_query_str) {
                    self.report_invalid(ctx, p_span, p_str, None);
                }
            }
        }
    }
}

/// Classification of the tokens inside `( ... )`.
enum FeatureKind<'a> {
    /// `<mf-name> : <mf-value>`
    Plain { name: &'a str },
    /// `<mf-name> <op> <mf-value>`, `<mf-value> <op> <mf-name>`, or `<mf-value> <op1> <mf-name> <op2> <mf-value>`
    Range { name: &'a str },
    /// `<mf-name>`
    Boolean { name: &'a str },
    /// `<general-enclosed>` (failed to parse as a valid `<media-feature>`)
    GeneralEnclosed,
}

/// Classifies the tokenized contents of `( ... )` according to `@csstools/media-query-list-parser`.
fn classify_media_feature<'a>(tokens: &[ValueToken<'a>]) -> FeatureKind<'a> {
    if tokens.is_empty() {
        return FeatureKind::GeneralEnclosed;
    }

    if let [single] = tokens {
        if single.kind == ValueTokenKind::Ident && is_valid_feature_name(single.raw) {
            return FeatureKind::Boolean { name: single.raw };
        }
        return FeatureKind::GeneralEnclosed;
    }

    let mut depth = 0usize;
    let mut colons = Vec::new();
    let mut ops: Vec<(usize, usize, &'static str)> = Vec::new();
    let mut i = 0usize;

    while i < tokens.len() {
        let tok = &tokens[i];
        match tok.kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::Other if tok.raw == "(" => {
                if depth == 0 {
                    return FeatureKind::GeneralEnclosed;
                }
                depth += 1;
            }
            ValueTokenKind::CloseParen => {
                if depth == 0 {
                    return FeatureKind::GeneralEnclosed;
                }
                depth -= 1;
            }
            ValueTokenKind::Colon if depth == 0 => colons.push(i),
            ValueTokenKind::Other if depth == 0 && matches!(tok.raw, "<" | ">" | "=") => {
                if matches!(tok.raw, "<" | ">")
                    && i + 1 < tokens.len()
                    && tokens[i + 1].kind == ValueTokenKind::Other
                    && tokens[i + 1].raw == "="
                    && tok.span.end == tokens[i + 1].span.start
                {
                    let op = if tok.raw == "<" { "<=" } else { ">=" };
                    ops.push((i, i + 2, op));
                    i += 2;
                    continue;
                }
                if i + 1 < tokens.len()
                    && tokens[i + 1].kind == ValueTokenKind::Other
                    && matches!(tokens[i + 1].raw, "<" | ">" | "=")
                {
                    // Invalid combined operator such as `=>`, `==`, `=<`, `<>`
                    return FeatureKind::GeneralEnclosed;
                }
                let op = match tok.raw {
                    "<" => "<",
                    ">" => ">",
                    _ => "=",
                };
                ops.push((i, i + 1, op));
            }
            _ => {}
        }
        i += 1;
    }

    if depth != 0 {
        return FeatureKind::GeneralEnclosed;
    }

    // Plain media feature: `<mf-name> : <mf-value>`
    if !colons.is_empty() {
        if colons.len() != 1 || !ops.is_empty() || colons[0] != 1 {
            return FeatureKind::GeneralEnclosed;
        }
        let name_tok = &tokens[0];
        let val_tokens = &tokens[2..];
        if name_tok.kind == ValueTokenKind::Ident
            && is_valid_feature_name(name_tok.raw)
            && is_valid_mf_value(val_tokens)
        {
            return FeatureKind::Plain { name: name_tok.raw };
        }
        return FeatureKind::GeneralEnclosed;
    }

    // Range media feature
    match *ops.as_slice() {
        [(op_start, op_end, _op)] => {
            let left = &tokens[..op_start];
            let right = &tokens[op_end..];
            if let [name_tok] = left
                && name_tok.kind == ValueTokenKind::Ident
                && is_valid_feature_name(name_tok.raw)
                && is_valid_mf_value(right)
            {
                return FeatureKind::Range { name: name_tok.raw };
            }
            if let [name_tok] = right
                && name_tok.kind == ValueTokenKind::Ident
                && is_valid_feature_name(name_tok.raw)
                && is_valid_mf_value(left)
            {
                return FeatureKind::Range { name: name_tok.raw };
            }
            FeatureKind::GeneralEnclosed
        }
        [(op1_start, op1_end, op1), (op2_start, op2_end, op2)] => {
            let same_dir = (matches!(op1, "<" | "<=") && matches!(op2, "<" | "<="))
                || (matches!(op1, ">" | ">=") && matches!(op2, ">" | ">="));
            if !same_dir {
                return FeatureKind::GeneralEnclosed;
            }
            let left = &tokens[..op1_start];
            let mid = &tokens[op1_end..op2_start];
            let right = &tokens[op2_end..];
            if let [name_tok] = mid
                && name_tok.kind == ValueTokenKind::Ident
                && is_valid_feature_name(name_tok.raw)
                && is_valid_mf_value(left)
                && is_valid_mf_value(right)
            {
                return FeatureKind::Range { name: name_tok.raw };
            }
            FeatureKind::GeneralEnclosed
        }
        _ => FeatureKind::GeneralEnclosed,
    }
}

/// Returns `true` if `tokens` is a valid `<mf-value>` in `@csstools/media-query-list-parser`.
fn is_valid_mf_value(tokens: &[ValueToken<'_>]) -> bool {
    if tokens.is_empty() {
        return false;
    }
    if let [single] = tokens {
        return match single.kind {
            ValueTokenKind::Ident => is_valid_feature_name(single.raw),
            ValueTokenKind::Number => true,
            ValueTokenKind::Dimension { num_len } => {
                let unit = &single.raw[num_len..];
                !unit.is_empty() && unit != "%" && is_valid_feature_name(unit)
            }
            _ => false,
        };
    }
    if let Some(fn_name) = single_function_name(tokens) {
        return fn_name.eq_ignore_ascii_case("env") || is_math_function(fn_name);
    }
    // Ratio: `<left> / <right>` where both operands are numbers or math/`env()` functions
    let mut depth = 0usize;
    let mut slash_idx = None;
    for (i, tok) in tokens.iter().enumerate() {
        match tok.kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::Other if tok.raw == "(" => depth += 1,
            ValueTokenKind::CloseParen => depth = depth.saturating_sub(1),
            ValueTokenKind::Slash if depth == 0 => {
                if slash_idx.is_some() {
                    return false;
                }
                slash_idx = Some(i);
            }
            _ => {}
        }
    }
    if let Some(idx) = slash_idx {
        let left = &tokens[..idx];
        let right = &tokens[idx + 1..];
        return is_ratio_operand(left) && is_ratio_operand(right);
    }
    false
}

/// Returns `true` if `tokens` is a valid `<ratio>` operand (a number, `env()`, or math function).
fn is_ratio_operand(tokens: &[ValueToken<'_>]) -> bool {
    matches!(tokens, [single] if single.kind == ValueTokenKind::Number)
        || single_function_name(tokens)
            .is_some_and(|fn_name| fn_name.eq_ignore_ascii_case("env") || is_math_function(fn_name))
}

/// If `tokens` is a single balanced function call `[Function, ..., CloseParen]`, returns its name.
fn single_function_name<'a>(tokens: &[ValueToken<'a>]) -> Option<&'a str> {
    let first = tokens.first()?;
    if first.kind != ValueTokenKind::Function {
        return None;
    }
    let name = &first.raw[..first.raw.len() - 1];
    if tokens.len() == 1 {
        return Some(name);
    }
    let mut depth = 0usize;
    for (i, tok) in tokens.iter().enumerate() {
        match tok.kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::Other if tok.raw == "(" => depth += 1,
            ValueTokenKind::CloseParen => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return (i + 1 == tokens.len()).then_some(name);
                }
            }
            _ => {}
        }
    }
    None
}

impl Rule for MediaQueryNoInvalid {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        for (p_start, p_end) in scan_media_preludes(ctx.source) {
            for (q_start, q_end) in split_top_level_commas(ctx.source, p_start, p_end) {
                self.check_single_media_query(ctx.source, q_start, q_end, ctx);
            }
        }
    }
}

/// Scans `src` for `@media` preludes and returns their `(start, end)` byte offsets.
fn scan_media_preludes(src: &str) -> Vec<(usize, usize)> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < len {
        let b = bytes[i];
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        if b == b'\'' || b == b'"' {
            let quote = b;
            i += 1;
            while i < len {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(len);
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
        if b == b'@' && i + 6 <= len && src[i + 1..i + 6].eq_ignore_ascii_case("media") {
            let after_name = i + 6;
            if after_name == len
                || bytes[after_name].is_ascii_whitespace()
                || matches!(bytes[after_name], b'(' | b'{' | b';' | b'/')
            {
                let mut j = after_name;
                let mut paren_depth = 0usize;
                while j < len {
                    let c = bytes[j];
                    if c == b'/' && j + 1 < len && bytes[j + 1] == b'*' {
                        j += 2;
                        while j + 1 < len && !(bytes[j] == b'*' && bytes[j + 1] == b'/') {
                            j += 1;
                        }
                        j = (j + 2).min(len);
                        continue;
                    }
                    if c == b'\'' || c == b'"' {
                        let quote = c;
                        j += 1;
                        while j < len {
                            if bytes[j] == b'\\' {
                                j = (j + 2).min(len);
                                continue;
                            }
                            if bytes[j] == quote {
                                j += 1;
                                break;
                            }
                            j += 1;
                        }
                        continue;
                    }
                    match c {
                        b'(' => paren_depth += 1,
                        b')' => paren_depth = paren_depth.saturating_sub(1),
                        b'{' | b';' if paren_depth == 0 => break,
                        _ => {}
                    }
                    j += 1;
                }
                out.push((after_name, j));
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Top-level lexical item inside a media query or parenthesized media condition.
enum TopItem<'a> {
    Word { text: &'a str },
    Paren { start: usize, end: usize },
}

/// Lexes `src[start..end]` into top-level words and balanced parenthesized groups.
fn lex_top_level_items<'a>(src: &'a str, start: usize, end: usize) -> Option<Vec<TopItem<'a>>> {
    let bytes = src.as_bytes();
    let mut i = start;
    let mut items = Vec::new();
    while i < end {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if bytes[i] == b'/' && i + 1 < end && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < end && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(end);
            continue;
        }
        if bytes[i] == b'(' {
            let p_start = i;
            let mut depth = 1usize;
            i += 1;
            while i < end && depth > 0 {
                if bytes[i] == b'/' && i + 1 < end && bytes[i + 1] == b'*' {
                    i += 2;
                    while i + 1 < end && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                        i += 1;
                    }
                    i = (i + 2).min(end);
                    continue;
                }
                if bytes[i] == b'\'' || bytes[i] == b'"' {
                    let quote = bytes[i];
                    i += 1;
                    while i < end {
                        if bytes[i] == b'\\' {
                            i = (i + 2).min(end);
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
                if bytes[i] == b'(' {
                    depth += 1;
                } else if bytes[i] == b')' {
                    depth -= 1;
                }
                i += 1;
            }
            if depth != 0 {
                return None;
            }
            items.push(TopItem::Paren {
                start: p_start,
                end: i,
            });
            continue;
        }
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'-' || bytes[i] == b'_' {
            let w_start = i;
            i += 1;
            while i < end
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b'_')
            {
                i += 1;
            }
            if i < end && bytes[i] == b'(' {
                return None;
            }
            items.push(TopItem::Word {
                text: &src[w_start..i],
            });
            continue;
        }
        return None;
    }
    Some(items)
}

/// Splits `src[start..end]` at top-level commas (outside parentheses, strings, and comments).
fn split_top_level_commas(src: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut cur_start = start;
    let mut i = start;
    while i < end {
        if bytes[i] == b'/' && i + 1 < end && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < end && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(end);
            continue;
        }
        if bytes[i] == b'\'' || bytes[i] == b'"' {
            let quote = bytes[i];
            i += 1;
            while i < end {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(end);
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
        match bytes[i] {
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                out.push((cur_start, i));
                cur_start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push((cur_start, end));
    out
}

/// Trims leading and trailing ASCII whitespace from `src[start..end]`.
fn trim_bounds(src: &str, mut start: usize, mut end: usize) -> (usize, usize) {
    let bytes = src.as_bytes();
    while start < end && bytes[start].is_ascii_whitespace() {
        start += 1;
    }
    while end > start && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    (start, end)
}

/// Returns `true` if `name` is a syntactically valid `<media-type>` identifier.
fn is_valid_media_type(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if matches!(lower.as_str(), "only" | "not" | "and" | "or" | "layer") {
        return false;
    }
    name.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Returns `true` if `name` is a syntactically valid `<mf-name>` identifier.
fn is_valid_feature_name(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let bytes = name.as_bytes();
    if !(bytes[0].is_ascii_alphabetic() || bytes[0] == b'-' || bytes[0] == b'_') {
        return false;
    }
    bytes
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::{MediaQueryNoInvalid, rejected_message};
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = MediaQueryNoInvalid::NAME;

    fn rejected(query: &str) -> String {
        rejected_message(query, None)
    }

    fn rejected_with_reason(query: &str, reason: &str) -> String {
        rejected_message(query, Some(reason))
    }

    #[test]
    fn default_config() {
        let pass = [
            "@media screen {}",
            "@media print {}",
            "@media all {}",
            "@media {}",
            "@media screen and (color) {}",
            "@media only screen and (color) {}",
            "@media speech and (device-aspect-ratio: 16/9) {}",
            "@media (width >= 600px) {}",
            "@media (width: 600px) {}",
            "@media not (width <= -100px) {}",
            "@media not (resolution: -300dpi) {}",
            "@media (min-width: 320.01px) {}",
            "@media not (color) {}",
            "@media (width < 600px) and (height < 600px) {}",
            "@media (width < 600px) and (height < 600px) {}",
            "@media (not (color)) or (hover) {}",
            "@media (not (color)) and (not (hover)) {}",
            "@media (not (color)) and (not (hover)) {}",
            "@media screen and (max-weight: 3kg) and (color), (color) {}",
            "@media not unknown {}",
        ];
        let fail = [
            reject("@media @foo {}", None, rejected("@foo"), (1, 8, 1, 12)),
            reject(
                "@media screen or (min-width > 500px) {}",
                None,
                rejected("screen or (min-width > 500px)"),
                (1, 8, 1, 37),
            ),
            reject(
                "@media ((min-width: 300px) and (hover: hover) or (aspect-ratio: 1 / 1)) {}",
                None,
                rejected("((min-width: 300px) and (hover: hover) or (aspect-ratio: 1 / 1))"),
                (1, 8, 1, 72),
            ),
            reject(
                "@media (min-width: var(--foo)) {}",
                None,
                rejected("(min-width: var(--foo))"),
                (1, 8, 1, 31),
            ),
            reject(
                "@media (min-width: 50%) {}",
                None,
                rejected("(min-width: 50%)"),
                (1, 8, 1, 24),
            ),
            reject(
                "@media ((color: 2) and (min-width: 50%)) {}",
                None,
                rejected("(min-width: 50%)"),
                (1, 24, 1, 40),
            ),
            reject_warnings(
                "@media ((color: foo(--bar)) and (min-width: 50%)) {}",
                None,
                vec![
                    (rejected("(color: foo(--bar))"), (1, 9, 1, 28)),
                    (rejected("(min-width: 50%)"), (1, 33, 1, 49)),
                ],
            ),
            reject_warnings(
                "@media (color: foo(--bar)), (min-width: 50%) {}",
                None,
                vec![
                    (rejected("(color: foo(--bar))"), (1, 8, 1, 27)),
                    (rejected("(min-width: 50%)"), (1, 29, 1, 45)),
                ],
            ),
            reject(
                "@media (--foo: 2) {}",
                None,
                rejected_with_reason(
                    "(--foo: 2)",
                    "custom media queries can only be used in boolean queries",
                ),
                (1, 8, 1, 18),
            ),
            reject(
                "@media (min-width < 500px) {}",
                None,
                rejected_with_reason(
                    "(min-width < 500px)",
                    "\"min-\" and \"max-\" prefixes are not needed when using range queries",
                ),
                (1, 8, 1, 27),
            ),
            reject(
                "@media (min-width) {}",
                None,
                rejected_with_reason(
                    "(min-width)",
                    "\"min-\" and \"max-\" prefixes are not needed in boolean queries",
                ),
                (1, 8, 1, 19),
            ),
            reject(
                "@media (grid < 0) {}",
                None,
                rejected_with_reason(
                    "(grid < 0)",
                    "discrete features can only be used in plain and boolean queries",
                ),
                (1, 8, 1, 18),
            ),
            reject(
                "@media (not (color) and (hover)) {}",
                None,
                rejected("(not (color) and (hover))"),
                (1, 8, 1, 33),
            ),
            reject(
                "@media (color) and (hover) or (width) {}",
                None,
                rejected("(color) and (hover) or (width)"),
                (1, 8, 1, 38),
            ),
            reject(
                "@media (width => 100px) {}",
                None,
                rejected("(width => 100px)"),
                (1, 8, 1, 24),
            ),
            reject(
                "@media (width == 100px) {}",
                None,
                rejected("(width == 100px)"),
                (1, 8, 1, 24),
            ),
            reject(
                "@media not(min-width: 100px) {}",
                None,
                rejected("not(min-width: 100px)"),
                (1, 8, 1, 29),
            ),
            reject(
                "@media foo screen {}",
                None,
                rejected("foo screen"),
                (1, 8, 1, 18),
            ),
            reject(
                "@media not screen foo (min-width: 300px) {}",
                None,
                rejected("not screen foo (min-width: 300px)"),
                (1, 8, 1, 41),
            ),
            reject(
                "@media (--foo: 300px) {}",
                None,
                rejected_with_reason(
                    "(--foo: 300px)",
                    "custom media queries can only be used in boolean queries",
                ),
                (1, 8, 1, 22),
            ),
            reject(
                "@media (--foo < 300px) {}",
                None,
                rejected_with_reason(
                    "(--foo < 300px)",
                    "custom media queries can only be used in boolean queries",
                ),
                (1, 8, 1, 23),
            ),
        ];
        Tester::new(RULE_NAME, json!([true]), pass, fail).test();
    }

    #[test]
    fn ignore_functions() {
        let pass = [
            "@media (min-width: theme(screens.md)) {}",
            "@media (min-width: theme(screens.md) and fooFunction(300px)) {}",
            "@media (min-width: getDefaultWidth()) {}",
            "@media (min-width: theme(screens.md) and var(300px)) {}",
            "@media (min-width: var(300px) or theme(screens.md)) {}",
            "@media theme(screens.md) {}",
            "@media (min-width: fooFunction(300px)), (min-width: theme(screens.md)) {}",
        ];
        let fail = [
            reject(
                "@media (min-width: var(--foo)) {}",
                None,
                rejected("(min-width: var(--foo))"),
                (1, 8, 1, 31),
            ),
            reject(
                "@media (min-width: var(--foo)) {}",
                None,
                rejected("(min-width: var(--foo))"),
                (1, 8, 1, 31),
            ),
            reject(
                "@media var(--foo) {}",
                None,
                rejected("var(--foo)"),
                (1, 8, 1, 18),
            ),
            reject(
                "@media (min-width: var(300px)), (min-width: theme(screens.md)) {}",
                None,
                rejected("(min-width: var(300px))"),
                (1, 8, 1, 31),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreFunctions": ["theme", "fooFunction", "/^get.*$/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn extra_edge_cases() {
        let pass = [
            // Reverse 2-bound and 3-bound range queries
            "@media (600px >= width) {}",
            "@media (100px <= width < 600px) {}",
            "@media (600px > width >= 100px) {}",
            // Custom media query in boolean context is valid
            "@media (--custom-mq) {}",
            // Standard CSS math functions and env() are valid media feature values
            "@media (width >= calc(100px + 20px)) {}",
            "@media (min-width: env(safe-area-inset-left)) {}",
            "@media (aspect-ratio: 1 / calc(2)) {}",
            // Comments inside media features
            "@media (width /* comment : */ >= /* ( */ 600px) {}",
        ];
        let fail = [
            reject(
                "@media (500px > min-width) {}",
                None,
                rejected_with_reason(
                    "(500px > min-width)",
                    "\"min-\" and \"max-\" prefixes are not needed when using range queries",
                ),
                (1, 8, 1, 27),
            ),
            reject(
                "@media (100px < max-width < 500px) {}",
                None,
                rejected_with_reason(
                    "(100px < max-width < 500px)",
                    "\"min-\" and \"max-\" prefixes are not needed when using range queries",
                ),
                (1, 8, 1, 35),
            ),
            reject(
                "@media (0 < grid < 1) {}",
                None,
                rejected_with_reason(
                    "(0 < grid < 1)",
                    "discrete features can only be used in plain and boolean queries",
                ),
                (1, 8, 1, 22),
            ),
            // Incompatible directions in 3-bound range (`<` and `>`) -> GeneralEnclosed
            reject(
                "@media (100px < width > 500px) {}",
                None,
                rejected("(100px < width > 500px)"),
                (1, 8, 1, 31),
            ),
        ];
        Tester::new(RULE_NAME, json!([true]), pass, fail).test();
    }
}
