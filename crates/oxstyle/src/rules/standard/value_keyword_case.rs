use std::borrow::Cow;

use crate::{
    context::{Fix, LintContext},
    rules::function_name_case::CaseMode,
    utils::{
        ANIMATION_NAME_KEYWORDS, ANIMATION_SHORTHAND_KEYWORDS, CAMEL_CASE_KEYWORDS,
        COUNTER_INCREMENT_KEYWORDS, COUNTER_RESET_KEYWORDS, FONT_FAMILY_KEYWORDS,
        FONT_SHORTHAND_KEYWORDS, GRID_AREA_KEYWORDS, GRID_COLUMN_KEYWORDS, GRID_ROW_KEYWORDS,
        LIST_STYLE_SHORTHAND_KEYWORDS, LIST_STYLE_TYPE_KEYWORDS, OptionMatcher,
        SYSTEM_COLORS_KEYWORDS, ValueTokenKind, declaration_value_span, in_set_ignore_case,
        is_standard_syntax_value, options_matches, parse_option_matchers, sass_variable_value_span,
        secondary_bool, tokenize_value,
    },
};
use oxc_css_parser::{
    Span,
    ast::{Declaration, InterpolableIdent, SassVariableDeclaration},
};
use serde_json::{Map, Value};

const NAME: &str = ValueKeywordCase::NAME;
const IGNORED_FUNCTIONS: &[&str] = &["url", "var", "counter", "counters", "attr"];

crate::define_oxstyle_rule! {
    /// Enforces the case of value keywords.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/value-keyword-case>
    ///
    /// ### What it does
    ///
    /// Set to `"lower"` or `"upper"`. `camelCaseSvgKeywords: true` uses canonical
    /// camel case for recognized SVG keywords in `"lower"` mode only. Use
    /// `ignoreProperties`, `ignoreKeywords`, and `ignoreFunctions` with names or
    /// `/regex/` patterns. System colors and arguments of `url()`, `var()`, `attr()`,
    /// `counter()`, and `counters()` are exempt. Auto-fix rewrites the reported keyword.
    ///
    /// Example: `"lower"` changes `a { display: Flex; }` to `a { display: flex; }`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention, as keywords are
    /// [case-insensitive](https://www.w3.org/TR/CSS21/syndata.html#characters). For example,
    /// require lowercase, as the specifications write them.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    ///   display: Block;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    ///   display: block;
    /// }
    /// ```
    "value-keyword-case", style, fix = fix;
        #[derive(Debug, Clone)]
    pub struct ValueKeywordCase {
        mode: CaseMode,
        camel_case_svg_keywords: bool,
        ignore_properties: Vec<OptionMatcher>,
        ignore_keywords: Vec<OptionMatcher>,
        ignore_functions: Vec<OptionMatcher>,
    }
}

impl ValueKeywordCase {
    pub fn new(mode: CaseMode, secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            mode,
            camel_case_svg_keywords: secondary_bool(secondary, "camelCaseSvgKeywords")
                .unwrap_or(false),
            ignore_properties: parse_option_matchers(secondary, "ignoreProperties"),
            ignore_keywords: parse_option_matchers(secondary, "ignoreKeywords"),
            ignore_functions: parse_option_matchers(secondary, "ignoreFunctions"),
        }
    }
}

fn is_keyword(property: &str, word: &str) -> bool {
    let contains = |keywords| in_set_ignore_case(keywords, word);
    match property {
        "animation" => contains(ANIMATION_SHORTHAND_KEYWORDS) || contains(ANIMATION_NAME_KEYWORDS),
        "animation-name" => contains(ANIMATION_NAME_KEYWORDS),
        "font" => contains(FONT_SHORTHAND_KEYWORDS) || contains(FONT_FAMILY_KEYWORDS),
        "font-family" => contains(FONT_FAMILY_KEYWORDS),
        "counter-increment" => contains(COUNTER_INCREMENT_KEYWORDS),
        "counter-reset" => contains(COUNTER_RESET_KEYWORDS),
        "grid-row" | "grid-row-start" | "grid-row-end" => contains(GRID_ROW_KEYWORDS),
        "grid-column" | "grid-column-start" | "grid-column-end" => contains(GRID_COLUMN_KEYWORDS),
        "grid-area" => contains(GRID_AREA_KEYWORDS),
        "list-style" => {
            contains(LIST_STYLE_SHORTHAND_KEYWORDS) || contains(LIST_STYLE_TYPE_KEYWORDS)
        }
        "list-style-type" => contains(LIST_STYLE_TYPE_KEYWORDS),
        _ => true,
    }
}

fn minimal_edit(span: Span, actual: &str, expected: &str) -> (Span, String) {
    let actual_bytes = actual.as_bytes();
    let expected_bytes = expected.as_bytes();
    let max_prefix = actual_bytes.len().min(expected_bytes.len());
    let mut prefix_len = 0;
    while prefix_len < max_prefix && actual_bytes[prefix_len] == expected_bytes[prefix_len] {
        prefix_len += 1;
    }
    while prefix_len > 0
        && (!actual.is_char_boundary(prefix_len) || !expected.is_char_boundary(prefix_len))
    {
        prefix_len -= 1;
    }

    let max_suffix = actual_bytes.len().min(expected_bytes.len()) - prefix_len;
    let mut suffix_len = 0;
    while suffix_len < max_suffix
        && actual_bytes[actual_bytes.len() - 1 - suffix_len]
            == expected_bytes[expected_bytes.len() - 1 - suffix_len]
    {
        suffix_len += 1;
    }
    while suffix_len > 0
        && (!actual.is_char_boundary(actual.len() - suffix_len)
            || !expected.is_char_boundary(expected.len() - suffix_len))
    {
        suffix_len -= 1;
    }

    let edit_start = span.start + prefix_len as u32;
    let edit_end = span.end - suffix_len as u32;
    let replacement = expected[prefix_len..expected.len() - suffix_len].to_owned();
    (
        Span {
            start: edit_start,
            end: edit_end,
        },
        replacement,
    )
}

impl crate::rules::CssRule for ValueKeywordCase {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        let mode = if primary.as_str() == Some("upper") {
            CaseMode::Upper
        } else {
            CaseMode::Lower
        };
        Some(ValueKeywordCase::new(mode, secondary_map))
    }

    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        match node.kind() {
            crate::lint::semantic::AstKind::Declaration(decl) => self.check_declaration(decl, ctx),
            crate::lint::semantic::AstKind::SassVariableDeclaration(decl) => {
                self.check_sass_variable_declaration(decl, ctx)
            }
            _ => {}
        }
    }
}

crate::impl_rule_runner!(
    ValueKeywordCase,
    run = [Declaration, SassVariableDeclaration]
);

impl ValueKeywordCase {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let InterpolableIdent::Literal(ident) = &decl.name else {
            return;
        };
        let imp_start = decl.important.as_ref().map(|i| i.span.start);
        let Some(value_span) =
            declaration_value_span(ctx.source, ident.span.end, decl.span.end, imp_start)
        else {
            return;
        };
        self.check_value(ident.name, value_span, ctx);
    }

    fn check_sass_variable_declaration<'a>(
        &self,
        decl: &'a SassVariableDeclaration<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if let Some(span) = sass_variable_value_span(ctx.source, decl) {
            let raw_name = ctx.slice(decl.name.span);
            let prop: Cow<'_, str> = if raw_name.starts_with('$') {
                Cow::Borrowed(raw_name)
            } else {
                Cow::Owned(format!("${raw_name}"))
            };
            self.check_value(&prop, span, ctx);
        }
    }
}

