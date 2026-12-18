//! Disallows deprecated keywords for properties within declarations
//! (`declaration-property-value-keyword-no-deprecated`).
//!

//!
//! # Checked Constructs
//!
//! 1. **Deprecated keywords with replacements**: Flags and autofixes deprecated
//!    keywords for `appearance`, `image-rendering`, `overflow`, `overflow-x`,
//!    `overflow-y`, `text-justify`, `text-orientation`, `user-select`, `zoom`,
//!    `border-color`, `scrollbar-color`, and all single-value color properties
//!    (including inside CSS color functions such as `color(...)`).
//! 2. **Deprecated keywords without replacements**: Reports deprecated keywords
//!    without autofix for `text-decoration`, `text-decoration-line` (`blink`),
//!    `box-sizing` (`padding-box`), `image-orientation` (`flip`), sizing
//!    properties (`intrinsic`, `min-intrinsic`), and `word-break` (`break-word`).
//! 3. **Ignored constructs**: Skips non-standard declarations/values, arguments
//!    to non-color functions (e.g., `--foo(background)`), and values matching
//!    `ignoreKeywords`.

use std::borrow::Cow;

use serde_json::Value;

use crate::{
    context::LintContext,
    diagnostic::Fix,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        COLOR_FUNCTIONS, OptionMatcher, SINGLE_VALUE_COLOR_PROPERTIES, ValueTokenKind,
        decl_value_span, ident_name, is_standard_syntax_value, options_matches,
        parse_option_matchers,
    },
};

/// Deprecated CSS2 system color keywords and their CSS Color 4 replacements.
const DEPRECATED_COLORS: &[(&str, &str)] = &[
    ("activecaption", "canvas"),
    ("appworkspace", "canvas"),
    ("background", "canvas"),
    ("inactivecaption", "canvas"),
    ("infobackground", "canvas"),
    ("menu", "canvas"),
    ("scrollbar", "canvas"),
    ("window", "canvas"),
    ("activeborder", "ButtonBorder"),
    ("inactiveborder", "ButtonBorder"),
    ("threeddarkshadow", "ButtonBorder"),
    ("threedhighlight", "ButtonBorder"),
    ("threedlightshadow", "ButtonBorder"),
    ("threedshadow", "ButtonBorder"),
    ("windowframe", "ButtonBorder"),
    ("captiontext", "CanvasText"),
    ("infotext", "CanvasText"),
    ("menutext", "CanvasText"),
    ("windowtext", "CanvasText"),
    ("buttonhighlight", "ButtonFace"),
    ("buttonshadow", "ButtonFace"),
    ("threedface", "ButtonFace"),
    ("inactivecaptiontext", "GrayText"),
];

/// Deprecated `appearance` keywords and their replacement (`auto`).
const APPEARANCE: &[(&str, &str)] = &[
    ("button", "auto"),
    ("checkbox", "auto"),
    ("listbox", "auto"),
    ("menulist", "auto"),
    ("meter", "auto"),
    ("progress-bar", "auto"),
    ("push-button", "auto"),
    ("radio", "auto"),
    ("searchfield", "auto"),
    ("slider-horizontal", "auto"),
    ("square-button", "auto"),
    ("textarea", "auto"),
];

/// Deprecated `image-rendering` keywords and their replacements.
const IMAGE_RENDERING: &[(&str, &str)] = &[
    ("optimizequality", "smooth"),
    ("optimizespeed", "pixelated"),
];

/// Deprecated `overflow` / `overflow-x` / `overflow-y` keywords and their replacement.
const OVERFLOW: &[(&str, &str)] = &[("overlay", "auto")];

/// Deprecated `text-justify` keywords and their replacement.
const TEXT_JUSTIFY: &[(&str, &str)] = &[("distribute", "inter-character")];

/// Deprecated `text-orientation` keywords and their replacement.
const TEXT_ORIENTATION: &[(&str, &str)] = &[("sideways-right", "sideways")];

/// Deprecated `user-select` keywords and their replacement.
const USER_SELECT: &[(&str, &str)] = &[("element", "contain")];

/// Deprecated `zoom` keywords and their replacement.
const ZOOM: &[(&str, &str)] = &[("reset", "1")];

/// Deprecated `text-decoration` / `text-decoration-line` keywords without replacement.
const BLINK: &[&str] = &["blink"];

/// Deprecated `box-sizing` keywords without replacement.
const PADDING_BOX: &[&str] = &["padding-box"];

