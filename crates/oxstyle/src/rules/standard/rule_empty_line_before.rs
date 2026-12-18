//! Requires or disallows an empty line before rules (`rule-empty-line-before`).
//!
//! # Checked Constructs
//!
//! 1. **Standard CSS rules and keyframe blocks**: Checks the whitespace before
//!    every style rule (`QualifiedRule`) and `@keyframes` block
//!    (`KeyframeBlock`), except for the very first node in the stylesheet root.
//! 2. **Non-standard syntax exclusions (`isStandardSyntaxRule`)**: Skips rules
//!    with non-standard selectors (such as SCSS `%placeholder` or interpolated
//!    `#{$var}` selectors, Less `.mixin()` definitions, Less `@detached: {};`
//!    rulesets, custom property sets `--foo: {}`, and SCSS nested properties).
//! 3. **Line-ending preservation**: Preserves `\n` or `\r\n` when inserting or
//!    removing empty lines.

use crate::{
    context::LintContext,
    rules::{
        CssRule,
        comment_empty_line_before::{ChildKind, walk_siblings},
    },
    utils::{is_single_line_string, is_standard_syntax_selector, secondary_has_flag},
};
use oxc_css_parser::ast::{Statement, Stylesheet};

/// Diagnostic message when an empty line is required before a rule.
#[inline]
#[must_use]
#[cfg(test)]
pub const fn expected_message() -> &'static str {
    "Expected empty line before rule"
}

/// Diagnostic message when an empty line is disallowed before a rule.
#[inline]
#[must_use]
#[cfg(test)]
pub const fn rejected_message() -> &'static str {
    "Expected no empty line before rule"
}

/// Primary mode for `rule-empty-line-before`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum RuleEmptyLineMode {
    /// Always require an empty line before rules.
    Always,
    /// Always require an empty line before multi-line rules.
    #[default]
    AlwaysMultiLine,
    /// Never allow an empty line before rules.
    Never,
    /// Never allow an empty line before multi-line rules.
    NeverMultiLine,
}

crate::define_oxstyle_rule! {
    /// Require or forbid a blank line before rules, including keyframe blocks.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/rule-empty-line-before>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `"always"`, `"never"`, `"always-multi-line"`,
    /// or `"never-multi-line"`. The last two only check multiline rules;
    /// unrecognized primary values use `"always-multi-line"`. The first top-level
    /// node and rules with nonstandard selectors are skipped.
    ///
    /// - `ignore` skips rules in `after-comment`, `first-nested`, or `inside-block` contexts.
    /// - `except` reverses the expectation for `after-rule`, `after-single-line-comment`,
    ///   `first-nested`, `inside-block-and-after-rule`, or `inside-block`.
    ///
    /// With `"always"`, autofix inserts a blank line before `b`:
    ///
    /// ```css
    /// a { color: red; }
    /// b { color: blue; }
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, require an empty line before each
    /// multi-line rule for readability.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {} b {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {}
    ///
    /// b {}
    /// ```
    "rule-empty-line-before", style, fix = fix;

    #[derive(Debug, Default, Clone)]
    pub struct RuleEmptyLineBefore {
        /// Primary mode (`"always"`, `"never"`, `"always-multi-line"`, `"never-multi-line"`).
        mode: RuleEmptyLineMode,
        /// Whether `ignore: ["after-comment"]` is enabled.
        ignore_after_comment: bool,
        /// Whether `ignore: ["first-nested"]` is enabled.
        ignore_first_nested: bool,
        /// Whether `ignore: ["inside-block"]` is enabled.
        ignore_inside_block: bool,
        /// Whether `except: ["after-rule"]` is enabled.
        except_after_rule: bool,
        /// Whether `except: ["after-single-line-comment"]` is enabled.
        except_after_single_line_comment: bool,
        /// Whether `except: ["first-nested"]` is enabled.
        except_first_nested: bool,
        /// Whether `except: ["inside-block-and-after-rule"]` is enabled.
        except_inside_block_and_after_rule: bool,
        /// Whether `except: ["inside-block"]` is enabled.
        except_inside_block: bool,
    }
}

