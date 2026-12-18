//! Inspects `oxc_css_parser` nodes and recovers source text for names, values, and preludes.
//!
//! Pass the same `source` the nodes were parsed from. Spans use zero-based UTF-8
//! byte offsets into that source, with an exclusive end.
//!
//! Everything here works on bare nodes and text. Queries that need the lint
//! context or the ancestor chain live in `crate::lint::standard`.

use oxc_css_parser::{
    Span,
    ast::{
        AtRule, AttributeSelectorMatcherKind, Declaration, Function, FunctionName, Ident,
        InterpolableIdent, QualifiedRule, SassVariableDeclaration, SelectorList,
    },
};

use crate::utils::syntax::{
    has_interpolation, is_custom_property, is_standard_syntax_property, is_standard_syntax_selector,
};
#[cfg(test)]
use oxc_css_parser::ast::{InterpolableStr, Str};

/// Converts a byte count to a span offset, saturating at `u32::MAX`.
///
/// Spans hold `u32` offsets, so the parser cannot have produced a longer source.
fn to_offset(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

/// The text of `source` covered by `span`, or `None` if the range is out of
/// bounds or splits a character.
fn span_text(source: &str, span: Span) -> Option<&str> {
    source.get(span.start as usize..span.end as usize)
}

/// Byte length of the whitespace at the start of `text`.
fn leading_whitespace_len(text: &str) -> usize {
    text.len() - text.trim_start().len()
}

/// Returns the source [`Span`] of a potentially interpolated identifier.
#[inline]
#[must_use]
pub fn ident_span(ident: &InterpolableIdent<'_>) -> Span {
    match ident {
        InterpolableIdent::Literal(lit) => lit.span,
        InterpolableIdent::SassInterpolated(interp) => interp.span,
        InterpolableIdent::LessInterpolated(interp) => interp.span,
        InterpolableIdent::Placeholder(ph) => ph.span,
    }
}

/// Returns the parser's decoded name for a literal identifier, or `None`
/// for an interpolated identifier or placeholder.
#[inline]
#[must_use]
pub fn ident_name<'a>(ident: &'a InterpolableIdent<'a>) -> Option<&'a str> {
    match ident {
        InterpolableIdent::Literal(lit) => Some(lit.name),
        InterpolableIdent::SassInterpolated(_)
        | InterpolableIdent::LessInterpolated(_)
        | InterpolableIdent::Placeholder(_) => None,
    }
}

/// Returns the raw source slice covered by `ident`, preserving escapes.
///
/// For example, the identifier written as `co\lor` has raw text `co\lor`
/// but [`ident_name`] returns `color`.
///
/// # Panics
///
/// Panics if the identifier span is not a valid slice of `source`.
#[inline]
#[must_use]
#[cfg(test)]
pub fn ident_raw<'a>(ident: &'a InterpolableIdent<'a>, source: &'a str) -> &'a str {
    let sp = ident_span(ident);
    &source[sp.start as usize..sp.end as usize]
}

/// Returns `true` if `ident` is a standard CSS identifier without preprocessor interpolation.
#[inline]
#[must_use]
#[cfg(test)]
pub fn is_standard_syntax_ident(ident: &InterpolableIdent<'_>) -> bool {
    match ident {
        InterpolableIdent::Literal(lit) => !has_interpolation(lit.name),
        InterpolableIdent::SassInterpolated(_)
        | InterpolableIdent::LessInterpolated(_)
        | InterpolableIdent::Placeholder(_) => false,
    }
}

/// Extracts the underlying [`Str`] node if `s` is a non-interpolated string literal.
#[inline]
#[must_use]
#[cfg(test)]
pub fn str_literal<'a>(s: &'a InterpolableStr<'a>) -> Option<&'a Str<'a>> {
    match s {
        InterpolableStr::Literal(lit) => Some(lit),
        InterpolableStr::SassInterpolated(_) | InterpolableStr::LessInterpolated(_) => None,
    }
}

/// Extracts the literal [`Ident`] of a function call. Returns `None` for
/// interpolated or namespaced calls, such as `math.div(1, 2)`.
#[inline]
#[must_use]
pub fn function_ident<'a>(func: &'a Function<'a>) -> Option<&'a Ident<'a>> {
    match &func.name {
        FunctionName::Ident(InterpolableIdent::Literal(ident)) => Some(ident),
        _ => None,
    }
}