/// Deprecated `image-orientation` keywords without replacement.
const FLIP: &[&str] = &["flip"];

/// Deprecated sizing keywords without replacement.
const INTRINSIC: &[&str] = &["intrinsic", "min-intrinsic"];

/// Deprecated `word-break` keywords without replacement.
const BREAK_WORD: &[&str] = &["break-word"];

/// Deprecated keyword table for a CSS property.
#[derive(Debug, Clone, Copy)]
enum Keywords {
    /// Fixable deprecated keywords mapped to their recommended replacements.
    Replace(&'static [(&'static str, &'static str)]),
    /// Unfixable deprecated keywords.
    Reject(&'static [&'static str]),
}

/// Returns the deprecated keyword table for `prop`, if any.
#[inline]
#[must_use]
fn keywords_for(prop: &str) -> Option<Keywords> {
    let prop_lower: Cow<'_, str> = if prop.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(prop.to_ascii_lowercase())
    } else {
        Cow::Borrowed(prop)
    };
    let name = prop_lower.as_ref();
    Some(match name {
        "appearance" => Keywords::Replace(APPEARANCE),
        "image-rendering" => Keywords::Replace(IMAGE_RENDERING),
        "overflow" | "overflow-x" | "overflow-y" => Keywords::Replace(OVERFLOW),
        "text-justify" => Keywords::Replace(TEXT_JUSTIFY),
        "text-orientation" => Keywords::Replace(TEXT_ORIENTATION),
        "user-select" => Keywords::Replace(USER_SELECT),
        "zoom" => Keywords::Replace(ZOOM),
        "border-color" | "scrollbar-color" => Keywords::Replace(DEPRECATED_COLORS),
        "text-decoration" | "text-decoration-line" => Keywords::Reject(BLINK),
        "box-sizing" => Keywords::Reject(PADDING_BOX),
        "image-orientation" => Keywords::Reject(FLIP),
        "min-height" | "min-width" | "max-height" | "max-width" | "height" | "width" => {
            Keywords::Reject(INTRINSIC)
        }
        "word-break" => Keywords::Reject(BREAK_WORD),
        _ if SINGLE_VALUE_COLOR_PROPERTIES.contains(&name) => Keywords::Replace(DEPRECATED_COLORS),
        _ => return None,
    })
}

/// Formats the diagnostic message when a deprecated keyword has a replacement.
#[must_use]
pub fn expected_message(actual: &str, expected: &str) -> String {
    format!("Expected \"{actual}\" to be \"{expected}\"")
}

/// Formats the diagnostic message when a deprecated keyword has no replacement.
#[must_use]
pub fn rejected_message(property: &str, keyword: &str) -> String {
    format!("Deprecated keyword \"{keyword}\" for property \"{property}\"")
}

crate::define_oxstyle_rule! {
    /// Reports deprecated CSS keywords for the properties that accept them.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/declaration-property-value-keyword-no-deprecated>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `true`. The secondary option `ignoreKeywords`
    /// accepts a literal string, a `/regex/`, or an array of either. It matches
    /// the entire declaration value, not each keyword separately.
    ///
    /// Auto-fix replaces keywords with known alternatives; keywords such as
    /// `blink` in `text-decoration` are reported without a fix.
    ///
    /// ```css
    /// a { overflow: overlay; } /* fixes to overflow: auto */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid keywords that browsers may remove at any time, e.g. the
    /// [deprecated system colors](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Values/system-color#deprecated_system_color_keywords).
    /// Some already have, and a removed keyword
    /// [invalidates the whole declaration](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Syntax/Error_handling#errors_within_css_declaration_blocks).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { overflow: overlay; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { overflow: auto; }
    /// ```
    "declaration-property-value-keyword-no-deprecated", restriction,
    fix = conditional,
    recommended = true,
    short_description = "Disallow deprecated keywords for properties within declarations";
    #[derive(Debug, Default, Clone)]
    pub struct DeclarationPropertyValueKeywordNoDeprecated {
        /// Patterns for declaration values to ignore.
        ignore_keywords: Vec<OptionMatcher>,
    }
}

impl DeclarationPropertyValueKeywordNoDeprecated {
    /// Creates a rule instance from the optional secondary configuration options.
    #[must_use]
    pub fn new(secondary: Option<&serde_json::Map<String, serde_json::Value>>) -> Self {
        Self {
            ignore_keywords: parse_option_matchers(secondary, "ignoreKeywords"),
        }
    }
}