impl RuleEmptyLineBefore {
    /// Creates a new rule instance from its primary and secondary options.
    #[must_use]
    pub fn from_config(
        primary: &serde_json::Value,
        secondary: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Self {
        let flag = |key, name| secondary_has_flag(secondary, key, name);
        Self {
            mode: match primary.as_str() {
                Some("always") => RuleEmptyLineMode::Always,
                Some("never") => RuleEmptyLineMode::Never,
                Some("never-multi-line") => RuleEmptyLineMode::NeverMultiLine,
                _ => RuleEmptyLineMode::AlwaysMultiLine,
            },
            ignore_after_comment: flag("ignore", "after-comment"),
            ignore_first_nested: flag("ignore", "first-nested"),
            ignore_inside_block: flag("ignore", "inside-block"),
            except_after_rule: flag("except", "after-rule"),
            except_after_single_line_comment: flag("except", "after-single-line-comment"),
            except_first_nested: flag("except", "first-nested"),
            except_inside_block_and_after_rule: flag("except", "inside-block-and-after-rule"),
            except_inside_block: flag("except", "inside-block"),
        }
    }
}

impl CssRule for RuleEmptyLineBefore {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        Some(Self::from_config(
            primary,
            secondary.and_then(serde_json::Value::as_object),
        ))
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
    }
}

crate::impl_rule_runner!(RuleEmptyLineBefore, run_once);

impl RuleEmptyLineBefore {
    fn check_stylesheet<'a>(&self, ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        walk_siblings(ast, ctx, |siblings, ctx| {
            let ChildKind::Statement(stmt) = siblings.current().kind else {
                return;
            };
            let selector = match stmt {
                Statement::QualifiedRule(rule) => ctx.slice(rule.selector.span),
                Statement::UnknownQualifiedRule(rule) => ctx.slice(rule.prelude.span),
                Statement::LessConditionalQualifiedRule(rule) => {
                    ctx.slice_range(rule.span.start, rule.block.span.start)
                }
                Statement::KeyframeBlock(block) => {
                    ctx.slice_range(block.span.start, block.block.span.start)
                }
                _ => return,
            };

            let nested = siblings.parent.is_some();
            let first_nested = (self.ignore_first_nested || self.except_first_nested)
                && siblings.first_nested(ctx);
            if (self.ignore_inside_block && nested)
                || (self.ignore_first_nested && first_nested)
                || (self.ignore_after_comment
                    && siblings
                        .previous()
                        .is_some_and(|prev| prev.kind.is_comment()))
                || selector.trim_end().ends_with(':')
                || !is_standard_syntax_selector(selector)
                || (matches!(
                    self.mode,
                    RuleEmptyLineMode::AlwaysMultiLine | RuleEmptyLineMode::NeverMultiLine
                ) && is_single_line_string(ctx.slice(stmt.span())))
            {
                return;
            }

            let after_rule = (self.except_after_rule
                || (self.except_inside_block_and_after_rule && nested))
                && siblings
                    .previous_non_shared(ctx)
                    .is_some_and(|prev| prev.kind.is_rule());
            let except = after_rule
                || (self.except_inside_block && nested)
                || (self.except_first_nested && first_nested)
                || (self.except_after_single_line_comment && siblings.after_comment(ctx, true));
            let always = matches!(
                self.mode,
                RuleEmptyLineMode::Always | RuleEmptyLineMode::AlwaysMultiLine
            );

            siblings.check_gap(ctx, Self::NAME, "rule", stmt.span(), always != except);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{expected_message, rejected_message};
    use crate::tester::{Tester, reject, reject_messages, reject_start};
    use serde_json::json;

    const NAME: &str = "rule-empty-line-before";
    const ADD: &str = expected_message();
    const REMOVE: &str = rejected_message();

