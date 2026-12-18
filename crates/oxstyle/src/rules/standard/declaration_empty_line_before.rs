//! Requires or disallows an empty line before standard declarations
//! (`declaration-empty-line-before`).
//!

//!
//! # Checked Constructs
//!
//! 1. **Standard CSS declarations**: checks empty lines before standard
//!    property declarations inside rules, at-rules, and root stylesheets,
//!    including declarations with SCSS (`#{$var}`) or Less (`@{var}`)
//!    interpolated property names.
//! 2. **Ignored constructs**:
//!    - Custom property declarations (`--*`, which are checked by
//!      `custom-property-empty-line-before`).
//!    - First node of the root stylesheet (`isFirstNodeOfRoot`).
//!    - Non-standard declarations (`$var`, `namespace.$var`, `@var`, SCSS
//!      nested properties `font: { ... }`, and Less detached rulesets/maps).

use oxc_css_parser::ast::{ComponentValue, Declaration, Statement};
use serde_json::Value;

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::{
        CssRule,
        comment_empty_line_before::{ChildKind, walk_siblings},
        custom_property_empty_line_before::EmptyLineMode,
    },
    utils::{is_single_line_string, secondary_has_flag},
};

/// Canonical rule identifier matching Stylelint's rule registry.
const NAME: &str = DeclarationEmptyLineBefore::NAME;

crate::define_oxstyle_rule! {
    /// Requires or forbids an empty line before standard declarations.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/declaration-empty-line-before>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `"always"` to require an empty line or `"never"`
    /// to forbid it. Custom properties are not checked.
    ///
    /// - `ignore` skips `after-comment`, `after-declaration`, `first-nested`,
    ///   or `inside-single-line-block` declarations.
    /// - `except` reverses the choice for `after-comment`, `after-declaration`,
    ///   `first-nested`, or `after-block` declarations.
    ///
    /// Each option accepts a string or an array of strings. Auto-fix inserts
    /// or removes the empty line.
    ///
    /// ```css
    /// a {
    ///
    ///   color: red; /* passes with "always" */
    /// }
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, require an empty line before the
    /// first declaration after custom properties, so that they stand apart.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    ///   --foo: pink;
    ///   top: 5px;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    ///   --foo: pink;
    ///
    ///   top: 5px;
    /// }
    /// ```
    "declaration-empty-line-before", style, fix = fix, short_description = "Require or disallow an empty line before declarations";
    #[derive(Debug, Clone, Copy)]
    pub struct DeclarationEmptyLineBefore {
        /// Primary mode (`"always"` or `"never"`).
        mode: EmptyLineMode,
        /// Whether `ignore: ["after-comment"]` is enabled.
        ignore_after_comment: bool,
        /// Whether `ignore: ["after-declaration"]` is enabled.
        ignore_after_declaration: bool,
        /// Whether `ignore: ["first-nested"]` is enabled.
        ignore_first_nested: bool,
        /// Whether `ignore: ["inside-single-line-block"]` is enabled.
        ignore_inside_single_line_block: bool,
        /// Whether `except: ["first-nested"]` is enabled.
        except_first_nested: bool,
        /// Whether `except: ["after-block"]` is enabled.
        except_after_block: bool,
        /// Whether `except: ["after-comment"]` is enabled.
        except_after_comment: bool,
        /// Whether `except: ["after-declaration"]` is enabled.
        except_after_declaration: bool,
    }
}