/// Splits a raw function call span (`name(args)`) into `(name_str, name_span, args_span)`.
///
/// Splits at the first `(` and excludes the final `)` from the argument span.
/// The slices are not trimmed, and parentheses are not checked for balance.
/// Returns `None` if `func_span` is not a valid slice of `source`, contains no
/// `(`, or does not end in `)`.
#[must_use]
#[cfg(test)]
pub fn extract_function_name_and_args(source: &str, func_span: Span) -> Option<(&str, Span, Span)> {
    let raw = span_text(source, func_span)?;
    let open_rel = raw.find('(')?;
    if !raw.ends_with(')') {
        return None;
    }
    let name = &raw[..open_rel];
    // The `)` that ends `raw` comes after the first `(`, so the argument span
    // is never inverted.
    let open = func_span.start + to_offset(open_rel);
    let name_span = Span {
        start: func_span.start,
        end: open,
    };
    let args_span = Span {
        start: open + 1,
        end: func_span.end - 1,
    };
    Some((name, name_span, args_span))
}

/// Returns `true` if `decl` is a standard CSS declaration (excluding SCSS variables
/// and interpolated property names).
#[must_use]
pub fn is_standard_syntax_declaration(decl: &Declaration<'_>) -> bool {
    let Some(name) = ident_name(&decl.name) else {
        return false;
    };
    is_standard_syntax_property(name) || is_custom_property(name)
}

/// Screens out interpolated names and preludes, as well as Less-style calls
/// that have neither a parsed prelude nor a block.
///
/// This does not check whether the at-rule name is known to CSS: SCSS
/// `@include foo;` passes the check.
#[must_use]
pub fn is_standard_syntax_at_rule(source: &str, at_rule: &AtRule<'_>) -> bool {
    let name = at_rule.name.name;
    if has_interpolation(name) {
        return false;
    }
    if let Some(prelude_span) = at_rule_prelude_span(source, at_rule) {
        let prelude_raw = span_text(source, prelude_span).unwrap_or("");
        if has_interpolation(prelude_raw) {
            return false;
        }
    }
    // Less detached rulesets / mixins calling `@foo();` without space after name
    if at_rule.prelude.is_none() && at_rule.block.is_none() {
        let after_name = Span {
            start: at_rule.name.span.end,
            end: at_rule.span.end,
        };
        let rest = span_text(source, after_name).unwrap_or("");
        if rest.trim_start().starts_with('(') {
            return false;
        }
    }
    true
}

/// Returns `true` if the source text of `list` is a standard selector
/// (see [`is_standard_syntax_selector`]). An unsliceable span counts as empty text.
#[must_use]
pub fn is_standard_syntax_selector_list(source: &str, list: &SelectorList<'_>) -> bool {
    is_standard_syntax_selector(span_text(source, list.span).unwrap_or(""))
}

/// Returns `true` if the selector of `rule` is standard syntax.
#[must_use]
pub fn is_standard_syntax_rule(source: &str, rule: &QualifiedRule<'_>) -> bool {
    is_standard_syntax_selector_list(source, &rule.selector)
}

/// Source text of an attribute selector operator.
#[must_use]
pub fn attribute_operator(kind: &AttributeSelectorMatcherKind) -> &'static str {
    match kind {
        AttributeSelectorMatcherKind::Exact => "=",
        AttributeSelectorMatcherKind::MatchWord => "~=",
        AttributeSelectorMatcherKind::ExactOrPrefixThenHyphen => "|=",
        AttributeSelectorMatcherKind::Prefix => "^=",
        AttributeSelectorMatcherKind::Suffix => "$=",
        AttributeSelectorMatcherKind::Substring => "*=",
    }
}

/// Computes the trimmed byte [`Span`] of a declaration's value from raw offsets,
/// excluding the leading `:` and any trailing `!important` annotation or `;`.
///
/// Pass the exclusive ends of the name and declaration as `name_end` and
/// `decl_end`. If supplied, `important_start` replaces `decl_end` as the scan
/// limit. The limit is clamped to the length of `source`. Returns `None` if
/// there is no colon before the limit or the value cannot be sliced. An empty
/// value returns a zero-length span after the colon.
#[must_use]
pub fn declaration_value_span(
    source: &str,
    name_end: u32,
    decl_end: u32,
    important_start: Option<u32>,
) -> Option<Span> {
    let bytes = source.as_bytes();
    let limit = (important_start.unwrap_or(decl_end) as usize).min(bytes.len());
    let head = bytes.get(name_end as usize..limit)?;
    let colon = name_end as usize + memchr::memchr(b':', head)?;
    let pos = colon + 1;
    let slice = source.get(pos..limit)?;
    let trimmed = slice.trim().trim_end_matches(';').trim_end();
    if trimmed.is_empty() {
        let at = to_offset(pos);
        return Some(Span { start: at, end: at });
    }
    let start = to_offset(pos + leading_whitespace_len(slice));
    Some(Span {
        start,
        end: start + to_offset(trimmed.len()),
    })
}