    #[test]
    fn stylelint_always() {
        let pass = [
            "a {}",
            "b {}\n\na {}",
            "b {}\r\n\r\na {}",
            "b {}\n\r\na {}",
            "b {}\n  \t\n\na {}",
            "b {}\n\n\ta {}",
            "b {}\r\n\r\n\ta {}",
            "@media {\n\na {} }",
        ];

        let fail = [
            reject_start("b {} a {}", "b {}\n\n a {}", ADD, (1, 6))
                .with_edit_info(0, (3, 4, "}\n\n")),
            reject_start("b {}\na {}", "b {}\n\na {}", ADD, (2, 1))
                .with_edit_info(0, (4, 5, "\n\n")),
            reject_start(
                "b {}\n\n/* comment here*/\na {}",
                "b {}\n\n/* comment here*/\n\na {}",
                ADD,
                (4, 1),
            )
            .with_edit_info(0, (23, 24, "\n\n")),
            reject_start(
                "b {}\r\n\r\n/* comment here*/\r\na {}",
                "b {}\r\n\r\n/* comment here*/\r\n\r\na {}",
                ADD,
                (4, 1),
            )
            .with_edit_info(0, (26, 27, "\n\r\n")),
            reject_messages(
                "@media { b {}\n\n/* comment here*/\na {} }",
                "@media {\n\n b {}\n\n/* comment here*/\n\na {} }",
                vec![ADD.into(), ADD.into()],
            )
            .with_edit_info(0, (7, 8, "{\n\n")),
        ];

        Tester::new(NAME, json!(["always"]), pass, fail).test();
    }