impl CssRule for DeclarationPropertyValueKeywordNoDeprecated {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then(|| Self::new(secondary.and_then(Value::as_object)))
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        let Some(keywords) = keywords_for(prop) else {
            return;
        };
        if !ctx.is_standard_declaration(decl) {
            return;
        };
        let Some(value_span) = decl_value_span(ctx.source, decl) else {
            return;
        };
        let value = ctx.slice(value_span);
        if options_matches(&self.ignore_keywords, value) {
            return;
        }

        for token in crate::utils::value_tokens(ctx.source, value_span) {
            let raw = if token.kind == ValueTokenKind::Function {
                token.raw.strip_suffix('(').unwrap_or(token.raw)
            } else {
                token.raw
            };
            if !is_standard_syntax_value(raw) {
                return;
            }
        }

        let mut depth = 0usize;
        let mut skip_from: Option<usize> = None;

        for token in crate::utils::value_tokens(ctx.source, value_span) {
            match token.kind {
                ValueTokenKind::Function => {
                    depth += 1;
                    if skip_from.is_none() {
                        let name = token.raw.strip_suffix('(').unwrap_or(token.raw);
                        let is_color = COLOR_FUNCTIONS
                            .iter()
                            .any(|function| function.eq_ignore_ascii_case(name));
                        if !is_color {
                            skip_from = Some(depth);
                        }
                    }
                }
                _ if token.raw == "(" => {
                    depth += 1;
                    if skip_from.is_none() {
                        skip_from = Some(depth);
                    }
                }
                ValueTokenKind::CloseParen => {
                    depth = depth.saturating_sub(1);
                    if skip_from.is_some_and(|from| depth < from) {
                        skip_from = None;
                    }
                }
                _ if skip_from.is_some() => {}
                ValueTokenKind::Ident => match keywords {
                    Keywords::Replace(map) => {
                        if let Some(&(_, expected)) = map
                            .iter()
                            .find(|(deprecated, _)| deprecated.eq_ignore_ascii_case(token.raw))
                        {
                            ctx.report_with_fix(
                                Self::NAME,
                                token.span,
                                expected_message(token.raw, expected),
                                Fix::single(token.span, expected.to_string()),
                            );
                        }
                    }
                    Keywords::Reject(list) => {
                        if list
                            .iter()
                            .any(|deprecated| deprecated.eq_ignore_ascii_case(token.raw))
                        {
                            ctx.report(Self::NAME, token.span, rejected_message(prop, token.raw));
                        }
                    }
                },
                _ => {}
            }
        }
    }
}

crate::impl_rule_runner!(
    DeclarationPropertyValueKeywordNoDeprecated,
    run = [Declaration]
);

#[cfg(test)]
mod tests {
    use super::{expected_message, rejected_message};
    use crate::tester::{Tester, reject};
    use serde_json::json;

    const RULE_NAME: &str = "declaration-property-value-keyword-no-deprecated";