/// Returns the byte [`Span`] of `decl`'s value (excluding `!important` and trailing `;`).
#[must_use]
pub fn decl_value_span(source: &str, decl: &Declaration<'_>) -> Option<Span> {
    let name_end = ident_span(&decl.name).end;
    let important_start = decl.important.as_ref().map(|imp| imp.span.start);
    declaration_value_span(source, name_end, decl.span.end, important_start)
}

/// The value [`Span`] of a `$variable: value` declaration, trimmed and without the `;`.
/// Returns `None` if the value is empty or the source range cannot be sliced.
#[must_use]
pub fn sass_variable_value_span(source: &str, decl: &SassVariableDeclaration<'_>) -> Option<Span> {
    let after_colon = Span {
        start: decl.colon_span.end,
        end: decl.span.end,
    };
    let raw = span_text(source, after_colon)?;
    let value = raw.trim_end().trim_end_matches(';').trim();
    let start = decl.colon_span.end + to_offset(leading_whitespace_len(raw));
    (!value.is_empty()).then(|| Span {
        start,
        end: start + to_offset(value.len()),
    })
}

/// Returns both the raw slice and [`Span`] of `decl`'s value (excluding `!important`).
#[must_use]
pub fn decl_value_raw<'a>(source: &'a str, decl: &Declaration<'a>) -> Option<(&'a str, Span)> {
    let span = decl_value_span(source, decl)?;
    let raw = span_text(source, span)?;
    Some((raw, span))
}

/// Length of the closing parentheses, and the whitespace between them, that
/// follow `end_limit` and balance the unclosed `(` of `slice`.
///
/// `slice` is the text before `end_limit`. Returns 0 if nothing is unbalanced.
fn swallowed_paren_len(source: &str, end_limit: usize, slice: &str) -> usize {
    let open = memchr::memchr_iter(b'(', slice.as_bytes()).count();
    let close = memchr::memchr_iter(b')', slice.as_bytes()).count();
    let mut missing = open.saturating_sub(close);
    if missing == 0 {
        return 0;
    }
    let mut extra = 0;
    for (i, b) in source.get(end_limit..).unwrap_or("").bytes().enumerate() {
        match b {
            b')' if missing > 0 => {
                missing -= 1;
                extra = i + 1;
            }
            b if b.is_ascii_whitespace() => {}
            _ => break,
        }
    }
    extra
}