    #[test]
    fn stylelint_always_ignore_after_comment() {
        let pass = [
            "/* foo */\na {}",
            "/* foo */\n\na {}",
            "/* foo */\r\n\r\na {}",
            "@media { /* foo */\na {} }",
        ];

        let fail = [
            reject_start("b {} a {}", "b {}\n\n a {}", ADD, (1, 6))
                .with_edit_info(0, (3, 4, "}\n\n")),
            reject_messages(
                "@media { b {} a {} }",
                "@media {\n\n b {}\n\n a {} }",
                vec![ADD.into(), ADD.into()],
            )
            .with_edit_info(0, (7, 8, "{\n\n")),
        ];

        Tester::new(
            NAME,
            json!(["always", { "ignore": ["after-comment"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_always_ignore_first_nested() {
        let pass = ["@media {\n b {} }", "@media {\n\n b {} }"];

        let fail = [reject_start(
            "@media {\n b {}\n c {}\n}",
            "@media {\n b {}\n\n c {}\n}",
            ADD,
            (3, 2),
        )
        .with_edit_info(0, (14, 15, "\n\n"))];

        Tester::new(
            NAME,
            json!(["always", { "ignore": ["first-nested"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_always_ignore_inside_block() {
        let pass = ["b {}\n\na {}", "@media { b {} a {} }"];

        let fail = [reject_start("b {} a {}", "b {}\n\n a {}", ADD, (1, 6))
            .with_edit_info(0, (3, 4, "}\n\n"))];

        Tester::new(
            NAME,
            json!(["always", { "ignore": ["inside-block"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_always_except_after_rule() {
        let pass = [
            "a {} \nb {}",
            "$var: pink;\n\nb {}",
            "@media {}\n\na{}",
            "@media {\n\na {}\nb {} }",
            "a {} /* comment */\nb {}",
        ];

        let fail = [
            reject_start("a {}\n\nb {}", "a {}\nb {}", REMOVE, (3, 1))
                .with_edit_info(0, (5, 6, "")),
            reject_start("$var: pink;\nb {}", "$var: pink;\n\nb {}", ADD, (2, 1))
                .with_edit_info(0, (11, 12, "\n\n")),
            reject_start("@media {}\na{}", "@media {}\n\na{}", ADD, (2, 1))
                .with_edit_info(0, (9, 10, "\n\n")),
            reject_start(
                "@media {\n\na{}\n\nb{}}",
                "@media {\n\na{}\nb{}}",
                REMOVE,
                (5, 1),
            )
            .with_edit_info(0, (14, 15, "")),
        ];

        Tester::new(
            NAME,
            json!(["always", { "except": ["after-rule"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_always_except_after_single_line_comment() {
        let pass = [
            "/**\n * comment\n*/\n\na {}",
            "/* comment */\na {}",
            "@media { /* comment */\n\na {} }",
            "/* comment */ a {}",
            "b {}\n/* comment */ a {}",
        ];

        let fail = [
            reject_start(
                "/**\n * comment\n*/\na {}",
                "/**\n * comment\n*/\n\na {}",
                ADD,
                (4, 1),
            )
            .with_edit_info(0, (17, 18, "\n\n")),
            reject_start(
                "/* comment */\n\na {}",
                "/* comment */\na {}",
                REMOVE,
                (3, 1),
            )
            .with_edit_info(0, (14, 15, "")),
            reject_start(
                "@media { /* comment */\na {} }",
                "@media { /* comment */\n\na {} }",
                ADD,
                (2, 1),
            )
            .with_edit_info(0, (22, 23, "\n\n")),
            reject_start(
                "a {} /* comment */\nb {}",
                "a {} /* comment */\n\nb {}",
                ADD,
                (2, 1),
            )
            .with_edit_info(0, (18, 19, "\n\n")),
        ];

        Tester::new(
            NAME,
            json!(["always", { "except": ["after-single-line-comment"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_always_except_first_nested() {
        let pass = [
            "@media {\n  a {}\n\n}",
            "@media {\r\n  a {}\r\n\r\n}",
            "@media { /* comment */\n  a {}\n\n}",
            "@media {\n  a {}\n\n  b{}\n\n}",
            "@media {\n\ta {}\n\n\tb{}\n}",
            "@media {\n\ta {}}",
            "@media {\r\n\ta {}}",
            "@media {\na {}\n/* comment */\n\nb {}}",
            "@media {\r\na {}\r\n/* comment */\r\n\r\nb {}}",
        ];

        let fail = [
            reject_start("b {} a {}", "b {}\n\n a {}", ADD, (1, 6))
                .with_edit_info(0, (3, 4, "}\n\n")),
            reject_start(
                "@media {\n\n  a {}\n}",
                "@media {\n  a {}\n}",
                REMOVE,
                (3, 3),
            )
            .with_edit_info(0, (9, 10, "")),
            reject_start(
                "@media { /* comment */\n\n  a {}\n}",
                "@media { /* comment */\n  a {}\n}",
                REMOVE,
                (3, 3),
            )
            .with_edit_info(0, (23, 24, "")),
            reject_start(
                "@media {\n\n  a {}\n\n  b{}\n}",
                "@media {\n  a {}\n\n  b{}\n}",
                REMOVE,
                (3, 3),
            )
            .with_edit_info(0, (9, 10, "")),
            reject_start(
                "@media {\r\n\r\n  a {}\r\n\r\n  b{}\r\n}",
                "@media {\r\n  a {}\r\n\r\n  b{}\r\n}",
                REMOVE,
                (3, 3),
            )
            .with_edit_info(0, (10, 12, "")),
            reject_start(
                "@media {\n  b {} a {} }",
                "@media {\n  b {}\n\n a {} }",
                ADD,
                (2, 8),
            )
            .with_edit_info(0, (14, 15, "}\n\n")),
            reject_start(
                "@media {\r\n  b {} a {} }",
                "@media {\r\n  b {}\r\n\r\n a {} }",
                ADD,
                (2, 8),
            )
            .with_edit_info(0, (15, 16, "}\r\n\r\n")),
            reject_start(
                "@media {\n  b {}\n  a {}\n\n}",
                "@media {\n  b {}\n\n  a {}\n\n}",
                ADD,
                (3, 3),
            )
            .with_edit_info(0, (15, 16, "\n\n")),
        ];

        Tester::new(
            NAME,
            json!(["always", { "except": ["first-nested"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_always_except_after_single_line_comment_and_first_nested() {
        Tester::new(
            NAME,
            json!(["always", { "except": ["after-single-line-comment", "first-nested"] }]),
            ["@media screen { /* comment */\n  .foo {\n    display: none;\n  }\n}"],
            [],
        )
        .test();
    }

    #[test]
    fn stylelint_always_except_inside_block_and_after_rule() {
        let pass = [
            "a {\n color: pink; \n\n b {color: red; } \n c {color: blue; }\n}",
            "a {\n $var: pink; \n\n b {color: red; } \n c {color: blue; }\n}",
            "a {\n --custom-prop: pink; \n\n b {color: red; } \n c {color: blue; }\n}",
            "a {\n @media {\n\n   b {}\n }\n\n c {}\n d {}\n}",
            "a {\n color: pink; \r\n\r\n b {color: red; } \n c {color: blue; }\n}",
        ];

        let fail = [
            reject_start("a {} b {}", "a {}\n\n b {}", ADD, (1, 6))
                .with_edit_info(0, (3, 4, "}\n\n")),
            reject_start("a {}\nb {}", "a {}\n\nb {}", ADD, (2, 1))
                .with_edit_info(0, (4, 5, "\n\n")),
            reject_start(
                "a {\n color: pink; b {color: red; }\n c {color: blue; }\n}",
                "a {\n color: pink;\n\n b {color: red; }\n c {color: blue; }\n}",
                ADD,
                (2, 15),
            )
            .with_edit_info(0, (16, 17, ";\n\n")),
            reject_start(
                "a {\n color: pink;\n b {color: red; }\n c {color: blue; }\n}",
                "a {\n color: pink;\n\n b {color: red; }\n c {color: blue; }\n}",
                ADD,
                (3, 2),
            )
            .with_edit_info(0, (17, 18, "\n\n")),
            reject_start(
                "a {\n color: pink;\n\n b {color: red; }\n\n c {color: blue; }\n}",
                "a {\n color: pink;\n\n b {color: red; }\n c {color: blue; }\n}",
                REMOVE,
                (6, 2),
            )
            .with_edit_info(0, (37, 38, "")),
            reject_start(
                "a {\n @media {\n\n   b {}\n }\n c {}\n d {}\n}",
                "a {\n @media {\n\n   b {}\n }\n\n c {}\n d {}\n}",
                ADD,
                (6, 2),
            )
            .with_edit_info(0, (25, 26, "\n\n")),
            reject_start(
                "a {\r\n color: pink;\r\n b {\r\ncolor: red; \r\n}\r\n c {\r\ncolor: blue; \r\n}\r\n}",
                "a {\r\n color: pink;\r\n\r\n b {\r\ncolor: red; \r\n}\r\n c {\r\ncolor: blue; \r\n}\r\n}",
                ADD,
                (3, 2),
            )
            .with_edit_info(0, (19, 20, "\n\r\n")),
            reject_start(
                ".foo {\r\n text-align: center;\r\n.bar {\r\nfont-style: italic;\r\n}\r\n}",
                ".foo {\r\n text-align: center;\r\n\r\n.bar {\r\nfont-style: italic;\r\n}\r\n}",
                ADD,
                (3, 1),
            )
            .with_edit_info(0, (29, 30, "\n\r\n")),
        ];

        Tester::new(
            NAME,
            json!(["always", { "except": ["inside-block-and-after-rule"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_always_except_inside_block() {
        let pass = [".foo {\n text-align: center;\n.bar {\nfont-style: italic;\n}\n}"];

        let fail = [reject_start(
            ".foo {\r\n text-align: center;\r\n\r\n.bar {\r\nfont-style: italic;\r\n}\r\n}",
            ".foo {\r\n text-align: center;\r\n.bar {\r\nfont-style: italic;\r\n}\r\n}",
            REMOVE,
            (4, 1),
        )
        .with_edit_info(0, (30, 32, ""))];

        Tester::new(
            NAME,
            json!(["always", { "except": ["inside-block"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_never() {
        let pass = ["\n\na {}", "\r\n\r\na {}", "b {}\na {}", "b {}\ta {}"];

        let fail = [
            reject_start("b {}\n\na {}", "b {}\na {}", REMOVE, (3, 1))
                .with_edit_info(0, (5, 6, "")),
            reject_start("b {}\t\n\n\ta {}", "b {}\t\n\ta {}", REMOVE, (3, 2))
                .with_edit_info(0, (6, 7, "")),
            reject_start("b {}\t\r\n\r\n\ta {}", "b {}\t\r\n\ta {}", REMOVE, (3, 2))
                .with_edit_info(0, (7, 9, "")),
            reject_start("b {}\n  \t\na {}", "b {}\na {}", REMOVE, (3, 1))
                .with_edit_info(0, (5, 9, "")),
            reject_start("b {}\r\n  \t\r\na {}", "b {}\r\na {}", REMOVE, (3, 1))
                .with_edit_info(0, (6, 11, "")),
            reject_start(
                "b {}\n\n/* comment here*/\n\na {}",
                "b {}\n\n/* comment here*/\na {}",
                REMOVE,
                (5, 1),
            )
            .with_edit_info(0, (24, 25, "")),
            reject_start("@media {\n\na {} }", "@media {\na {} }", REMOVE, (3, 1))
                .with_edit_info(0, (9, 10, "")),
        ];

        Tester::new(NAME, json!(["never"]), pass, fail).test();
    }

    #[test]
    fn stylelint_never_except_after_rule() {
        let pass = [
            "a {}\n\nb {}",
            "$var: pink;\nb {}",
            "@media {}\na{}",
            "@media {\na {}\n\nb {} }",
            "a {} /* comment */\n\nb {}",
        ];

        let fail = [
            reject_start("a {}\nb {}", "a {}\n\nb {}", ADD, (2, 1))
                .with_edit_info(0, (4, 5, "\n\n")),
            reject_start("$var: pink;\n\nb {}", "$var: pink;\nb {}", REMOVE, (3, 1))
                .with_edit_info(0, (12, 13, "")),
            reject_start("@media {}\n\na{}", "@media {}\na{}", REMOVE, (3, 1))
                .with_edit_info(0, (10, 11, "")),
            reject_start("@media {\na{}\nb{}}", "@media {\na{}\n\nb{}}", ADD, (3, 1))
                .with_edit_info(0, (12, 13, "\n\n")),
        ];

        Tester::new(
            NAME,
            json!(["never", { "except": ["after-rule"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_never_except_after_single_line_comment() {
        let pass = [
            "/**\n * comment\n*/\na {}",
            "/* comment */\n\na {}",
            "@media { /* comment */\na {} }",
        ];

        let fail = [
            reject_start(
                "/**\n * comment\n*/\n\na {}",
                "/**\n * comment\n*/\na {}",
                REMOVE,
                (5, 1),
            )
            .with_edit_info(0, (18, 19, "")),
            reject_start("/* comment */\na {}", "/* comment */\n\na {}", ADD, (2, 1))
                .with_edit_info(0, (13, 14, "\n\n")),
            reject_start(
                "@media { /* comment */\n\na {} }",
                "@media { /* comment */\na {} }",
                REMOVE,
                (3, 1),
            )
            .with_edit_info(0, (23, 24, "")),
            reject_start(
                "a {} /* comment */\n\nb {}",
                "a {} /* comment */\nb {}",
                REMOVE,
                (3, 1),
            )
            .with_edit_info(0, (19, 20, "")),
        ];

        Tester::new(
            NAME,
            json!(["never", { "except": ["after-single-line-comment"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_never_ignore_after_comment() {
        let pass = ["/* foo */\na {}", "/* foo */\r\na {}", "/* foo */\n\na {}"];

        let fail = [reject_start("b {}\n\na {}", "b {}\na {}", REMOVE, (3, 1))
            .with_edit_info(0, (5, 6, ""))];

        Tester::new(
            NAME,
            json!(["never", { "ignore": ["after-comment"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_always_multi_line() {
        let pass = [
            "a {}",
            "b {}\na {}",
            "b\n{}\n\na\n{}",
            "b\r\n{}\r\n\r\na\r\n{}",
            "b\n{}\n  \t\n\na\n{}",
            "b {}\n\n\ta\n{}",
            "b {}\r\n\r\n\ta\r\n{}",
        ];

        let fail = [
            reject_start("b {} a\n{}", "b {}\n\n a\n{}", ADD, (1, 6))
                .with_edit_info(0, (3, 4, "}\n\n")),
            reject_start("b\n{}\na\n{}", "b\n{}\n\na\n{}", ADD, (3, 1))
                .with_edit_info(0, (4, 5, "\n\n")),
            reject_start("b\r\n{}\r\na\r\n{}", "b\r\n{}\r\n\r\na\r\n{}", ADD, (3, 1))
                .with_edit_info(0, (6, 7, "\n\r\n")),
            reject_start(
                "b {}\n\n/* comment here*/\na\n{}",
                "b {}\n\n/* comment here*/\n\na\n{}",
                ADD,
                (4, 1),
            )
            .with_edit_info(0, (23, 24, "\n\n")),
            reject_start("@media { a\n{} }", "@media {\n\n a\n{} }", ADD, (1, 10))
                .with_edit_info(0, (7, 8, "{\n\n")),
        ];

        Tester::new(NAME, json!(["always-multi-line"]), pass, fail).test();
    }

    #[test]
    fn stylelint_never_multi_line() {
        let pass = ["\n\na\n{}", "b {}\n\na {}", "b {}\ta\n{}"];

        let fail = [
            reject_start("b {}\n\na\n{}", "b {}\na\n{}", REMOVE, (3, 1))
                .with_edit_info(0, (5, 6, "")),
            reject_start("b {}\t\n\n\ta\n{}", "b {}\t\n\ta\n{}", REMOVE, (3, 2))
                .with_edit_info(0, (6, 7, "")),
            reject_start(
                "b {}\t\r\n\r\n\ta\r\n{}",
                "b {}\t\r\n\ta\r\n{}",
                REMOVE,
                (3, 2),
            )
            .with_edit_info(0, (7, 9, "")),
            reject_start("b\n{}\n  \t\na\n{}", "b\n{}\na\n{}", REMOVE, (4, 1))
                .with_edit_info(0, (5, 9, "")),
            reject_start(
                "b\r\n{}\r\n  \t\r\na\r\n{}",
                "b\r\n{}\r\na\r\n{}",
                REMOVE,
                (4, 1),
            )
            .with_edit_info(0, (7, 12, "")),
            reject_start(
                "b {}\n\n/* comment here*/\n\na\n{}",
                "b {}\n\n/* comment here*/\na\n{}",
                REMOVE,
                (5, 1),
            )
            .with_edit_info(0, (24, 25, "")),
            reject_start(
                "b {}\r\n\r\n/* comment here*/\r\n\r\na\r\n{}",
                "b {}\r\n\r\n/* comment here*/\r\na\r\n{}",
                REMOVE,
                (5, 1),
            )
            .with_edit_info(0, (27, 29, "")),
            reject_start("@media\n{\n\na\n{} }", "@media\n{\na\n{} }", REMOVE, (4, 1))
                .with_edit_info(0, (9, 10, "")),
            reject_start(
                "@media\r\n{\r\n\r\na\r\n{} }",
                "@media\r\n{\r\na\r\n{} }",
                REMOVE,
                (4, 1),
            )
            .with_edit_info(0, (11, 13, "")),
        ];

        Tester::new(NAME, json!(["never-multi-line"]), pass, fail).test();
    }

    #[test]
    fn stylelint_less() {
        Tester::new(
            NAME,
            json!(["always"]),
            ["a {}\n.mixin-call() {}", "@foo: {};\n@bar: {};"],
            [],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn keyframes_scss_and_combined_options() {
        Tester::new(NAME, json!("always"), ["a {}\n%base {}\n.x-#{$var} {}"], [])
            .with_custom_syntax("postcss-scss")
            .test();

        Tester::new(
            NAME,
            json!("always"),
            [],
            [
                reject("b {} a {};", "b {}\n\n a {};", ADD, (1, 6, 1, 10)),
                reject_messages(
                    "@keyframes spin { from {} to {} }",
                    "@keyframes spin {\n\n from {}\n\n to {} }",
                    vec![ADD.into(), ADD.into()],
                ),
            ],
        )
        .test();

        Tester::new(
            NAME,
            json!(["always", { "ignore": "inside-block", "except": "inside-block" }]),
            [],
            [reject_start(
                "@media {\n\n a {} b {} } c {}",
                "@media {\n\n a {} b {} }\n\n c {}",
                ADD,
                (3, 14),
            )],
        )
        .test();
    }
}