impl ValueKeywordCase {
    fn check_value(&self, prop: &str, value_span: Span, ctx: &mut LintContext<'_>) {
        if options_matches(&self.ignore_properties, prop) {
            return;
        }
        let value = ctx.slice(value_span);
        if value.contains('#') || !is_standard_syntax_value(value) {
            return;
        }
        let property = prop.to_ascii_lowercase();
        let mut depth = 0usize;
        let mut skipped_at = None;
        let mut fixed_in_decl = false;

        for token in tokenize_value(ctx.source, value_span) {
            match token.kind {
                ValueTokenKind::Function => {
                    depth += 1;
                    let name = token.raw.trim_end_matches('(');
                    if skipped_at.is_none()
                        && (in_set_ignore_case(IGNORED_FUNCTIONS, name)
                            || options_matches(&self.ignore_functions, name))
                    {
                        skipped_at = Some(depth);
                    }
                }
                ValueTokenKind::Other if token.raw == "(" => depth += 1,
                ValueTokenKind::CloseParen => {
                    if skipped_at == Some(depth) {
                        skipped_at = None;
                    }
                    depth = depth.saturating_sub(1);
                }
                ValueTokenKind::Ident if skipped_at.is_none() => {
                    let mut span = token.span;
                    if span.start > value_span.start {
                        let prev = ctx.source.as_bytes()[span.start as usize - 1];
                        if matches!(prev, b'$' | b'@') {
                            continue;
                        }
                        if prev == b'!' {
                            span.start -= 1;
                        }
                    }
                    let word = ctx.slice(span);
                    if matches!(word, "+" | "-" | "/" | "*" | "%")
                        || !is_standard_syntax_value(word)
                        || in_set_ignore_case(SYSTEM_COLORS_KEYWORDS, word)
                        || !is_keyword(&property, word)
                        || options_matches(&self.ignore_keywords, word)
                    {
                        continue;
                    }
                    let expected = match self.mode {
                        CaseMode::Lower if self.camel_case_svg_keywords => CAMEL_CASE_KEYWORDS
                            .iter()
                            .find(|keyword| keyword.eq_ignore_ascii_case(word))
                            .map_or_else(|| word.to_lowercase(), |keyword| (*keyword).to_owned()),
                        CaseMode::Lower => word.to_lowercase(),
                        CaseMode::Upper => word.to_uppercase(),
                    };
                    if word != expected {
                        let (line, _) = ctx.line_index.line_col(ctx.source, span.start);
                        if ctx.disables.is_suppressed(Self::NAME, line) {
                            continue;
                        }
                        let message = format!("Expected \"{word}\" to be \"{expected}\"");
                        if !fixed_in_decl {
                            fixed_in_decl = true;
                            let (edit_span, replacement) = minimal_edit(span, word, &expected);
                            ctx.report_with_fix(
                                NAME,
                                span,
                                message,
                                Fix::single(edit_span, replacement),
                            );
                        } else {
                            ctx.report(NAME, span, message);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::NAME;
    use crate::tester::{Tester, reject_message, reject_start};
    use serde_json::json;

    fn expected(actual: &str, expected: &str) -> String {
        format!("Expected \"{actual}\" to be \"{expected}\"")
    }

    #[test]
    fn lower() {
        let pass = [
            "a { line-height: 1; }",
            "a { color: #000; }",
            "a { color: #fff; }",
            "a { color: #FFF; }",
            "a { color: rgb(0, 255, 0); }",
            "a { font-size: 100%; }",
            "a { width: 10px; }",
            "a { display: block; }",
            "a:hover { display: block; }",
            "a:other { display: block; }",
            "a::before { display: block; }",
            "a::other { display: block; }",
            "a { display: block !import; }",
            "a { transition: -webkit-transform 2s; }",
            "a { background-position: top right, 1em 5vh; }",
            "a { background-image: linear-gradient(to right, white calc(100% - 50em), silver); }",
            "a { transform: rotate(90deg); }",
            "a { transform: ROTATE(90deg); }",
            "a { width: /* BLOCK */ 1em; }",
            "a::before { content: \"BLOCK\"}",
            "a::before { content: \"TeSt tEsT\"}",
            "a { content: url(http://www.example.com/test.png) ; }",
            "a { content: attr(value-string); }",
            "a { content: attr(vAlUe-StRiNg); }",
            "a { content: attr(VALUE-STRING); }",
            "a { content: counter(counter-name); }",
            "a { content: counter(cOuNtEr-NaMe); }",
            "a { content: counter(COUNTER-NAME); }",
            "a { content: counters(counter-name); }",
            "a { content: counters(cOuNtEr-NaMe); }",
            "a { content: counters(COUNTER-NAME); }",
            "a { content: '[' counter(counter-name) ']' ; }",
            "a { content: '[' counter(cOuNtEr-NaMe) ']'; }",
            "a { content: '[' counter(COUNTER-NAME) ']'; }",
            "a { font-size: $fsBLOCK; }",
            "a { font-size: @fsBLOCK; }",
            "a { font-size: var(--some-fs-BLOCK); }",
            "a { font-size: vAr(--some-fs-BLOCK); }",
            "a { font-size: VAR(--some-fs-BLOCK); }",
            "a { background-url: url(BLOCK); }",
            "a { background-url: uRl(BLOCK); }",
            "a { background-url: URL(BLOCK); }",
            "a { displayBLOCK: block; }",
            "aBLOCK { display: block; }",
            "#aBLOCK { display: block; }",
            ".aBLOCK { display: block; }",
            "input[type=BLOCK] { display: block; }",
            "a:hoverBLOCK { display: block; }",
            "a::beforeBLOCK { display: block; }",
            "a { display: super-block; }",
            "@media (min-width: 768px) { color: red; }",
            "@media screen { color: green; @media (min-width: 768px) { color: red; } }",
            "a { color: red; border: 5px solid currentcolor; }",
            "a { text-rendering: optimizespeed; }",
            "a { text-rendering: optimizelegibility; }",
            "a { text-rendering: geometricprecision; }",
            "a { animation: inherit; }",
            "a { animation: none; }",
            "a { animation: 3s ease-in 1s 2 reverse both paused animation-name; }",
            "a { animation: 3s ease-in 1s 2 reverse both paused aNiMaTiOn-NaMe; }",
            "a { animation: 3s ease-in 1s 2 reverse both paused ANIMATION-NAME; }",
            "a { animation-name: animation-name; }",
            "a { animation-name: aNiMaTiOn-NaMe; }",
            "a { animation-name: ANIMATION-NAME; }",
            "a { font: italic 2em font-family, sans-serif; }",
            "a { font: italic 2em fOnT-FaMiLy, sans-serif; }",
            "a { font: italic 2em FONT-FAMILY, sans-serif; }",
            "a { font-family: serif; }",
            "a { font-family: Gill Sans Extrabold, sans-serif; }",
            "a { counter-increment: counter-name; }",
            "a { counter-increment: cOuNtEr-NaMe; }",
            "a { counter-increment: COUNTER-NAME; }",
            "a { counter-reset: counter-name; }",
            "a { counter-reset: cOuNtEr-NaMe; }",
            "a { counter-reset: COUNTER-NAME; }",
            "a { grid-row: auto / auto; }",
            "a { grid-row: 5 SOOMEGRIDAREA span / 2 span; }",
            "a { grid-column: auto / auto; }",
            "a { grid-column: 5 SOOMEGRIDAREA span / 2 span; }",
            "a { grid-area: auto / auto; }",
            "a { grid-area: 5 SOOMEGRIDAREA span / 2 span; }",
            "a { grid-area: [linename1] 100px [linename2 linename3]; }",
            "a { list-style: inherit; }",
            "a { list-style: none; }",
            "a { list-style: square; }",
            "a { list-style: lower-roman url('../img/dino.png') outside; }",
            "a { list-style: custom-counter-style; }",
            "a { list-style: cUsToM-cOuNtEr-StYle; }",
            "a { list-style: CUSTOM-COUNTER-STYLE; }",
            "ol { list-style-type: upper-alpha; }",
            "ol { list-style-type: CUSTOM-COUNTER-STYLE; }",
            "a { color: InactiveCaptionText; }",
            "a { color: ThreeDShadow; }",
            "a { color: CanvasText; }",
            "a { color: -moz-NativeHyperlinkText; }",
            "a { grid-column-start: span camelCaseArea; }",
        ];

        let fail = [
            reject_start(
                "a { display: Block; }",
                "a { display: block; }",
                expected("Block", "block"),
                (1, 14),
            )
            .with_edit_info(0, (13, 14, "b")),
            reject_start(
                "a { display: Block /* comment */; }",
                "a { display: block /* comment */; }",
                expected("Block", "block"),
                (1, 14),
            )
            .with_edit_info(0, (13, 14, "b")),
            reject_start(
                "a { display: bLoCk; }",
                "a { display: block; }",
                expected("bLoCk", "block"),
                (1, 14),
            )
            .with_edit_info(0, (14, 17, "loc")),
            reject_start(
                "a { display: BLOCK; }",
                "a { display: block; }",
                expected("BLOCK", "block"),
                (1, 14),
            )
            .with_edit_info(0, (13, 18, "block")),
            reject_start(
                "a:hover { display: Block; }",
                "a:hover { display: block; }",
                expected("Block", "block"),
                (1, 20),
            )
            .with_edit_info(0, (19, 20, "b")),
            reject_start(
                "a:other { display: Block; }",
                "a:other { display: block; }",
                expected("Block", "block"),
                (1, 20),
            )
            .with_edit_info(0, (19, 20, "b")),
            reject_start(
                "a::before { display: Block; }",
                "a::before { display: block; }",
                expected("Block", "block"),
                (1, 22),
            )
            .with_edit_info(0, (21, 22, "b")),
            reject_start(
                "a::other { display: Block; }",
                "a::other { display: block; }",
                expected("Block", "block"),
                (1, 21),
            )
            .with_edit_info(0, (20, 21, "b")),
            reject_start(
                "a { display: block !Import; }",
                "a { display: block !import; }",
                expected("!Import", "!import"),
                (1, 20),
            )
            .with_edit_info(0, (20, 21, "i")),
            reject_start(
                "a { display: block !iMpOrT; }",
                "a { display: block !import; }",
                expected("!iMpOrT", "!import"),
                (1, 20),
            )
            .with_edit_info(0, (21, 26, "mport")),
            reject_start(
                "a { display: block !IMPORT; }",
                "a { display: block !import; }",
                expected("!IMPORT", "!import"),
                (1, 20),
            )
            .with_edit_info(0, (20, 26, "import")),
            reject_start(
                "a { background-position: Top right, 1em 5vh; }",
                "a { background-position: top right, 1em 5vh; }",
                expected("Top", "top"),
                (1, 26),
            )
            .with_edit_info(0, (25, 26, "t")),
            reject_start(
                "a { background-position: top Right, 1em 5vh; }",
                "a { background-position: top right, 1em 5vh; }",
                expected("Right", "right"),
                (1, 30),
            )
            .with_edit_info(0, (29, 30, "r")),
            reject_start(
                "a { transition: -Webkit-transform 2s; }",
                "a { transition: -webkit-transform 2s; }",
                expected("-Webkit-transform", "-webkit-transform"),
                (1, 17),
            )
            .with_edit_info(0, (17, 18, "w")),
            reject_start(
                "a { transition: -webkit-Transform 2s; }",
                "a { transition: -webkit-transform 2s; }",
                expected("-webkit-Transform", "-webkit-transform"),
                (1, 17),
            )
            .with_edit_info(0, (24, 25, "t")),
            reject_start(
                "a { background-image: linear-gradient(To right, white calc(100% - 50em), silver); }",
                "a { background-image: linear-gradient(to right, white calc(100% - 50em), silver); }",
                expected("To", "to"),
                (1, 39),
            )
            .with_edit_info(0, (38, 39, "t")),
            reject_start(
                "a { background-image: linear-gradient(to Right, white calc(100% - 50em), silver); }",
                "a { background-image: linear-gradient(to right, white calc(100% - 50em), silver); }",
                expected("Right", "right"),
                (1, 42),
            )
            .with_edit_info(0, (41, 42, "r")),
            reject_start(
                "a { background-image: linear-gradient(to right, white calc(100% - 50em), Silver); }",
                "a { background-image: linear-gradient(to right, white calc(100% - 50em), silver); }",
                expected("Silver", "silver"),
                (1, 74),
            )
            .with_edit_info(0, (73, 74, "s")),
            reject_start(
                "a { display: Super-block; }",
                "a { display: super-block; }",
                expected("Super-block", "super-block"),
                (1, 14),
            )
            .with_edit_info(0, (13, 14, "s")),
            reject_start(
                "@media (min-width: 768px) { color: Red; }",
                "@media (min-width: 768px) { color: red; }",
                expected("Red", "red"),
                (1, 36),
            )
            .with_edit_info(0, (35, 36, "r")),
            reject_start(
                "@media screen { color: green; @media (min-width: 768px) { color: Red; } }",
                "@media screen { color: green; @media (min-width: 768px) { color: red; } }",
                expected("Red", "red"),
                (1, 66),
            )
            .with_edit_info(0, (65, 66, "r")),
            reject_start(
                "a { text-rendering: OptimizeSpeed; }",
                "a { text-rendering: optimizespeed; }",
                expected("OptimizeSpeed", "optimizespeed"),
                (1, 21),
            )
            .with_edit_info(0, (20, 29, "optimizes")),
            reject_start(
                "a { animation: INHERIT; }",
                "a { animation: inherit; }",
                expected("INHERIT", "inherit"),
                (1, 16),
            )
            .with_edit_info(0, (15, 22, "inherit")),
            reject_start(
                "a { animation: NONE; }",
                "a { animation: none; }",
                expected("NONE", "none"),
                (1, 16),
            )
            .with_edit_info(0, (15, 19, "none")),
            reject_start(
                "a { animation: 3s LINEAR 1s animation-name; }",
                "a { animation: 3s linear 1s animation-name; }",
                expected("LINEAR", "linear"),
                (1, 19),
            )
            .with_edit_info(0, (18, 24, "linear")),
            reject_start(
                "a { animation: 3s LINEAR 1s aNiMaTiOn-NaMe; }",
                "a { animation: 3s linear 1s aNiMaTiOn-NaMe; }",
                expected("LINEAR", "linear"),
                (1, 19),
            )
            .with_edit_info(0, (18, 24, "linear")),
            reject_start(
                "a { animation: 3s LINEAR 1s ANIMATION-NAME; }",
                "a { animation: 3s linear 1s ANIMATION-NAME; }",
                expected("LINEAR", "linear"),
                (1, 19),
            )
            .with_edit_info(0, (18, 24, "linear")),
            reject_start(
                "a { animation-name: INHERIT; }",
                "a { animation-name: inherit; }",
                expected("INHERIT", "inherit"),
                (1, 21),
            )
            .with_edit_info(0, (20, 27, "inherit")),
            reject_start(
                "a { font: ITALIC 2em font-family, sans-serif; }",
                "a { font: italic 2em font-family, sans-serif; }",
                expected("ITALIC", "italic"),
                (1, 11),
            )
            .with_edit_info(0, (10, 16, "italic")),
            reject_start(
                "a { font: ITALIC 2em fOnT-FaMiLy, sans-serif; }",
                "a { font: italic 2em fOnT-FaMiLy, sans-serif; }",
                expected("ITALIC", "italic"),
                (1, 11),
            )
            .with_edit_info(0, (10, 16, "italic")),
            reject_start(
                "a { font: ITALIC 2em FONT-FAMILY, sans-serif; }",
                "a { font: italic 2em FONT-FAMILY, sans-serif; }",
                expected("ITALIC", "italic"),
                (1, 11),
            )
            .with_edit_info(0, (10, 16, "italic")),
            reject_start(
                "a { font: italic 2em FONT-FAMILY, SANS-SERIF; }",
                "a { font: italic 2em FONT-FAMILY, sans-serif; }",
                expected("SANS-SERIF", "sans-serif"),
                (1, 35),
            )
            .with_edit_info(0, (34, 44, "sans-serif")),
            reject_start(
                "a { font-family: MONOSPACE; }",
                "a { font-family: monospace; }",
                expected("MONOSPACE", "monospace"),
                (1, 18),
            )
            .with_edit_info(0, (17, 26, "monospace")),
            reject_start(
                "a { counter-increment: INHERIT; }",
                "a { counter-increment: inherit; }",
                expected("INHERIT", "inherit"),
                (1, 24),
            )
            .with_edit_info(0, (23, 30, "inherit")),
            reject_start(
                "a { counter-reset: INHERIT; }",
                "a { counter-reset: inherit; }",
                expected("INHERIT", "inherit"),
                (1, 20),
            )
            .with_edit_info(0, (19, 26, "inherit")),
            reject_start(
                "a { grid-row: AUTO / auto; }",
                "a { grid-row: auto / auto; }",
                expected("AUTO", "auto"),
                (1, 15),
            )
            .with_edit_info(0, (14, 18, "auto")),
            reject_start(
                "a { grid-row: SPAN SOMEGRIDAREA;; }",
                "a { grid-row: span SOMEGRIDAREA;; }",
                expected("SPAN", "span"),
                (1, 15),
            )
            .with_edit_info(0, (14, 18, "span")),
            reject_start(
                "a { grid-column: AUTO / auto; }",
                "a { grid-column: auto / auto; }",
                expected("AUTO", "auto"),
                (1, 18),
            )
            .with_edit_info(0, (17, 21, "auto")),
            reject_start(
                "a { grid-column: SPAN SOMEGRIDAREA;; }",
                "a { grid-column: span SOMEGRIDAREA;; }",
                expected("SPAN", "span"),
                (1, 18),
            )
            .with_edit_info(0, (17, 21, "span")),
            reject_start(
                "a { grid-area: AUTO / auto; }",
                "a { grid-area: auto / auto; }",
                expected("AUTO", "auto"),
                (1, 16),
            )
            .with_edit_info(0, (15, 19, "auto")),
            reject_start(
                "a { grid-area: SPAN SOMEGRIDAREA;; }",
                "a { grid-area: span SOMEGRIDAREA;; }",
                expected("SPAN", "span"),
                (1, 16),
            )
            .with_edit_info(0, (15, 19, "span")),
            reject_start(
                "a { list-style: INHERIT; }",
                "a { list-style: inherit; }",
                expected("INHERIT", "inherit"),
                (1, 17),
            )
            .with_edit_info(0, (16, 23, "inherit")),
            reject_start(
                "a { list-style: NONE; }",
                "a { list-style: none; }",
                expected("NONE", "none"),
                (1, 17),
            )
            .with_edit_info(0, (16, 20, "none")),
            reject_start(
                "a { list-style: SQUARE; }",
                "a { list-style: square; }",
                expected("SQUARE", "square"),
                (1, 17),
            )
            .with_edit_info(0, (16, 22, "square")),
            reject_start(
                "a { list-style: custom-counter-style url('../img/dino.png') OUTSIDE; }",
                "a { list-style: custom-counter-style url('../img/dino.png') outside; }",
                expected("OUTSIDE", "outside"),
                (1, 61),
            )
            .with_edit_info(0, (60, 67, "outside")),
            reject_start(
                "a { list-style: cUsToM-cOuNtEr-StYlE url('../img/dino.png') OUTSIDE; }",
                "a { list-style: cUsToM-cOuNtEr-StYlE url('../img/dino.png') outside; }",
                expected("OUTSIDE", "outside"),
                (1, 61),
            )
            .with_edit_info(0, (60, 67, "outside")),
            reject_start(
                "a { list-style: CUSTOM-COUNTER-STYLE url('../img/dino.png') OUTSIDE; }",
                "a { list-style: CUSTOM-COUNTER-STYLE url('../img/dino.png') outside; }",
                expected("OUTSIDE", "outside"),
                (1, 61),
            )
            .with_edit_info(0, (60, 67, "outside")),
            reject_start(
                "a { list-style: LOWER-ROMAN url('../img/dino.png') outside; }",
                "a { list-style: lower-roman url('../img/dino.png') outside; }",
                expected("LOWER-ROMAN", "lower-roman"),
                (1, 17),
            )
            .with_edit_info(0, (16, 27, "lower-roman")),
            reject_start(
                "ol { list-style-type: UPPER-ALPHA; }",
                "ol { list-style-type: upper-alpha; }",
                expected("UPPER-ALPHA", "upper-alpha"),
                (1, 23),
            )
            .with_edit_info(0, (22, 33, "upper-alpha")),
            reject_start(
                "ol { list-style-type: SOMALI; }",
                "ol { list-style-type: somali; }",
                expected("SOMALI", "somali"),
                (1, 23),
            )
            .with_edit_info(0, (22, 28, "somali")),
            reject_start(
                "a { grid-column-start: sPan camelCaseArea; }",
                "a { grid-column-start: span camelCaseArea; }",
                expected("sPan", "span"),
                (1, 24),
            )
            .with_edit_info(0, (24, 25, "p")),
            reject_start(
                "a { GRID-COLUMN-START: SPAN camelCaseArea; }",
                "a { GRID-COLUMN-START: span camelCaseArea; }",
                expected("SPAN", "span"),
                (1, 24),
            )
            .with_edit_info(0, (23, 27, "span")),
        ];

        Tester::new(NAME, json!("lower"), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn lower_scss() {
        let pass = [
            "a { width: 1em; \n// display: BLOCK\n }",
            "$list: (\n key: \"vAluE\", // single quote comment\n );",
            "a { $display: block; }",
            "a { margin: 10PX + 10px; }",
            "a { margin: $margin; }",
            "a { margin: $mArGiN; }",
            "a { margin: $MARGIN; }",
            "a { margin: $marginValue; }",
            "a { margin: -$marginValue; }",
            "a { margin: 10+$marginValue; }",
            "a { margin: 10 - $marginValue; }",
            "a { margin: 10 -$marginValue; }",
            "a { margin: 10 *$marginValue; }",
            "a { margin: 10 /$marginValue; }",
            "a { margin: $margin + 10px; }",
            "a { margin: $mArGiN + 10px; }",
            "a { margin: $MARGIN + 10px; }",
            "a { color: some-function(10px); }",
            "a { color: Some-function(10px); }",
            "a { color: some-Function(10px); }",
            "p { font: #{$Font-size}/#{$line-height}; }",
            "p { font: #{$font-Size}/#{$line-height}; }",
            "p { font: #{$font-size}/#{$Line-height}; }",
            "p { font: #{$font-size}/#{$line-Height}; }",
            "a { background-color: spin(lighten($Base, 25%), 8); }",
            "a { background-color: spin(Lighten($base, 25%), 8); }",
            "a { background-color: Spin(lighten($base, 25%), 8); }",
            ".content { .link { display: block; } }",
            ".a { &-link { display: block } }",
            "$map: (display-first: block, display-second: inline);",
            "a { background-#{$variable}: property#{$variable}; }",
            "a { background-#{$variable}: PROPERTY#{$variable}; }",
        ];

        let fail = [
            reject_start(
                "a { $display: Block; }",
                "a { $display: block; }",
                expected("Block", "block"),
                (1, 15),
            )
            .with_edit_info(0, (14, 15, "b")),
            reject_start(
                "a { $display: bLoCk; }",
                "a { $display: block; }",
                expected("bLoCk", "block"),
                (1, 15),
            )
            .with_edit_info(0, (15, 18, "loc")),
            reject_start(
                "a { $display: BLOCK; }",
                "a { $display: block; }",
                expected("BLOCK", "block"),
                (1, 15),
            )
            .with_edit_info(0, (14, 19, "block")),
            reject_start(
                "a { font: (italic Bold 10px/8PX) }",
                "a { font: (italic bold 10px/8PX) }",
                expected("Bold", "bold"),
                (1, 19),
            )
            .with_edit_info(0, (18, 19, "b")),
            reject_start(
                ".content { .link { display: Block; } }",
                ".content { .link { display: block; } }",
                expected("Block", "block"),
                (1, 29),
            )
            .with_edit_info(0, (28, 29, "b")),
            reject_start(
                ".a { &-link { display: Block } }",
                ".a { &-link { display: block } }",
                expected("Block", "block"),
                (1, 24),
            )
            .with_edit_info(0, (23, 24, "b")),
            reject_start(
                "$map: (Display-first: block, display-second: inline);",
                "$map: (display-first: block, display-second: inline);",
                expected("Display-first", "display-first"),
                (1, 8),
            )
            .with_edit_info(0, (7, 8, "d")),
            reject_start(
                "$map: (display-first: Block, display-second: inline);",
                "$map: (display-first: block, display-second: inline);",
                expected("Block", "block"),
                (1, 23),
            )
            .with_edit_info(0, (22, 23, "b")),
            reject_start(
                "$map: (display-first: block, display-second: Inline);",
                "$map: (display-first: block, display-second: inline);",
                expected("Inline", "inline"),
                (1, 46),
            )
            .with_edit_info(0, (45, 46, "i")),
        ];

        Tester::new(NAME, json!("lower"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn lower_less() {
        let pass = [
            "a { width: 1em; \n// display: BLOCK\n }",
            "a { @display: block; }",
            "a { margin: 10PX + 10px; }",
            "a { margin: @margin; }",
            "a { margin: @mArGiN; }",
            "a { margin: @MARGIN; }",
            "a { margin: @margin + 10px; }",
            "a { margin: @mArGiN + 10px; }",
            "a { margin: @MARGIN + 10px; }",
            "a { margin: @marginValue; }",
            "a { margin: -@marginValue; }",
            "a { margin: 10+@marginValue; }",
            "a { margin: 10 - @marginValue; }",
            "a { margin: 10 -@marginValue; }",
            "a { margin: 10 *@marginValue; }",
            "a { margin: 10 /@marginValue; }",
            ".bordered { border-bottom: solid 2px black; }",
            "#header { .navigation { display: block; } }",
            "a { color: some-function(10px); }",
            "a { color: Some-function(10px); }",
            "a { color: some-Function(10px); }",
            "a { background-color: spin(lighten(@Base, 25%), 8); }",
            "a { background-color: spin(lighten(@Base, 25%), 8); }",
            "a { background-color: Spin(Lighten(@Base, 25%), 8); }",
            "@detached-ruleset: { background: red; };",
            ".a { &-link { background: red; } };",
        ];

        let fail = [
            reject_start(
                ".bordered { border-bottom: Solid 2px black; }",
                ".bordered { border-bottom: solid 2px black; }",
                expected("Solid", "solid"),
                (1, 28),
            )
            .with_edit_info(0, (27, 28, "s")),
            reject_start(
                ".bordered { border-bottom: solid 2px Black; }",
                ".bordered { border-bottom: solid 2px black; }",
                expected("Black", "black"),
                (1, 38),
            )
            .with_edit_info(0, (37, 38, "b")),
            reject_start(
                "#header { .navigation { display: Block; } }",
                "#header { .navigation { display: block; } }",
                expected("Block", "block"),
                (1, 34),
            )
            .with_edit_info(0, (33, 34, "b")),
            reject_start(
                "@detached-ruleset: { background: Red; };",
                "@detached-ruleset: { background: red; };",
                expected("Red", "red"),
                (1, 34),
            )
            .with_edit_info(0, (33, 34, "r")),
            reject_start(
                ".a { &-link { background: Red; } };",
                ".a { &-link { background: red; } };",
                expected("Red", "red"),
                (1, 27),
            )
            .with_edit_info(0, (26, 27, "r")),
        ];

        Tester::new(NAME, json!("lower"), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn upper() {
        let pass = [
            "a { line-height: 1; }",
            "a { color: #000; }",
            "a { color: #fff; }",
            "a { color: #FFF; }",
            "a { color: rgb(0, 255, 0); }",
            "a { font-size: 100%; }",
            "a { width: 10px; }",
            "a { display: BLOCK; }",
            "a:hover { display: BLOCK; }",
            "a:other { display: BLOCK; }",
            "a::before { display: BLOCK; }",
            "a::other { display: BLOCK; }",
            "a { display: BLOCK !IMPORT; }",
            "a { transition: -WEBKIT-TRANSFORM 2s; }",
            "a { background-position: TOP RIGHT, 1em 5vh; }",
            "a { background-image: linear-gradient(TO RIGHT, WHITE calc(100% - 50em), SILVER); }",
            "a { transform: rotate(90deg); }",
            "a { transform: ROTATE(90deg); }",
            "a { width: /* block */ 1em; }",
            "a::before { content: \"block\"}",
            "a::before { content: \"TeSt tEsT\"}",
            "a { content: url(http://www.example.com/test.png) ; }",
            "a { content: attr(value-string); }",
            "a { content: attr(vAlUe-StRiNg); }",
            "a { content: attr(VALUE-STRING); }",
            "a { content: counter(counter-name); }",
            "a { content: counter(cOuNtEr-NaMe); }",
            "a { content: counter(COUNTER-NAME); }",
            "a { content: counters(counter-name); }",
            "a { content: counters(cOuNtEr-NaMe); }",
            "a { content: counters(COUNTER-NAME); }",
            "a { content: '[' counter(counter-name) ']' ; }",
            "a { content: '[' counter(cOuNtEr-NaMe) ']'; }",
            "a { content: '[' counter(COUNTER-NAME) ']'; }",
            "a { font-size: $fsblock; }",
            "a { font-size: @fsblock; }",
            "a { font-size: var(--some-fs-block); }",
            "a { font-size: vAr(--some-fs-block); }",
            "a { font-size: VAR(--some-fs-block); }",
            "a { background-url: url(block); }",
            "a { background-url: uRl(block); }",
            "a { background-url: URL(block); }",
            "a { displayblock: BLOCK; }",
            "ablock { display: BLOCK; }",
            "#ablock { display: BLOCK; }",
            ".ablock { display: BLOCK; }",
            "input[type=block] { display: BLOCK; }",
            "a:hoverblock { display: BLOCK; }",
            "a::beforeblock { display: BLOCK; }",
            "a { display: SUPER-BLOCK; }",
            "@media (min-width: 768px) { color: RED; }",
            "@media screen { color: GREEN; @media (min-width: 768px) { color: RED; } }",
            "a { color: RED; border: 5px SOLID CURRENTCOLOR; }",
            "a { text-rendering: OPTIMIZESPEED; }",
            "a { text-rendering: OPTIMIZELEGIBILITY; }",
            "a { text-rendering: GEOMETRICPRECISION; }",
            "a { animation: NONE; }",
            "a { animation: 3s EASE-IN 1s 2 REVERSE BOTH PAUSED animation-name; }",
            "a { animation: 3s EASE-IN 1s 2 REVERSE BOTH PAUSED aNiMaTiOn-NaMe; }",
            "a { animation: 3s EASE-IN 1s 2 REVERSE BOTH PAUSED ANIMATION-NAME; }",
            "a { animation-name: animation-name; }",
            "a { animation-name: aNiMaTiOn-NaMe; }",
            "a { animation-name: ANIMATION-NAME; }",
            "a { font: ITALIC 2em font-family, SANS-SERIF; }",
            "a { font: ITALIC 2em fOnT-FaMiLy, SANS-SERIF; }",
            "a { font: ITALIC 2em FONT-FAMILY, SANS-SERIF; }",
            "a { font-family: SERIF; }",
            "a { font-family: Gill Sans Extrabold, SANS-SERIF; }",
            "a { counter-increment: counter-name; }",
            "a { counter-increment: cOuNtEr-NaMe; }",
            "a { counter-increment: COUNTER-NAME; }",
            "a { counter-reset: counter-name; }",
            "a { counter-reset: cOuNtEr-NaMe; }",
            "a { counter-reset: COUNTER-NAME; }",
            "a { grid-row: AUTO / AUTO; }",
            "a { grid-row: 5 somegridarea SPAN / 2 SPAN; }",
            "a { grid-column: AUTO / AUTO; }",
            "a { grid-column: 5 somegridarea SPAN / 2 SPAN; }",
            "a { grid-area: AUTO / AUTO; }",
            "a { grid-area: 5 somegridarea SPAN / 2 SPAN; }",
            "a { grid-area: [linename1] 100px [linename2 linename3]; }",
            "a { list-style: INHERIT; }",
            "a { list-style: NONE; }",
            "a { list-style: SQUARE; }",
            "a { list-style: LOWER-ROMAN url('../img/dino.png') OUTSIDE; }",
            "a { list-style: custom-counter-style; }",
            "a { list-style: cUsToM-cOuNtEr-StYle; }",
            "a { list-style: CUSTOM-COUNTER-STYLE; }",
            "ol { list-style-type: UPPER-ALPHA; }",
            "ol { list-style-type: custom-counter-style; }",
            "a { color: InactiveCaptionText; }",
            "a { color: ThreeDShadow; }",
            "a { color: CanvasText; }",
            "a { GRID-COLUMN-START: SPAN camelCaseArea; }",
        ];

        let fail = [
            reject_start(
                "a { display: Block; }",
                "a { display: BLOCK; }",
                expected("Block", "BLOCK"),
                (1, 14),
            )
            .with_edit_info(0, (14, 18, "LOCK")),
            reject_start(
                "a { display: bLoCk; }",
                "a { display: BLOCK; }",
                expected("bLoCk", "BLOCK"),
                (1, 14),
            )
            .with_edit_info(0, (13, 18, "BLOCK")),
            reject_start(
                "a { display: block; }",
                "a { display: BLOCK; }",
                expected("block", "BLOCK"),
                (1, 14),
            )
            .with_edit_info(0, (13, 18, "BLOCK")),
            reject_start(
                "a:hover { display: Block; }",
                "a:hover { display: BLOCK; }",
                expected("Block", "BLOCK"),
                (1, 20),
            )
            .with_edit_info(0, (20, 24, "LOCK")),
            reject_start(
                "a:other { display: Block; }",
                "a:other { display: BLOCK; }",
                expected("Block", "BLOCK"),
                (1, 20),
            )
            .with_edit_info(0, (20, 24, "LOCK")),
            reject_start(
                "a::before { display: Block; }",
                "a::before { display: BLOCK; }",
                expected("Block", "BLOCK"),
                (1, 22),
            )
            .with_edit_info(0, (22, 26, "LOCK")),
            reject_start(
                "a::other { display: Block; }",
                "a::other { display: BLOCK; }",
                expected("Block", "BLOCK"),
                (1, 21),
            )
            .with_edit_info(0, (21, 25, "LOCK")),
            reject_start(
                "a { display: BLOCK !Import; }",
                "a { display: BLOCK !IMPORT; }",
                expected("!Import", "!IMPORT"),
                (1, 20),
            )
            .with_edit_info(0, (21, 26, "MPORT")),
            reject_start(
                "a { display: BLOCK !iMpOrT; }",
                "a { display: BLOCK !IMPORT; }",
                expected("!iMpOrT", "!IMPORT"),
                (1, 20),
            )
            .with_edit_info(0, (20, 25, "IMPOR")),
            reject_start(
                "a { display: BLOCK !import; }",
                "a { display: BLOCK !IMPORT; }",
                expected("!import", "!IMPORT"),
                (1, 20),
            )
            .with_edit_info(0, (20, 26, "IMPORT")),
            reject_start(
                "a { background-position: Top RIGHT, 1em 5vh; }",
                "a { background-position: TOP RIGHT, 1em 5vh; }",
                expected("Top", "TOP"),
                (1, 26),
            )
            .with_edit_info(0, (26, 28, "OP")),
            reject_start(
                "a { background-position: TOP Right, 1em 5vh; }",
                "a { background-position: TOP RIGHT, 1em 5vh; }",
                expected("Right", "RIGHT"),
                (1, 30),
            )
            .with_edit_info(0, (30, 34, "IGHT")),
            reject_start(
                "a { transition: -Webkit-transform 2s; }",
                "a { transition: -WEBKIT-TRANSFORM 2s; }",
                expected("-Webkit-transform", "-WEBKIT-TRANSFORM"),
                (1, 17),
            )
            .with_edit_info(0, (18, 33, "EBKIT-TRANSFORM")),
            reject_start(
                "a { transition: -webkit-Transform 2s; }",
                "a { transition: -WEBKIT-TRANSFORM 2s; }",
                expected("-webkit-Transform", "-WEBKIT-TRANSFORM"),
                (1, 17),
            )
            .with_edit_info(0, (17, 33, "WEBKIT-TRANSFORM")),
            reject_start(
                "a { background-image: linear-gradient(To RIGHT, WHITE calc(100% - 50em), SILVER); }",
                "a { background-image: linear-gradient(TO RIGHT, WHITE calc(100% - 50em), SILVER); }",
                expected("To", "TO"),
                (1, 39),
            )
            .with_edit_info(0, (39, 40, "O")),
            reject_start(
                "a { background-image: linear-gradient(TO Right, WHITE calc(100% - 50em), SILVER); }",
                "a { background-image: linear-gradient(TO RIGHT, WHITE calc(100% - 50em), SILVER); }",
                expected("Right", "RIGHT"),
                (1, 42),
            )
            .with_edit_info(0, (42, 46, "IGHT")),
            reject_start(
                "a { background-image: linear-gradient(TO RIGHT, WHITE calc(100% - 50em), Silver); }",
                "a { background-image: linear-gradient(TO RIGHT, WHITE calc(100% - 50em), SILVER); }",
                expected("Silver", "SILVER"),
                (1, 74),
            )
            .with_edit_info(0, (74, 79, "ILVER")),
            reject_start(
                "a { display: Super-block; }",
                "a { display: SUPER-BLOCK; }",
                expected("Super-block", "SUPER-BLOCK"),
                (1, 14),
            )
            .with_edit_info(0, (14, 24, "UPER-BLOCK")),
            reject_start(
                "@media (min-width: 768px) { color: Red; }",
                "@media (min-width: 768px) { color: RED; }",
                expected("Red", "RED"),
                (1, 36),
            )
            .with_edit_info(0, (36, 38, "ED")),
            reject_start(
                "@media screen { color: GREEN; @media (min-width: 768px) { color: Red; } }",
                "@media screen { color: GREEN; @media (min-width: 768px) { color: RED; } }",
                expected("Red", "RED"),
                (1, 66),
            )
            .with_edit_info(0, (66, 68, "ED")),
            reject_start(
                "a { text-rendering: optimizeSpeed; }",
                "a { text-rendering: OPTIMIZESPEED; }",
                expected("optimizeSpeed", "OPTIMIZESPEED"),
                (1, 21),
            )
            .with_edit_info(0, (20, 33, "OPTIMIZESPEED")),
            reject_start(
                "a { animation: none; }",
                "a { animation: NONE; }",
                expected("none", "NONE"),
                (1, 16),
            )
            .with_edit_info(0, (15, 19, "NONE")),
            reject_start(
                "a { animation: 3s linear 1s animation-name; }",
                "a { animation: 3s LINEAR 1s animation-name; }",
                expected("linear", "LINEAR"),
                (1, 19),
            )
            .with_edit_info(0, (18, 24, "LINEAR")),
            reject_start(
                "a { animation: 3s linear 1s aNiMaTiOn-NaMe; }",
                "a { animation: 3s LINEAR 1s aNiMaTiOn-NaMe; }",
                expected("linear", "LINEAR"),
                (1, 19),
            )
            .with_edit_info(0, (18, 24, "LINEAR")),
            reject_start(
                "a { animation: 3s linear 1s ANIMATION-NAME; }",
                "a { animation: 3s LINEAR 1s ANIMATION-NAME; }",
                expected("linear", "LINEAR"),
                (1, 19),
            )
            .with_edit_info(0, (18, 24, "LINEAR")),
            reject_start(
                "a { animation-name: inherit; }",
                "a { animation-name: INHERIT; }",
                expected("inherit", "INHERIT"),
                (1, 21),
            )
            .with_edit_info(0, (20, 27, "INHERIT")),
            reject_start(
                "a { font: italic 2em font-family, SANS-SERIF; }",
                "a { font: ITALIC 2em font-family, SANS-SERIF; }",
                expected("italic", "ITALIC"),
                (1, 11),
            )
            .with_edit_info(0, (10, 16, "ITALIC")),
            reject_start(
                "a { font: italic 2em fOnT-fAmIlY, SANS-SERIF; }",
                "a { font: ITALIC 2em fOnT-fAmIlY, SANS-SERIF; }",
                expected("italic", "ITALIC"),
                (1, 11),
            )
            .with_edit_info(0, (10, 16, "ITALIC")),
            reject_start(
                "a { font: italic 2em FONT-FAMILY, SANS-SERIF; }",
                "a { font: ITALIC 2em FONT-FAMILY, SANS-SERIF; }",
                expected("italic", "ITALIC"),
                (1, 11),
            )
            .with_edit_info(0, (10, 16, "ITALIC")),
            reject_start(
                "a { font: ITALIC 2em font-family, sans-serif; }",
                "a { font: ITALIC 2em font-family, SANS-SERIF; }",
                expected("sans-serif", "SANS-SERIF"),
                (1, 35),
            )
            .with_edit_info(0, (34, 44, "SANS-SERIF")),
            reject_start(
                "a { font-family: monospace; }",
                "a { font-family: MONOSPACE; }",
                expected("monospace", "MONOSPACE"),
                (1, 18),
            )
            .with_edit_info(0, (17, 26, "MONOSPACE")),
            reject_start(
                "a { counter-increment: inherit; }",
                "a { counter-increment: INHERIT; }",
                expected("inherit", "INHERIT"),
                (1, 24),
            )
            .with_edit_info(0, (23, 30, "INHERIT")),
            reject_start(
                "a { counter-reset: inherit; }",
                "a { counter-reset: INHERIT; }",
                expected("inherit", "INHERIT"),
                (1, 20),
            )
            .with_edit_info(0, (19, 26, "INHERIT")),
            reject_start(
                "a { grid-row: auto / AUTO; }",
                "a { grid-row: AUTO / AUTO; }",
                expected("auto", "AUTO"),
                (1, 15),
            )
            .with_edit_info(0, (14, 18, "AUTO")),
            reject_start(
                "a { grid-row: span somegridarea; }",
                "a { grid-row: SPAN somegridarea; }",
                expected("span", "SPAN"),
                (1, 15),
            )
            .with_edit_info(0, (14, 18, "SPAN")),
            reject_start(
                "a { grid-column: auto / AUTO; }",
                "a { grid-column: AUTO / AUTO; }",
                expected("auto", "AUTO"),
                (1, 18),
            )
            .with_edit_info(0, (17, 21, "AUTO")),
            reject_start(
                "a { grid-column: span somegridarea; }",
                "a { grid-column: SPAN somegridarea; }",
                expected("span", "SPAN"),
                (1, 18),
            )
            .with_edit_info(0, (17, 21, "SPAN")),
            reject_start(
                "a { grid-area: auto / AUTO; }",
                "a { grid-area: AUTO / AUTO; }",
                expected("auto", "AUTO"),
                (1, 16),
            )
            .with_edit_info(0, (15, 19, "AUTO")),
            reject_start(
                "a { grid-area: span somegridarea; }",
                "a { grid-area: SPAN somegridarea; }",
                expected("span", "SPAN"),
                (1, 16),
            )
            .with_edit_info(0, (15, 19, "SPAN")),
            reject_start(
                "a { list-style: inherit; }",
                "a { list-style: INHERIT; }",
                expected("inherit", "INHERIT"),
                (1, 17),
            )
            .with_edit_info(0, (16, 23, "INHERIT")),
            reject_start(
                "a { list-style: none; }",
                "a { list-style: NONE; }",
                expected("none", "NONE"),
                (1, 17),
            )
            .with_edit_info(0, (16, 20, "NONE")),
            reject_start(
                "a { list-style: square; }",
                "a { list-style: SQUARE; }",
                expected("square", "SQUARE"),
                (1, 17),
            )
            .with_edit_info(0, (16, 22, "SQUARE")),
            reject_start(
                "a { list-style: custom-counter-style url('../img/dino.png') outside; }",
                "a { list-style: custom-counter-style url('../img/dino.png') OUTSIDE; }",
                expected("outside", "OUTSIDE"),
                (1, 61),
            )
            .with_edit_info(0, (60, 67, "OUTSIDE")),
            reject_start(
                "a { list-style: cUsToM-cOuNtEr-StYlE url('../img/dino.png') outside; }",
                "a { list-style: cUsToM-cOuNtEr-StYlE url('../img/dino.png') OUTSIDE; }",
                expected("outside", "OUTSIDE"),
                (1, 61),
            )
            .with_edit_info(0, (60, 67, "OUTSIDE")),
            reject_start(
                "a { list-style: CUSTOM-COUNTER-STYLE url('../img/dino.png') outside; }",
                "a { list-style: CUSTOM-COUNTER-STYLE url('../img/dino.png') OUTSIDE; }",
                expected("outside", "OUTSIDE"),
                (1, 61),
            )
            .with_edit_info(0, (60, 67, "OUTSIDE")),
            reject_start(
                "a { list-style: lower-roman url('../img/dino.png') OUTSIDE; }",
                "a { list-style: LOWER-ROMAN url('../img/dino.png') OUTSIDE; }",
                expected("lower-roman", "LOWER-ROMAN"),
                (1, 17),
            )
            .with_edit_info(0, (16, 27, "LOWER-ROMAN")),
            reject_start(
                "a { list-style: LOWER-ROMAN url('../img/dino.png') outside; }",
                "a { list-style: LOWER-ROMAN url('../img/dino.png') OUTSIDE; }",
                expected("outside", "OUTSIDE"),
                (1, 52),
            )
            .with_edit_info(0, (51, 58, "OUTSIDE")),
            reject_start(
                "ol { list-style-type: upper-alpha; }",
                "ol { list-style-type: UPPER-ALPHA; }",
                expected("upper-alpha", "UPPER-ALPHA"),
                (1, 23),
            )
            .with_edit_info(0, (22, 33, "UPPER-ALPHA")),
        ];

        Tester::new(NAME, json!("upper"), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn upper_scss() {
        let pass = [
            "a { width: 1em; \n// display: block\n }",
            "a { $display: BLOCK; }",
            "a { margin: 10PX + 10px; }",
            "a { margin: $margin; }",
            "a { margin: $mArGiN; }",
            "a { margin: $MARGIN; }",
            "a { margin: $margin + 10px; }",
            "a { margin: $mArGiN + 10px; }",
            "a { margin: $MARGIN + 10px; }",
            "a { margin: $marginValue; }",
            "a { margin: -$marginValue; }",
            "a { margin: 10+$marginValue; }",
            "a { margin: 10 - $marginValue; }",
            "a { margin: 10 -$marginValue; }",
            "a { margin: 10 *$marginValue; }",
            "a { margin: 10 /$marginValue; }",
            "a { color: some-function(10px); }",
            "a { color: Some-function(10px); }",
            "a { color: some-Function(10px); }",
            "p { font: #{$Font-size}/#{$line-height}; }",
            "p { font: #{$font-Size}/#{$line-height}; }",
            "p { font: #{$font-size}/#{$Line-height}; }",
            "p { font: #{$font-size}/#{$line-Height}; }",
            "a { background-color: spin(lighten($Base, 25%), 8); }",
            "a { background-color: spin(Lighten($base, 25%), 8); }",
            "a { background-color: Spin(lighten($base, 25%), 8); }",
            ".content { .link { display: BLOCK; } }",
            ".a { &-link { display: BLOCK } }",
            "$map: (DISPLAY-FIRST: BLOCK, DISPLAY-SECOND: INLINE);",
            "a { background-#{$variable}: property#{$variable}; }",
            "a { background-#{$variable}: PROPERTY#{$variable}; }",
        ];

        let fail = [
            reject_start(
                "a { $display: Block; }",
                "a { $display: BLOCK; }",
                expected("Block", "BLOCK"),
                (1, 15),
            )
            .with_edit_info(0, (15, 19, "LOCK")),
            reject_start(
                "a { $display: bLoCk; }",
                "a { $display: BLOCK; }",
                expected("bLoCk", "BLOCK"),
                (1, 15),
            )
            .with_edit_info(0, (14, 19, "BLOCK")),
            reject_start(
                "a { $display: block; }",
                "a { $display: BLOCK; }",
                expected("block", "BLOCK"),
                (1, 15),
            )
            .with_edit_info(0, (14, 19, "BLOCK")),
            reject_start(
                "a { font: (ITALIC Bold 10px/8PX) }",
                "a { font: (ITALIC BOLD 10px/8PX) }",
                expected("Bold", "BOLD"),
                (1, 19),
            )
            .with_edit_info(0, (19, 22, "OLD")),
            reject_start(
                ".content { .link { display: Block; } }",
                ".content { .link { display: BLOCK; } }",
                expected("Block", "BLOCK"),
                (1, 29),
            )
            .with_edit_info(0, (29, 33, "LOCK")),
            reject_start(
                ".a { &-link { display: Block } }",
                ".a { &-link { display: BLOCK } }",
                expected("Block", "BLOCK"),
                (1, 24),
            )
            .with_edit_info(0, (24, 28, "LOCK")),
            reject_start(
                "$map: (display-first: BLOCK, DISPLAY-SECOND: INLINE);",
                "$map: (DISPLAY-FIRST: BLOCK, DISPLAY-SECOND: INLINE);",
                expected("display-first", "DISPLAY-FIRST"),
                (1, 8),
            )
            .with_edit_info(0, (7, 20, "DISPLAY-FIRST")),
            reject_start(
                "$map: (DISPLAY-FIRST: Block, DISPLAY-SECOND: INLINE);",
                "$map: (DISPLAY-FIRST: BLOCK, DISPLAY-SECOND: INLINE);",
                expected("Block", "BLOCK"),
                (1, 23),
            )
            .with_edit_info(0, (23, 27, "LOCK")),
            reject_start(
                "$map: (DISPLAY-FIRST: BLOCK, DISPLAY-SECOND: Inline);",
                "$map: (DISPLAY-FIRST: BLOCK, DISPLAY-SECOND: INLINE);",
                expected("Inline", "INLINE"),
                (1, 46),
            )
            .with_edit_info(0, (46, 51, "NLINE")),
        ];

        Tester::new(NAME, json!("upper"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn upper_less() {
        let pass = [
            "a { width: 1em; \n// display: block\n }",
            "a { @display: BLOCK; }",
            "a { margin: 10PX + 10px; }",
            "a { margin: @margin; }",
            "a { margin: @mArGiN; }",
            "a { margin: @MARGIN; }",
            "a { margin: @margin + 10px; }",
            "a { margin: @mArGiN + 10px; }",
            "a { margin: @MARGIN + 10px; }",
            "a { margin: @marginValue; }",
            "a { margin: -@marginValue; }",
            "a { margin: 10+@marginValue; }",
            "a { margin: 10 - @marginValue; }",
            "a { margin: 10 -@marginValue; }",
            "a { margin: 10 *@marginValue; }",
            "a { margin: 10 /@marginValue; }",
            ".bordered { border-bottom: SOLID 2px BLOCK; }",
            "#header { .navigation { display: BLOCK; } }",
            "a { color: some-function(10px); }",
            "a { color: Some-function(10px); }",
            "a { color: some-Function(10px); }",
            "a { background-color: spin(lighten(@Base, 25%), 8); }",
            "a { background-color: spin(lighten(@Base, 25%), 8); }",
            "a { background-color: Spin(Lighten(@Base, 25%), 8); }",
            "@detached-ruleset: { background: RED; };",
            ".a { &-link { background: RED; } };",
        ];

        let fail = [
            reject_start(
                ".bordered { border-bottom: Solid 2px BLACK; }",
                ".bordered { border-bottom: SOLID 2px BLACK; }",
                expected("Solid", "SOLID"),
                (1, 28),
            )
            .with_edit_info(0, (28, 32, "OLID")),
            reject_start(
                ".bordered { border-bottom: SOLID 2px Black; }",
                ".bordered { border-bottom: SOLID 2px BLACK; }",
                expected("Black", "BLACK"),
                (1, 38),
            )
            .with_edit_info(0, (38, 42, "LACK")),
            reject_start(
                "#header { .navigation { display: Block; } }",
                "#header { .navigation { display: BLOCK; } }",
                expected("Block", "BLOCK"),
                (1, 34),
            )
            .with_edit_info(0, (34, 38, "LOCK")),
            reject_start(
                "@detached-ruleset: { background: Red; };",
                "@detached-ruleset: { background: RED; };",
                expected("Red", "RED"),
                (1, 34),
            )
            .with_edit_info(0, (34, 36, "ED")),
            reject_start(
                ".a { &-link { background: Red; } };",
                ".a { &-link { background: RED; } };",
                expected("Red", "RED"),
                (1, 27),
            )
            .with_edit_info(0, (27, 29, "ED")),
        ];

        Tester::new(NAME, json!("upper"), pass, fail)
            .with_custom_syntax("postcss-less")
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn ignore_keywords() {
        let pass = [
            "a { display: block; }",
            "a { display: Block; }",
            "a { display: flex; }",
            "a { display: Flex; }",
        ];
        let fail = [
            reject_start(
                "a { display: bLoCk; }",
                "a { display: block; }",
                expected("bLoCk", "block"),
                (1, 14),
            )
            .with_edit_info(0, (14, 17, "loc")),
            reject_start(
                "a { display: BLOCK; }",
                "a { display: block; }",
                expected("BLOCK", "block"),
                (1, 14),
            )
            .with_edit_info(0, (13, 18, "block")),
            reject_start(
                "a { display: Inline; }",
                "a { display: inline; }",
                expected("Inline", "inline"),
                (1, 14),
            )
            .with_edit_info(0, (13, 14, "i")),
            reject_start(
                "a { display: iNlInE; }",
                "a { display: inline; }",
                expected("iNlInE", "inline"),
                (1, 14),
            )
            .with_edit_info(0, (14, 19, "nline")),
            reject_start(
                "a { display: INLINE; }",
                "a { display: inline; }",
                expected("INLINE", "inline"),
                (1, 14),
            )
            .with_edit_info(0, (13, 19, "inline")),
            reject_start(
                "a { display: fLeX; }",
                "a { display: flex; }",
                expected("fLeX", "flex"),
                (1, 14),
            )
            .with_edit_info(0, (14, 17, "lex")),
            reject_start(
                "a { display: FLEX; }",
                "a { display: flex; }",
                expected("FLEX", "flex"),
                (1, 14),
            )
            .with_edit_info(0, (13, 17, "flex")),
        ];
        Tester::new(
            NAME,
            json!(["lower", { "ignoreKeywords": ["Block", "/^(f|F)lex$/"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();

        let pass = [
            "a { display: block; }",
            "a { display: Block; }",
            "a { display: bLoCk; }",
            "a { display: BLOCK; }",
            "a { display: FLEX; }",
            "a { display: Flex; }",
            "a { display: flex; }",
        ];
        let fail = [
            reject_start(
                "a { display: Inline; }",
                "a { display: INLINE; }",
                expected("Inline", "INLINE"),
                (1, 14),
            )
            .with_edit_info(0, (14, 19, "NLINE")),
            reject_start(
                "a { display: iNlInE; }",
                "a { display: INLINE; }",
                expected("iNlInE", "INLINE"),
                (1, 14),
            )
            .with_edit_info(0, (13, 18, "INLIN")),
            reject_start(
                "a { display: inline; }",
                "a { display: INLINE; }",
                expected("inline", "INLINE"),
                (1, 14),
            )
            .with_edit_info(0, (13, 19, "INLINE")),
            reject_start(
                "a { display: fLeX; }",
                "a { display: FLEX; }",
                expected("fLeX", "FLEX"),
                (1, 14),
            )
            .with_edit_info(0, (13, 16, "FLE")),
            reject_start(
                "a { display: fLEX; }",
                "a { display: FLEX; }",
                expected("fLEX", "FLEX"),
                (1, 14),
            )
            .with_edit_info(0, (13, 14, "F")),
        ];
        Tester::new(
            NAME,
            json!(["upper", { "ignoreKeywords": ["Block", "bLoCk", "block", "/^(f|F)lex$/"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();

        let pass = [
            "a { display: FLEX; }",
            "a { display: Flex; }",
            "a { display: flex; }",
        ];
        let fail = [reject_start(
            "a { display: inline; }",
            "a { display: INLINE; }",
            expected("inline", "INLINE"),
            (1, 14),
        )
        .with_edit_info(0, (13, 19, "INLINE"))];
        Tester::new(
            NAME,
            json!(["upper", { "ignoreKeywords": ["/^(f|F)lex$/"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn ignore_properties() {
        let pass = [
            "a { display: bloCk; }",
            "a { display: BloCk; }",
            "a { display: BLOCK; }",
            "a { display: block; }",
            "a { background: Red; }",
            "a { Background: deepPink; }",
        ];
        let fail = [
            reject_message(
                "a { text-align: LEFT; }",
                "a { text-align: left; }",
                expected("LEFT", "left"),
            )
            .with_edit_info(0, (16, 20, "left")),
            reject_message(
                "a { text-align: Left; }",
                "a { text-align: left; }",
                expected("Left", "left"),
            )
            .with_edit_info(0, (16, 17, "l")),
        ];
        Tester::new(
            NAME,
            json!(["lower", { "ignoreProperties": ["display", "/^(b|B)ackground$/"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();

        Tester::new(
            NAME,
            json!(["lower", { "ignoreProperties": ["$fontFamily"] }]),
            ["$fontFamily: Menlo;"],
            [
                reject_message("$color: Red;", "$color: red;", expected("Red", "red"))
                    .with_edit_info(0, (8, 9, "r")),
            ],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();

        Tester::new(
            NAME,
            json!(["lower", { "ignoreProperties": ["/^(b|B)ackground$/"] }]),
            ["a { background: Red; }", "a { Background: deepPink; }"],
            [reject_message(
                "a { text-align: LEFT; }",
                "a { text-align: left; }",
                expected("LEFT", "left"),
            )
            .with_edit_info(0, (16, 20, "left"))],
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();

        Tester::new(
            NAME,
            json!(["lower", { "ignoreProperties": ["BACKGROUND"] }]),
            ["a { BACKGROUND: Red; }", "a { BACKGROUND: deepPink; }"],
            [reject_message(
                "a { text-align: LEFT; }",
                "a { text-align: left; }",
                expected("LEFT", "left"),
            )
            .with_edit_info(0, (16, 20, "left"))],
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();

        let pass = [
            "a { display: bloCk; }",
            "a { display: BloCk; }",
            "a { display: BLOCK; }",
            "a { display: block; }",
            "a { background: Red; }",
            "a { Background: deepPink; }",
        ];
        let fail = [
            reject_message(
                "a { text-align: left; }",
                "a { text-align: LEFT; }",
                expected("left", "LEFT"),
            )
            .with_edit_info(0, (16, 20, "LEFT")),
            reject_message(
                "a { text-align: LeFt; }",
                "a { text-align: LEFT; }",
                expected("LeFt", "LEFT"),
            )
            .with_edit_info(0, (17, 20, "EFT")),
            reject_message(
                "a { text-align: Left; }",
                "a { text-align: LEFT; }",
                expected("Left", "LEFT"),
            )
            .with_edit_info(0, (17, 20, "EFT")),
        ];
        Tester::new(
            NAME,
            json!(["upper", { "ignoreProperties": ["display", "/^(b|B)ackground$/"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn ignore_functions() {
        let pass = [
            "a { display: t(flex); }",
            "a { display: t(fLeX); }",
            "a { color: t(--camelCase); }",
            "a { color: foo(--camelCase); }",
            "a { color: Foo(--camelCase); }",
            "a { color: camelCase(value); }",
        ];
        let fail = [
            reject_start(
                "a { display: b(inline); }",
                "a { display: b(INLINE); }",
                expected("inline", "INLINE"),
                (1, 16),
            )
            .with_edit_info(0, (15, 21, "INLINE")),
            reject_start(
                "a { display: bar(--camelCase); }",
                "a { display: bar(--CAMELCASE); }",
                expected("--camelCase", "--CAMELCASE"),
                (1, 18),
            )
            .with_edit_info(0, (19, 28, "CAMELCASE")),
        ];
        Tester::new(
            NAME,
            json!(["upper", { "ignoreFunctions": ["t", "camelCase", "/^(f|F)oo$/"] }]),
            pass,
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn camel_case_svg_keywords() {
        Tester::new(
            NAME,
            json!(["lower", { "camelCaseSvgKeywords": true }]),
            ["a { color: currentColor; }", "a { color: lightseagreen; }"],
            [reject_start(
                "a { color: currentcolor; }",
                "a { color: currentColor; }",
                expected("currentcolor", "currentColor"),
                (1, 12),
            )
            .with_edit_info(0, (18, 19, "C"))],
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();

        Tester::new(
            NAME,
            json!(["lower", { "camelCaseSvgKeywords": false }]),
            ["a { color: currentcolor; }", "a { color: lightseagreen; }"],
            [reject_start(
                "a { color: currentColor; }",
                "a { color: currentcolor; }",
                expected("currentColor", "currentcolor"),
                (1, 12),
            )
            .with_edit_info(0, (18, 19, "c"))],
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();

        Tester::new(
            NAME,
            json!(["upper", { "camelCaseSvgKeywords": true }]),
            ["a { color: CURRENTCOLOR; }", "a { color: LIGHTSEAGREEN; }"],
            [reject_start(
                "a { color: currentColor; }",
                "a { color: CURRENTCOLOR; }",
                expected("currentColor", "CURRENTCOLOR"),
                (1, 12),
            )
            .with_edit_info(0, (11, 23, "CURRENTCOLOR"))],
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }
}