/// Returns the trimmed byte [`Span`] of the text between `@name` and the block,
/// semicolon, or end of the at-rule. Returns `None` if that text is empty or
/// cannot be sliced. Internal whitespace and comments are preserved.
#[must_use]
pub fn at_rule_prelude_span(source: &str, at_rule: &AtRule<'_>) -> Option<Span> {
    let name_end = at_rule.name.span.end as usize;
    let at_rule_end = at_rule.span.end as usize;
    let end_limit = if let Some(block) = &at_rule.block {
        block.span.start as usize
    } else {
        let raw = source.get(name_end..at_rule_end)?;
        if raw.ends_with(';') {
            at_rule_end - 1
        } else {
            at_rule_end
        }
    };
    if name_end >= end_limit {
        return None;
    }
    let mut slice = source.get(name_end..end_limit)?;
    // oxc ends `url( x )` preludes before their `)`; take the missing parens back.
    // Only a block-less at-rule can be affected, so skip the counting otherwise.
    if at_rule.block.is_none() {
        let extra = swallowed_paren_len(source, end_limit, slice);
        slice = source.get(name_end..end_limit + extra)?;
    }
    let trimmed = slice.trim();
    if trimmed.is_empty() {
        return None;
    }
    let start = to_offset(name_end + leading_whitespace_len(slice));
    Some(Span {
        start,
        end: start + to_offset(trimmed.len()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Syntax::{Css, Less, Sass, Scss};
    use oxc_css_parser::{
        Allocator, ParserBuilder, Syntax,
        ast::{ComponentValue, Statement, Stylesheet},
    };

    #[derive(Default)]
    struct Nodes<'a> {
        decls: Vec<&'a Declaration<'a>>,
        at_rules: Vec<&'a AtRule<'a>>,
        first_rule: Option<Option<&'a QualifiedRule<'a>>>,
    }

    fn walk<'a>(stmts: &'a [Statement<'a>], out: &mut Nodes<'a>) {
        for stmt in stmts {
            if out.first_rule.is_none() {
                out.first_rule = Some(match stmt {
                    Statement::QualifiedRule(r) => Some(r),
                    _ => None,
                });
            }
            match stmt {
                Statement::Declaration(d) => out.decls.push(d),
                Statement::QualifiedRule(r) => walk(r.block.statements, out),
                Statement::AtRule(a) => {
                    out.at_rules.push(a);
                    if let Some(b) = &a.block {
                        walk(b.statements, out);
                    }
                }
                Statement::KeyframeBlock(k) => walk(k.block.statements, out),
                Statement::LessConditionalQualifiedRule(r) => walk(r.block.statements, out),
                Statement::LessMixinDefinition(m) => walk(m.block.statements, out),
                Statement::UnknownQualifiedRule(r) => walk(r.block.statements, out),
                _ => {}
            }
        }
    }

    fn with_nodes<R>(src: &str, syntax: Syntax, f: impl FnOnce(&Nodes<'_>) -> R) -> R {
        let alloc = Allocator::default();
        let mut parser = ParserBuilder::new(&alloc, src)
            .syntax(syntax)
            .comments()
            .build();
        let sheet = parser
            .parse::<Stylesheet>()
            .unwrap_or_else(|e| panic!("{syntax:?} parse failed for {src:?}: {e:?}"));
        let mut nodes = Nodes::default();
        walk(sheet.statements, &mut nodes);
        f(&nodes)
    }

    fn first_decl<R>(src: &str, syntax: Syntax, f: impl FnOnce(&Declaration<'_>) -> R) -> R {
        with_nodes(src, syntax, |n| {
            f(n.decls.first().copied().expect("no declaration"))
        })
    }

    fn first_at_rule<R>(src: &str, syntax: Syntax, f: impl FnOnce(&AtRule<'_>) -> R) -> R {
        with_nodes(src, syntax, |n| {
            f(n.at_rules.first().copied().expect("no at-rule"))
        })
    }

    fn first_value<R>(src: &str, syntax: Syntax, f: impl FnOnce(&ComponentValue<'_>) -> R) -> R {
        first_decl(src, syntax, |d| f(d.value.first().expect("no value")))
    }

    type ExtractCase<'a> = (&'a str, Span, Option<(&'a str, Span, Span)>);
    type AtRuleCase<'a> = (&'a str, Syntax, &'a [(&'a str, bool)]);

    fn sp(start: u32, end: u32) -> Span {
        Span { start, end }
    }

    #[test]
    fn ident_helpers() {
        let cases: &[(&str, Syntax, Option<&str>, &str, bool)] = &[
            ("a { color: red }", Css, Some("color"), "color", true),
            ("a { --föo: red }", Css, Some("--föo"), "--föo", true),
            ("a { co\\lor: red }", Css, Some("color"), "co\\lor", true),
            ("a { prop#{$var}: 1px }", Scss, None, "prop#{$var}", false),
            ("a { #{$var}: 1px }", Scss, None, "#{$var}", false),
            ("a { @{p}: 1px }", Less, None, "@{p}", false),
            ("a { prop@{p}erty: 1px }", Less, None, "prop@{p}erty", false),
        ];
        for (src, syntax, name, raw, standard) in cases {
            first_decl(src, *syntax, |d| {
                assert_eq!(ident_name(&d.name), *name, "{src:?}");
                assert_eq!(ident_raw(&d.name, src), *raw, "{src:?}");
                let start = src.find(raw).unwrap() as u32;
                assert_eq!(
                    ident_span(&d.name),
                    sp(start, start + raw.len() as u32),
                    "{src:?}"
                );
                assert_eq!(is_standard_syntax_ident(&d.name), *standard, "{src:?}");
            });
        }
    }

    #[test]
    fn str_literal_cases() {
        let cases: &[(&str, Syntax, Option<&str>)] = &[
            ("a { content: 'a\\'b' }", Css, Some("'a\\'b'")),
            ("a { content: \"ü\" }", Css, Some("\"ü\"")),
            ("a { content: '' }", Css, Some("''")),
            ("a { content: \"a#{$b}c\" }", Scss, None),
            ("a { content: \"a@{b}c\" }", Less, None),
            ("a { content: \"plain\" }", Scss, Some("\"plain\"")),
        ];
        for (src, syntax, raw) in cases {
            first_value(src, *syntax, |v| {
                let ComponentValue::InterpolableStr(s) = v else {
                    panic!("not a string: {src:?}")
                };
                let lit = str_literal(s);
                assert_eq!(lit.map(|l| l.span.slice(src)), *raw, "{src:?}");
            });
        }
    }

    #[test]
    fn function_ident_cases() {
        let cases: &[(&str, Syntax, Option<&str>)] = &[
            ("a { color: rgb(0 0 0) }", Css, Some("rgb")),
            ("a { transform: translateX(1px) }", Css, Some("translateX")),
            (
                "a { color: -webkit-gradient(a) }",
                Css,
                Some("-webkit-gradient"),
            ),
            ("a { width: darken($c, 10%) }", Scss, Some("darken")),
            ("a { width: math.div(1, 2) }", Scss, None),
            ("a { width: #{$f}(1) }", Scss, None),
        ];
        for (src, syntax, name) in cases {
            first_value(src, *syntax, |v| {
                let ComponentValue::Function(f) = v else {
                    panic!("not a function: {src:?}")
                };
                assert_eq!(function_ident(f).map(|i| i.name), *name, "{src:?}");
            });
        }
    }

    #[test]
    fn extract_function_name_and_args_cases() {
        let cases: &[ExtractCase] = &[
            (
                "rgb(0, 0, 0)",
                sp(0, 12),
                Some(("rgb", sp(0, 3), sp(4, 11))),
            ),
            ("f()", sp(0, 3), Some(("f", sp(0, 1), sp(2, 2)))),
            ("a(b(c))", sp(0, 7), Some(("a", sp(0, 1), sp(2, 6)))),
            ("(x)", sp(0, 3), Some(("", sp(0, 0), sp(1, 2)))),
            ("föo(1)", sp(0, 7), Some(("föo", sp(0, 4), sp(5, 6)))),
            (
                "x: calc(1px + 2px);",
                sp(3, 18),
                Some(("calc", sp(3, 7), sp(8, 17))),
            ),
            ("f(a", sp(0, 3), None),
            ("fa)", sp(0, 3), None),
            ("", sp(0, 0), None),
            ("f()", sp(0, 9), None),
            ("föo(1)", sp(2, 7), None),
        ];
        for (src, span, expected) in cases {
            assert_eq!(
                extract_function_name_and_args(src, *span),
                *expected,
                "{src:?}"
            );
        }

        let src = "a { color: rgb(1 2 3) }";
        first_value(src, Css, |v| {
            let ComponentValue::Function(f) = v else {
                panic!()
            };
            let (name, name_span, args_span) = extract_function_name_and_args(src, f.span).unwrap();
            assert_eq!(
                (name, name_span.slice(src), args_span.slice(src)),
                ("rgb", "rgb", "1 2 3")
            );
        });
    }

    fn decls_standard(src: &str, syntax: Syntax) -> Vec<bool> {
        with_nodes(src, syntax, |n| {
            n.decls
                .iter()
                .copied()
                .map(is_standard_syntax_declaration)
                .collect()
        })
    }

    #[test]
    fn is_standard_syntax_declaration_cases() {
        let cases: &[(&str, Syntax, &[bool])] = &[
            ("a { a: b }", Css, &[true]),
            ("a { a: $b }", Css, &[true]),
            ("a { --custom-property: x }", Css, &[true]),
            ("a { a : calc(b + c) }", Css, &[true]),
            ("@page { size: A4 }", Css, &[true]),
            ("color: yellow;", Css, &[true]),
            ("$var: b", Scss, &[]),
            ("$list: (key: value, key2: value2)", Scss, &[]),
            ("$map: (value, value2)", Scss, &[]),
            ("a { $var: b }", Scss, &[]),
            ("a { $list: (key: value, key2: value2) }", Scss, &[]),
            ("a { $map: (value, value2) }", Scss, &[]),
            ("$foo: (key: value, key2: value2)", Scss, &[]),
            ("$foo: (\"key\": value, \"key2\": value2)", Scss, &[]),
            ("$foo: (value, value2)", Scss, &[]),
            ("namespace.$var: b", Scss, &[]),
            ("a { namespace.$var: b }", Scss, &[]),
            ("$var: b", Sass, &[]),
            ("$list: (key: value, key2: value2)", Sass, &[]),
            ("$map: (value, value2)", Sass, &[]),
            ("a\n\t$var: b", Sass, &[]),
            ("a\n\t$list: (key: value, key2: value2)", Sass, &[]),
            ("a\n\t$map: (value, value2)", Sass, &[]),
            ("a { height: (0) }", Scss, &[true]),
            ("a { height: (3px + 5px) * (2px + 4px) }", Scss, &[true]),
            ("a { &:extend(b) }", Less, &[]),
            ("@map: { key: value; }", Less, &[]),
        ];
        for (src, syntax, expected) in cases {
            assert_eq!(&decls_standard(src, *syntax), expected, "{src:?}");
        }
    }

    /// Stylelint treats these as standard; here an interpolated property name
    /// is never standard syntax.
    #[test]
    fn interpolated_property_names_are_not_standard_declarations() {
        let cases: &[(&str, Syntax)] = &[
            ("a { #{$var}: 10px; }", Scss),
            ("a { prop#{$var}: 10px; }", Scss),
            ("a { prop#{$var}erty: 10px; }", Scss),
            ("a { @{var}: 10px; }", Less),
            ("a { prop@{var}: 10px; }", Less),
            ("a { prop@{var}erty: 10px; }", Less),
        ];
        for (src, syntax) in cases {
            assert_eq!(decls_standard(src, *syntax), [false], "{src:?}");
        }
        // The indented syntax may parse these lines differently; whatever
        // declarations come out must still be non-standard.
        for src in [
            "a\n\t#{$var}: 10px",
            "a\n\tprop#{$var}: 10px",
            "a\n\tprop#{$var}erty: 10px",
        ] {
            assert!(
                decls_standard(src, Sass).iter().all(|&standard| !standard),
                "{src:?}"
            );
        }
    }

    /// Stylelint rejects declarations inside a Less map; here they are standard.
    #[test]
    fn declarations_inside_a_less_map_are_standard() {
        assert_eq!(decls_standard("#my-map() { key: value; }", Less), [true]);
    }

    /// Stylelint rejects the parent of a Sass nested property; here it is a
    /// standard declaration.
    #[test]
    fn a_nested_property_parent_is_a_standard_declaration() {
        assert_eq!(
            decls_standard("a { border: { style: solid; } }", Scss),
            [true]
        );
        assert_eq!(
            decls_standard("a\n\tborder:\n\t\tstyle: solid", Sass),
            [true]
        );
    }

    fn at_rules_standard(src: &str, syntax: Syntax) -> Vec<(String, bool)> {
        with_nodes(src, syntax, |n| {
            n.at_rules
                .iter()
                .map(|a| (a.name.name.to_string(), is_standard_syntax_at_rule(src, a)))
                .collect()
        })
    }

    #[test]
    fn is_standard_syntax_at_rule_cases() {
        let cases: &[AtRuleCase] = &[
            ("@import url(foo.css)", Css, &[("import", true)]),
            ("@import 'foo.css';", Css, &[("import", true)]),
            ("@import \"foo.css\";", Css, &[("import", true)]),
            (
                "@import url(\"fineprint.css\") print;",
                Css,
                &[("import", true)],
            ),
            ("@media (min-width: 100px) {};", Css, &[("media", true)]),
            ("@media\n(min-width: 100px) {};", Css, &[("media", true)]),
            ("@media\r\n(min-width: 100px) {};", Css, &[("media", true)]),
            ("@media(min-width: 100px) {};", Css, &[("media", true)]),
            (
                "@detached-ruleset: { background: red; }; .top { @detached-ruleset(); }",
                Less,
                &[],
            ),
            ("a { .mixin(); }", Less, &[]),
            (
                "@my-variable: 10px; .top { margin-top: @my-variable; }",
                Less,
                &[],
            ),
        ];
        for (src, syntax, expected) in cases {
            let got = at_rules_standard(src, *syntax);
            let got: Vec<_> = got.iter().map(|(n, b)| (n.as_str(), *b)).collect();
            assert_eq!(&got, expected, "{src:?}");
        }
    }

    #[test]
    fn is_standard_syntax_at_rule_interpolation() {
        let cases: &[(&str, Syntax, bool)] = &[
            ("@media #{$q} {}", Scss, false),
            ("@media @{q} {}", Less, false),
            ("@include foo;", Scss, true),
            ("@font-face {}", Css, true),
        ];
        for (src, syntax, expected) in cases {
            assert_eq!(
                first_at_rule(src, *syntax, |a| is_standard_syntax_at_rule(src, a)),
                *expected,
                "{src:?}"
            );
        }
    }

    /// Stylelint rejects a bare `@content`; here it is a standard at-rule.
    #[test]
    fn scss_content_is_a_standard_at_rule() {
        assert_eq!(
            at_rules_standard("@mixin mixin() { @content; };", Scss),
            [("mixin".to_string(), true), ("content".to_string(), true)]
        );
    }

    fn rule_standard(src: &str, syntax: Syntax) -> Option<bool> {
        with_nodes(src, syntax, |n| {
            n.first_rule
                .flatten()
                .map(|r| is_standard_syntax_rule(src, r))
        })
    }

    #[test]
    fn is_standard_syntax_rule_cases() {
        let cases: &[(&str, Syntax, Option<bool>)] = &[
            ("a {}", Css, Some(true)),
            ("when a {}", Css, Some(true)),
            ("a when {}", Css, Some(true)),
            ("a:last-child {}", Css, Some(true)),
            ("a:not(.a) {}", Css, Some(true)),
            ("a::after {}", Css, Some(true)),
            (":--custom-selector {}", Css, Some(true)),
            (":--custom-selector:--custom-selector {}", Css, Some(true)),
            ("--custom-property-set: {}", Css, None),
            ("foo: {};", Css, None),
            (".mixin-name(@var) {}", Less, None),
            (".mixin-name() {}", Less, None),
            (".mixin-name(@a, @b) {}", Less, None),
            (".mixin-name3(@a, @b) {}", Less, None),
            ("#mixin-name() {}", Less, None),
            (".box-shadow(@style, @c) when (iscolor(@c)) {}", Less, None),
            ("@foo: {};", Less, None),
            ("#namespace when (@mode=huge) {}", Less, None),
            (".mixin (@variable: 5) {}", Less, None),
            (".mixin (@variable) when (@variable = 10px) {}", Less, None),
            (".foo() when (@variable = true) {}", Less, None),
            (".foo()when(@variable = true) {}", Less, None),
            (".foo()   when   (@variable = true) {}", Less, None),
            (".foo()\nwhen\n(@variable = true) {}", Less, None),
            (".foo()\r\nwhen\r\n(@variable = true) {}", Less, None),
            (".foo() when (default()) {}", Less, None),
            (".foo() when not (@variable = true) {}", Less, None),
        ];
        for (src, syntax, expected) in cases {
            assert_eq!(rule_standard(src, *syntax), *expected, "{src:?}");
        }
    }

    #[test]
    fn is_standard_syntax_rule_interpolation() {
        let cases: &[(&str, Syntax, Option<bool>)] = &[
            (".a-#{$b} {}", Scss, Some(false)),
            ("%placeholder {}", Scss, Some(false)),
            (".a-@{b} {}", Less, Some(false)),
            ("a, b {}", Scss, Some(true)),
        ];
        for (src, syntax, expected) in cases {
            assert_eq!(rule_standard(src, *syntax), *expected, "{src:?}");
        }
    }

    #[test]
    fn declaration_value_span_cases() {
        let cases: &[(&str, u32, Option<u32>, Option<&str>)] = &[
            ("color: red;", 5, None, Some("red")),
            ("color: red !important", 5, Some(11), Some("red")),
            ("a :  b  ;", 1, None, Some("b")),
            ("a: b;;", 1, None, Some("b")),
            ("a: red /* x */ blue", 1, None, Some("red /* x */ blue")),
            ("a:\r\n  b\r\n", 1, None, Some("b")),
            ("a: 'ü'", 1, None, Some("'ü'")),
            ("a:b", 1, None, Some("b")),
            ("color red", 5, None, None),
            ("a !important: b", 1, Some(2), None),
        ];
        for (src, name_end, imp, expected) in cases {
            let got = declaration_value_span(src, *name_end, src.len() as u32, *imp);
            assert_eq!(got.map(|s| s.slice(src)), *expected, "{src:?}");
        }

        assert_eq!(
            declaration_value_span("color: red;", 5, 11, None),
            Some(sp(7, 10))
        );
        assert_eq!(
            declaration_value_span("color:;", 5, 7, None),
            Some(sp(6, 6))
        );
        assert_eq!(
            declaration_value_span("color:   ", 5, 9, None),
            Some(sp(6, 6))
        );
    }

    #[test]
    fn declaration_value_span_clamps_offsets_to_the_source() {
        let src = "a: b";
        // A declaration end beyond the source used to index out of bounds.
        assert_eq!(
            declaration_value_span(src, 1, 99, None).map(|s| s.slice(src)),
            Some("b")
        );
        assert_eq!(
            declaration_value_span(src, 1, 99, Some(99)).map(|s| s.slice(src)),
            Some("b")
        );
        // A name end beyond the limit, or beyond the source, has no colon to find.
        assert_eq!(declaration_value_span(src, 3, 2, None), None);
        assert_eq!(declaration_value_span(src, 50, 99, None), None);
        // A limit inside a multi-byte character cannot be sliced.
        assert_eq!(declaration_value_span("a: é", 1, 4, None), None);
    }

    #[test]
    fn decl_value_raw_cases() {
        let cases: &[(&str, Syntax, &str)] = &[
            ("a { color: red; }", Css, "red"),
            (
                "a { color: red /* foo */ blue; }",
                Css,
                "red /* foo */ blue",
            ),
            ("a { color: red !important; }", Css, "red"),
            ("a { color: red!IMPORTANT }", Css, "red"),
            ("a { color : \r\n red\r\n}", Css, "red"),
            ("a { --x: { a: b } }", Css, "{ a: b }"),
            ("a { --x:; }", Css, ""),
            ("a { content: 'a;b' }", Css, "'a;b'"),
            (
                "a { width: calc(1px + (2px * 3)) }",
                Css,
                "calc(1px + (2px * 3))",
            ),
            ("a { #{$p}: 1px #{$v} }", Scss, "1px #{$v}"),
            ("a { @{p}: @v }", Less, "@v"),
            ("a { color: red !important }", Scss, "red"),
        ];
        for (src, syntax, expected) in cases {
            first_decl(src, *syntax, |d| {
                let (raw, span) = decl_value_raw(src, d).unwrap();
                assert_eq!(raw, *expected, "{src:?}");
                assert_eq!(decl_value_span(src, d), Some(span), "{src:?}");
                assert_eq!(span.slice(src), raw);
            });
        }
    }

    #[test]
    fn at_rule_prelude_span_cases() {
        let cases: &[(&str, Syntax, Option<&str>)] = &[
            ("@media all {}", Css, Some("all")),
            (
                "@media all /* foo */ and print {}",
                Css,
                Some("all /* foo */ and print"),
            ),
            ("@import url(x.css) print;", Css, Some("url(x.css) print")),
            ("@import 'a.css'", Css, Some("'a.css'")),
            (
                "@media\r\n(min-width: 1px)\r\n{}",
                Css,
                Some("(min-width: 1px)"),
            ),
            ("@media{}", Css, None),
            ("@font-face {}", Css, None),
            ("@include foo;", Scss, Some("foo")),
            ("@media #{$q} {}", Scss, Some("#{$q}")),
            ("@font-feature-values Fönt {}", Css, Some("Fönt")),
        ];
        for (src, syntax, expected) in cases {
            first_at_rule(src, *syntax, |a| {
                assert_eq!(
                    at_rule_prelude_span(src, a).map(|s| s.slice(src)),
                    *expected,
                    "{src:?}"
                );
            });
        }
        first_at_rule("@media all {}", Css, |a| {
            assert_eq!(at_rule_prelude_span("@media all {}", a), Some(sp(7, 10)))
        });
    }

    #[test]
    fn to_offset_saturates() {
        assert_eq!(to_offset(7), 7);
        assert_eq!(to_offset(usize::MAX), u32::MAX);
    }

    #[test]
    fn swallowed_paren_len_cases() {
        // (source, end_limit, text before the limit, expected)
        let cases: &[(&str, usize, &str, usize)] = &[
            ("url( x )", 6, "url( x", 2),
            ("url( x ) ", 6, "url( x", 2),
            ("url( x ) )", 6, "url( x", 2),
            ("f(g(x ) )", 5, "f(g(x", 4),
            ("url( x y)", 6, "url( x", 0),
            ("a) b", 1, "a", 0),
            ("(x", 2, "(x", 0),
        ];
        for (source, end_limit, slice, expected) in cases {
            assert_eq!(
                swallowed_paren_len(source, *end_limit, slice),
                *expected,
                "{source:?}"
            );
        }
    }
}