impl CssRule for DeclarationEmptyLineBefore {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let mode = match primary?.as_str()? {
            "always" => EmptyLineMode::Always,
            "never" => EmptyLineMode::Never,
            _ => return None,
        };
        let flag = |key, name| secondary_has_flag(secondary.and_then(Value::as_object), key, name);
        Some(Self {
            mode,
            ignore_after_comment: flag("ignore", "after-comment"),
            ignore_after_declaration: flag("ignore", "after-declaration"),
            ignore_first_nested: flag("ignore", "first-nested"),
            ignore_inside_single_line_block: flag("ignore", "inside-single-line-block"),
            except_first_nested: flag("except", "first-nested"),
            except_after_block: flag("except", "after-block"),
            except_after_comment: flag("except", "after-comment"),
            except_after_declaration: flag("except", "after-declaration"),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::Stylesheet(ast) = node.kind() else {
            return;
        };
        walk_siblings(ast, ctx, |siblings, ctx| {
            let child = siblings.current();
            let ChildKind::Statement(Statement::Declaration(decl)) = child.kind else {
                return;
            };
            if !is_standard_property(ctx, decl) {
                return;
            }
            if let Some((parent, block)) = siblings.parent {
                if self.ignore_inside_single_line_block && is_single_line_string(ctx.slice(block)) {
                    return;
                }
                if matches!(
                    parent,
                    Statement::UnknownQualifiedRule(_) | Statement::LessMixinDefinition(_)
                ) {
                    let header = ctx.slice_range(parent.span().start, block.start).trim_end();
                    if (header.ends_with(':') && !header.starts_with("--"))
                        || (header.starts_with('#') && header.ends_with("()"))
                    {
                        return;
                    }
                }
            } else if self.ignore_inside_single_line_block && is_single_line_string(ctx.source) {
                return;
            }
            let first_nested = (self.ignore_first_nested || self.except_first_nested)
                && siblings.first_nested(ctx);
            let after_comment = (self.ignore_after_comment || self.except_after_comment)
                && siblings.after_comment(ctx, false);
            let after_declaration = (self.ignore_after_declaration
                || self.except_after_declaration)
                && matches!(
                    siblings.previous_non_shared(ctx).map(|prev| prev.kind),
                    Some(ChildKind::Statement(Statement::Declaration(prev))) if is_standard_property(ctx, prev)
                );
            if (self.ignore_first_nested && first_nested)
                || (self.ignore_after_comment && after_comment)
                || (self.ignore_after_declaration && after_declaration)
            {
                return;
            }
            let after_block = self.except_after_block
                && siblings.previous().is_some_and(|prev| {
                    prev.kind.is_rule()
                        || matches!(
                            prev.kind,
                            ChildKind::Statement(
                                Statement::AtRule(_)
                                    | Statement::SassIfAtRule(_)
                                    | Statement::UnknownSassAtRule(_)
                            )
                        )
                });
            let except = (self.except_first_nested && first_nested)
                || (self.except_after_comment && after_comment)
                || (self.except_after_declaration && after_declaration)
                || after_block;
            siblings.check_gap(
                ctx,
                NAME,
                "declaration",
                child.span,
                (self.mode == EmptyLineMode::Always) != except,
            );
        });
    }
}

crate::impl_rule_runner!(DeclarationEmptyLineBefore, run = [Stylesheet]);

/// Returns `true` when `decl` is a standard (non-custom, non-preprocessor-variable) property declaration.
#[inline]
fn is_standard_property(ctx: &LintContext<'_>, decl: &Declaration<'_>) -> bool {
    let prop = ctx.slice(decl.name.span());
    !prop.starts_with("--")
        && !prop.starts_with('$')
        && !prop.contains(".$")
        && (!prop.starts_with('@') || prop.starts_with("@{"))
        && !matches!(
            decl.value.last(),
            Some(ComponentValue::SassNestingDeclaration(_))
        )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::NAME;
    use crate::tester::{
        Tester, reject, reject_edit_warnings, reject_messages, reject_start, reject_warnings,
    };

    const ADD: &str = "Expected empty line before declaration";
    const REMOVE: &str = "Expected no empty line before declaration";

    #[test]
    fn stylelint_always() {
        let pass = vec![
            "a {\n\n  color: pink;\n}",
            "a {\r\n\r\n  color: pink;\r\n}",
            "a {\n\n  color: pink;\n\n  background: orange;\n}",
            "a {\r\n\r\n  color: pink;\r\n\r\n  background: orange;\r\n}",
            "a {\n\n color: red;\n \t\n background: blue\n}",
            "a {\n  --custom-prop: value;\n\n  color: pink;\n}",
            "a {\r\n --x: red;\r\n\r\n color: var(--x);\r\n}",
            "a {\n  --custom-prop: value;\n  --custom-prop-2: value;\n}",
            "a { --tokens: { x: '}' }; }",
        ];

        let fail = vec![
            reject(
                "a { top: 15px; }",
                "a {\n\n top: 15px; }",
                ADD,
                (1, 5, 1, 15),
            )
            .with_edit_info(0, (4, 4, "\n\n ")),
            reject("a { top: 15px }", "a {\n\n top: 15px }", ADD, (1, 5, 1, 14))
                .with_edit_info(0, (4, 4, "\n\n ")),
            reject_messages(
                "a { top: 15px /* keep */; width: 0 }",
                "a {\n\n top: 15px /* keep */;\n\n width: 0 }",
                vec![ADD.into(), ADD.into()],
            ),
            reject(
                "a {\n  color: pink;\n}",
                "a {\n\n  color: pink;\n}",
                ADD,
                (2, 3, 2, 15),
            )
            .with_edit_info(0, (3, 3, "\n")),
            reject(
                "a {\r\n  color: pink;\r\n}",
                "a {\r\n\r\n  color: pink;\r\n}",
                ADD,
                (2, 3, 2, 15),
            )
            .with_edit_info(0, (3, 3, "\r\n")),
            reject(
                "a {\n\n  color: pink;\n  background: orange;\n}",
                "a {\n\n  color: pink;\n\n  background: orange;\n}",
                ADD,
                (4, 3, 4, 22),
            )
            .with_edit_info(0, (19, 19, "\n")),
            reject(
                "a {\r\n\r\n  color: pink;\r\n  background: orange;\r\n}",
                "a {\r\n\r\n  color: pink;\r\n\r\n  background: orange;\r\n}",
                ADD,
                (4, 3, 4, 22),
            )
            .with_edit_info(0, (22, 22, "\r\n")),
            reject_start(
                "a {\n\n top: 15px; \n bottom: 5px; }",
                "a {\n\n top: 15px; \n\n bottom: 5px; }",
                ADD,
                (4, 2),
            ),
            reject_start(
                "a {\n /* label */\n\tcolor: red\n}",
                "a {\n /* label */\n\n\tcolor: red\n}",
                ADD,
                (3, 2),
            ),
            reject_start(
                "a {\r\n /* label */\r\n\tcolor: red\r\n}",
                "a {\r\n /* label */\r\n\r\n\tcolor: red\r\n}",
                ADD,
                (3, 2),
            ),
            reject_start(
                "@keyframes spin {\n to {\n  opacity: 0\n }\n}",
                "@keyframes spin {\n to {\n\n  opacity: 0\n }\n}",
                ADD,
                (3, 3),
            ),
            reject_warnings(
                "@keyframes a {\n  from {\n    color: pink;\n  }\n  to {\n    color: orange;\n  }\n}",
                "@keyframes a {\n  from {\n\n    color: pink;\n  }\n  to {\n\n    color: orange;\n  }\n}",
                vec![
                    (ADD.to_string(), (3, 5, 3, 17)),
                    (ADD.to_string(), (6, 5, 6, 19)),
                ],
            ),
        ];

        Tester::new(NAME, json!("always"), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_never() {
        let pass = vec![
            "a { color: red; width: 0 }",
            "a {\n  color: pink;\n}",
            "a {\r\n  color: pink;\r\n}",
            "a {\n  color: pink;\n  background: orange;\n}",
            "a {\r\n  color: pink;\r\n  background: orange;\r\n}",
            "a {\n\n --x: 0;\n color: red }",
            "a {\r\n\r\n  --custom-prop: value;\r\n  color: pink;\r\n}",
            "a {\n  /* comment */\n  color: pink;\n\n  /* comment */\n  background: orange;\n}",
        ];

        let fail = vec![
            reject_start("a {\n\n top: 15px; }", "a {\n top: 15px; }", REMOVE, (3, 2)),
            reject(
                "a {\r\n\r\n  color: pink;\r\n}",
                "a {\r\n  color: pink;\r\n}",
                REMOVE,
                (3, 3, 3, 15),
            )
            .with_edit_info(0, (5, 7, "")),
            reject(
                "a {\n  color: pink;\n\n  background: orange;\n}",
                "a {\n  color: pink;\n  background: orange;\n}",
                REMOVE,
                (4, 3, 4, 22),
            )
            .with_edit_info(0, (19, 20, "")),
            reject(
                "a {\n  color: pink; /* comment */\n\n  background: orange;\n}",
                "a {\n  color: pink; /* comment */\n  background: orange;\n}",
                REMOVE,
                (4, 3, 4, 22),
            ),
            reject_start(
                "a { color: red; /* keep */ \r\n  \t\n\n\tbackground: blue\n}",
                "a { color: red; /* keep */ \r\n\tbackground: blue\n}",
                REMOVE,
                (4, 2),
            ),
        ];

        Tester::new(NAME, json!("never"), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn fixes_in_the_same_block_only_report_one_edit_info() {
        // Stylelint uses `decl.parent` as the fix node, so the second report in
        // the same block overlaps and has no computed edit info.
        let fail = vec![reject_edit_warnings(
            "a { bottom: 12px; top: 17px }",
            vec![
                (ADD.to_string(), (1, 5, 1, 18), Some((2, 3, "{\n\n"))),
                (ADD.to_string(), (1, 19, 1, 28), None),
            ],
        )];
        Tester::new(NAME, json!("always"), [], fail)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn spacing_interpolated_and_preprocessor_properties() {
        Tester::new(
            NAME,
            json!("always"),
            [
                "a {\n  $var: 15px;\n}",
                "a {\n  namespace.$var: 15px;\n}",
                "a {\n  font: {\n    size: 15px;\n  }\n}",
                "a {\n  margin: 0 {\n    left: 15px;\n  }\n}",
            ],
            [reject_start(
                "a { #{var}: 15px; }",
                "a {\n\n #{var}: 15px; }",
                ADD,
                (1, 5),
            )],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();

        Tester::new(
            NAME,
            json!("always"),
            [
                "a {\n  @var: 15px;\n}",
                "a {\n  #my-map() {\n    background: red;\n  }\n}",
            ],
            [reject_start(
                "a { @{var}: 15px; }",
                "a {\n\n @{var}: 15px; }",
                ADD,
                (1, 5),
            )],
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_ignore_options() {
        // ignore: ["after-comment"]
        Tester::new(
            NAME,
            json!(["always", { "ignore": ["after-comment"] }]),
            [
                "a {\n  /* comment */\n  color: pink;\n}",
                "a {\r\n  /* comment */\r\n  color: pink;\r\n}",
                "a {\n  /* comment */\n\n  color: pink;\n}",
            ],
            [
                reject(
                    "a {\n  color: pink;\n}",
                    "a {\n\n  color: pink;\n}",
                    ADD,
                    (2, 3, 2, 15),
                ),
                reject_start(
                    "a {\n /* note */ top: 15px; }",
                    "a {\n /* note */\n\n top: 15px; }",
                    ADD,
                    (2, 13),
                ),
            ],
        )
        .with_fix(true)
        .test();

        // ignore: ["after-declaration"]
        Tester::new(
            NAME,
            json!(["always", { "ignore": ["after-declaration"] }]),
            [
                "a {\n\n  color: pink;\n  background: orange;\n}",
                "a {\n\n  color: pink;\n\n  background: orange;\n}",
                "a {\n\n  color: pink; /* comment */\n  background: orange;\n}",
                "a {\n\n  color: pink; /* comment */\n\n  background: orange;\n}",
            ],
            [
                reject(
                    "a {\n  --custom-prop: value;\n  color: pink;\n}",
                    "a {\n  --custom-prop: value;\n\n  color: pink;\n}",
                    ADD,
                    (3, 3, 3, 15),
                ),
                reject(
                    "a {\n  --custom-prop: value; /* comment */\n  color: pink;\n}",
                    "a {\n  --custom-prop: value; /* comment */\n\n  color: pink;\n}",
                    ADD,
                    (3, 3, 3, 15),
                ),
                reject_warnings(
                    "a {\n  color: pink;\n  /* comment */\n  background: orange;\n}",
                    "a {\n\n  color: pink;\n  /* comment */\n\n  background: orange;\n}",
                    vec![
                        (ADD.to_string(), (2, 3, 2, 15)),
                        (ADD.to_string(), (4, 3, 4, 22)),
                    ],
                ),
            ],
        )
        .with_fix(true)
        .test();

        // ignore: ["first-nested"]
        Tester::new(
            NAME,
            json!(["always", { "ignore": ["first-nested"] }]),
            [
                "a {\n  color: pink;\n}",
                "a {\r\n  color: pink;\r\n}",
                "a { /* comment */\n  color: pink;\n}",
                "a {\n\n  color: pink;\n}",
                "a {\r\n\r\n  color: pink;\r\n}",
            ],
            [
                reject(
                    "a {\n  color: pink;\n  background: orange;\n}",
                    "a {\n  color: pink;\n\n  background: orange;\n}",
                    ADD,
                    (3, 3, 3, 22),
                ),
                reject(
                    "a {\n  /* comment */\n  color: pink;\n}",
                    "a {\n  /* comment */\n\n  color: pink;\n}",
                    ADD,
                    (3, 3, 3, 15),
                ),
            ],
        )
        .with_fix(true)
        .test();

        // ignore: ["inside-single-line-block"]
        Tester::new(
            NAME,
            json!(["always", { "ignore": ["inside-single-line-block"] }]),
            [
                "a { color: pink; }",
                "a { color: pink; background: orange; }",
            ],
            [
                reject(
                    "a {\n  color: pink;\n}",
                    "a {\n\n  color: pink;\n}",
                    ADD,
                    (2, 3, 2, 15),
                ),
                reject(
                    "a { color: pink;\n}",
                    "a {\n\n color: pink;\n}",
                    ADD,
                    (1, 5, 1, 17),
                ),
                reject(
                    "a {\n color: pink; }",
                    "a {\n\n color: pink; }",
                    ADD,
                    (2, 2, 2, 14),
                ),
            ],
        )
        .with_fix(true)
        .test();

        // Combined ignore options
        Tester::new(
            NAME,
            json!(["always", {
                "ignore": ["after-comment", "after-declaration", "first-nested", "inside-single-line-block"]
            }]),
            [
                "a { top: 15px; width: 0 }",
                "a { /* attached */\n top: 15px; /* trailing */\n width: 0 }",
                "a {\n /* note */\n top: 15px; }",
            ],
            [
                reject_start(
                    "a {\n /* note */ top: 15px; }",
                    "a {\n /* note */\n\n top: 15px; }",
                    ADD,
                    (2, 13),
                ),
                reject_start(
                    "a {\n --x: 0;\n width: 0 }",
                    "a {\n --x: 0;\n\n width: 0 }",
                    ADD,
                    (3, 2),
                ),
            ],
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_except_options() {
        // always + except: ["first-nested"]
        Tester::new(
            NAME,
            json!(["always", { "except": ["first-nested"] }]),
            [
                "a {\n  color: pink;\n}",
                "a {\r\n  color: pink;\r\n}",
                "a { /* comment */\n  color: pink;\n}",
                "a {\r\n\r\n  --custom-prop: value;\r\n\r\n  color: pink;\r\n}",
            ],
            [
                reject(
                    "a {\n\n  color: pink;\n}",
                    "a {\n  color: pink;\n}",
                    REMOVE,
                    (3, 3, 3, 15),
                ),
                reject(
                    "a { /* comment */\n\n  color: pink;\n}",
                    "a { /* comment */\n  color: pink;\n}",
                    REMOVE,
                    (3, 3, 3, 15),
                ),
                reject(
                    "a {\n  /* comment */\n  color: pink;\n}",
                    "a {\n  /* comment */\n\n  color: pink;\n}",
                    ADD,
                    (3, 3, 3, 15),
                ),
            ],
        )
        .with_fix(true)
        .test();

        // always + except: ["after-comment"]
        Tester::new(
            NAME,
            json!(["always", { "except": ["after-comment"] }]),
            [
                "a {\n\n  color: pink;\n}",
                "a {\n  /* comment */\n  color: pink;\n}",
                "a {\r\n  /* comment */\r\n  color: pink;\r\n}",
                "a {\n\n  color: pink; /* comment */\n\n  background: orange;\n}",
            ],
            [
                reject(
                    "a {\n  color: pink;\n}",
                    "a {\n\n  color: pink;\n}",
                    ADD,
                    (2, 3, 2, 15),
                ),
                reject(
                    "a {\n  /* comment */\n\n  color: pink;\n}",
                    "a {\n  /* comment */\n  color: pink;\n}",
                    REMOVE,
                    (4, 3, 4, 15),
                ),
                reject(
                    "a {\r\n  /* comment */\r\n\r\n  color: pink;\r\n}",
                    "a {\r\n  /* comment */\r\n  color: pink;\r\n}",
                    REMOVE,
                    (4, 3, 4, 15),
                ),
                reject_warnings(
                    "a {\n  color: pink; /* comment */\n  background: orange;\n}",
                    "a {\n\n  color: pink; /* comment */\n\n  background: orange;\n}",
                    vec![
                        (ADD.to_string(), (2, 3, 2, 15)),
                        (ADD.to_string(), (3, 3, 3, 22)),
                    ],
                ),
            ],
        )
        .with_fix(true)
        .test();

        // always + except: ["after-declaration"]
        Tester::new(
            NAME,
            json!(["always", { "except": ["after-declaration"] }]),
            [
                "a {\n\n  color: pink;\n  background: orange;\n}",
                "a {\n\n  color: pink; /* comment */\n  background: orange;\n}",
                "a {\n\n  color: pink;\n  /* comment */\n\n  background: orange;\n}",
                "a {\n  --custom-prop: value;\n\n  color: pink;\n}",
                "a {\r\n  --custom-prop: value;\r\n\r\n  color: pink;\r\n}",
                "a {\n  --custom-prop: value; /* comment */\n\n  color: pink;\n}",
            ],
            [
                reject(
                    "a {\n\n  color: pink;\n\n  background: orange;\n}",
                    "a {\n\n  color: pink;\n  background: orange;\n}",
                    REMOVE,
                    (5, 3, 5, 22),
                ),
                reject(
                    "a {\n  --custom-prop: value;\n  color: pink;\n}",
                    "a {\n  --custom-prop: value;\n\n  color: pink;\n}",
                    ADD,
                    (3, 3, 3, 15),
                ),
                reject(
                    "a {\n  --custom-prop: value; /* comment */\n  color: pink;\n}",
                    "a {\n  --custom-prop: value; /* comment */\n\n  color: pink;\n}",
                    ADD,
                    (3, 3, 3, 15),
                ),
            ],
        )
        .with_fix(true)
        .test();

        // never + except: ["first-nested"]
        Tester::new(
            NAME,
            json!(["never", { "except": ["first-nested"] }]),
            [
                "a {\n\n  color: pink;\n}",
                "a {\r\n\r\n  color: pink;\r\n}",
                "a { /* comment */\n\n  color: pink;\n}",
                "a {\n\n  --custom-prop: value;\n  color: pink;\n}",
            ],
            [
                reject(
                    "a {\n  color: pink;\n}",
                    "a {\n\n  color: pink;\n}",
                    ADD,
                    (2, 3, 2, 15),
                ),
                reject(
                    "a { /* comment */\n  color: pink;\n}",
                    "a { /* comment */\n\n  color: pink;\n}",
                    ADD,
                    (2, 3, 2, 15),
                ),
                reject(
                    "a {\n  /* comment */\n\n  color: pink;\n}",
                    "a {\n  /* comment */\n  color: pink;\n}",
                    REMOVE,
                    (4, 3, 4, 15),
                ),
            ],
        )
        .with_fix(true)
        .test();

        // never + except: ["after-comment"]
        Tester::new(
            NAME,
            json!(["never", { "except": ["after-comment"] }]),
            [
                "a {\n  color: pink;\n}",
                "a {\n  /* comment */\n\n  color: pink;\n}",
                "a {\r\n  /* comment */\r\n\r\n  color: pink;\r\n}",
                "a {\n  color: pink; /* comment */\n  background: orange;\n}",
            ],
            [
                reject(
                    "a {\n\n  color: pink;\n}",
                    "a {\n  color: pink;\n}",
                    REMOVE,
                    (3, 3, 3, 15),
                ),
                reject(
                    "a {\n  /* comment */\n  color: pink;\n}",
                    "a {\n  /* comment */\n\n  color: pink;\n}",
                    ADD,
                    (3, 3, 3, 15),
                ),
                reject(
                    "a {\r\n  /* comment */\r\n  color: pink;\r\n}",
                    "a {\r\n  /* comment */\r\n\r\n  color: pink;\r\n}",
                    ADD,
                    (3, 3, 3, 15),
                ),
                reject(
                    "a {\n  color: pink; /* comment */\n\n  background: orange;\n}",
                    "a {\n  color: pink; /* comment */\n  background: orange;\n}",
                    REMOVE,
                    (4, 3, 4, 22),
                ),
            ],
        )
        .with_fix(true)
        .test();

        // never + except: ["after-declaration"]
        Tester::new(
            NAME,
            json!(["never", { "except": ["after-declaration"] }]),
            [
                "a {\n  color: pink;\n\n  background: orange;\n}",
                "a {\n  color: pink; /* comment */\n\n  background: orange;\n}",
                "a {\n  color: pink;\n  /* comment */\n  background: orange;\n}",
                "a {\n  --custom-prop: value;\n  color: pink;\n}",
                "a {\r\n  --custom-prop: value;\r\n  color: pink;\r\n}",
                "a {\n  --custom-prop: value; /* comment */\n  color: pink;\n}",
            ],
            [
                reject(
                    "a {\n  color: pink;\n  background: orange;\n}",
                    "a {\n  color: pink;\n\n  background: orange;\n}",
                    ADD,
                    (3, 3, 3, 22),
                ),
                reject(
                    "a {\n  --custom-prop: value;\n\n  color: pink;\n}",
                    "a {\n  --custom-prop: value;\n  color: pink;\n}",
                    REMOVE,
                    (4, 3, 4, 15),
                ),
                reject(
                    "a {\n  --custom-prop: value; /* comment */\n\n  color: pink;\n}",
                    "a {\n  --custom-prop: value; /* comment */\n  color: pink;\n}",
                    REMOVE,
                    (4, 3, 4, 15),
                ),
            ],
        )
        .with_fix(true)
        .test();

        // never + except: ["after-block", "after-comment", "after-declaration", "first-nested"]
        Tester::new(
            NAME,
            json!(["never", {"except": ["after-block", "after-comment", "after-declaration", "first-nested"]}]),
            [
                "a { b {} /* trailing */\n color: red }",
                "a {\n /* note */ color: red }",
            ],
            [
                reject_messages(
                    "a {\n top: 15px; /* trailing */\n width: 0 }",
                    "a {\n\n top: 15px; /* trailing */\n\n width: 0 }",
                    vec![ADD.into(), ADD.into()],
                ),
                reject_start(
                    "a { @include mixin; color: red }",
                    "a { @include mixin;\n\n color: red }",
                    ADD,
                    (1, 21),
                ),
                reject_start("a { b {}\n color: red }", "a { b {}\n\n color: red }", ADD, (2, 2)),
                reject_start(
                    "a {\n /* note */\n color: red }",
                    "a {\n /* note */\n\n color: red }",
                    ADD,
                    (3, 2),
                ),
            ],
        )
        .with_fix(true)
        .test();

        Tester::new(
            NAME,
            json!(["never", {"ignore": "first-nested", "except": "first-nested"}]),
            ["a { color: red }"],
            [],
        )
        .test();
    }
}