    #[test]
    fn default_config() {
        let pass = ["a { color: red; }", "a { color: --foo(background); }"];
        let fail = [
            reject(
                "a { appearance: searchfield; }",
                "a { appearance: auto; }",
                expected_message("searchfield", "auto"),
                (1, 17, 1, 28),
            )
            .with_edit_info(0, (16, 27, "auto")),
            reject(
                "a { color: InactiveCaptionText; }",
                "a { color: GrayText; }",
                expected_message("InactiveCaptionText", "GrayText"),
                (1, 12, 1, 31),
            )
            .with_edit_info(0, (11, 26, "Gray")),
            reject(
                "a { color: CoLoR(from InactiveCaptionText srgb r g b / 0.5); }",
                "a { color: CoLoR(from GrayText srgb r g b / 0.5); }",
                expected_message("InactiveCaptionText", "GrayText"),
                (1, 23, 1, 42),
            )
            .with_edit_info(0, (22, 37, "Gray")),
            reject(
                "a { scrollbar-color: --foo(background, bar) menu; }",
                "a { scrollbar-color: --foo(background, bar) canvas; }",
                expected_message("menu", "canvas"),
                (1, 45, 1, 49),
            )
            .with_edit_info(0, (44, 48, "canvas")),
            reject(
                "a { zOom: /*qux*/reset/*baz*/; }",
                "a { zOom: /*qux*/1/*baz*/; }",
                expected_message("reset", "1"),
                (1, 18, 1, 23),
            )
            .with_edit_info(0, (17, 22, "1")),
            reject(
                "a { overflow-x: overlay; }",
                "a { overflow-x: auto; }",
                expected_message("overlay", "auto"),
                (1, 17, 1, 24),
            )
            .with_edit_info(0, (16, 23, "auto")),
            reject(
                "a { border-color: green yellow WindowFrame blue; }",
                "a { border-color: green yellow ButtonBorder blue; }",
                expected_message("WindowFrame", "ButtonBorder"),
                (1, 32, 1, 43),
            )
            .with_edit_info(0, (31, 42, "ButtonBorder")),
            reject(
                "a { scrollbar-color: red Background; }",
                "a { scrollbar-color: red canvas; }",
                expected_message("Background", "canvas"),
                (1, 26, 1, 36),
            )
            .with_edit_info(0, (25, 35, "canvas")),
            reject(
                "a { overflow: overlay; }",
                "a { overflow: auto; }",
                expected_message("overlay", "auto"),
                (1, 15, 1, 22),
            )
            .with_edit_info(0, (14, 21, "auto")),
            reject(
                "a { overflow: hidden overlay; }",
                "a { overflow: hidden auto; }",
                expected_message("overlay", "auto"),
                (1, 22, 1, 29),
            )
            .with_edit_info(0, (21, 28, "auto")),
            reject(
                "a { overflow: hidden /* comment */ overlay; }",
                "a { overflow: hidden /* comment */ auto; }",
                expected_message("overlay", "auto"),
                (1, 36, 1, 43),
            )
            .with_edit_info(0, (35, 42, "auto")),
            reject(
                "a { text-decoration-line: /* foo */blink/* bar */; }",
                None,
                rejected_message("text-decoration-line", "blink"),
                (1, 36, 1, 41),
            ),
            reject(
                "a { text-decoration: foo blink bar qux baz; }",
                None,
                rejected_message("text-decoration", "blink"),
                (1, 26, 1, 31),
            ),
        ];
        Tester::new(RULE_NAME, json!(true), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn ignore_keywords() {
        let pass = [
            "a { box-sizing: padding-box; }",
            "a { width: min-intrinsic; }",
            "a { appearance: textfield; }",
        ];
        let fail = [reject(
            "a { box-sizing: PADDING-BOX; }",
            None,
            rejected_message("box-sizing", "PADDING-BOX"),
            (1, 17, 1, 28),
        )];
        Tester::new(
            RULE_NAME,
            json!([true, {"ignoreKeywords": ["/intrinsic$/", "padding-box"]}]),
            pass,
            fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn scss_syntax() {
        let pass = [
            "$prefix: info;\na { background-color: $prefix + background; }",
            "$prefix: info;\na { background-color: /* a */ $prefix /* b */ + /* c */ background /* d */; }",
            "$postfix: text;\na { background-color: menu + $postfix; }",
        ];
        Tester::new(RULE_NAME, json!(true), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn additional_properties_and_nested_parentheses() {
        let pass = [
            "a { scrollbar-color: --foo((background), menu) auto; }",
            "a { image-rendering: pixelated; }",
        ];
        let fail = [
            reject(
                "a { image-rendering: optimizeQuality; }",
                "a { image-rendering: smooth; }",
                expected_message("optimizeQuality", "smooth"),
                (1, 22, 1, 37),
            ),
            reject(
                "a { image-rendering: optimizeSpeed; }",
                "a { image-rendering: pixelated; }",
                expected_message("optimizeSpeed", "pixelated"),
                (1, 22, 1, 35),
            ),
            reject(
                "a { text-justify: distribute; }",
                "a { text-justify: inter-character; }",
                expected_message("distribute", "inter-character"),
                (1, 19, 1, 29),
            ),
            reject(
                "a { text-orientation: sideways-right; }",
                "a { text-orientation: sideways; }",
                expected_message("sideways-right", "sideways"),
                (1, 23, 1, 37),
            ),
            reject(
                "a { user-select: element; }",
                "a { user-select: contain; }",
                expected_message("element", "contain"),
                (1, 18, 1, 25),
            ),
            reject(
                "a { image-orientation: flip; }",
                None,
                rejected_message("image-orientation", "flip"),
                (1, 24, 1, 28),
            ),
            reject(
                "a { word-break: break-word; }",
                None,
                rejected_message("word-break", "break-word"),
                (1, 17, 1, 27),
            ),
            reject(
                "a { height: intrinsic; }",
                None,
                rejected_message("height", "intrinsic"),
                (1, 13, 1, 22),
            ),
        ];
        Tester::new(RULE_NAME, json!(true), pass, fail)
            .with_fix(true)
            .test();
    }
}
