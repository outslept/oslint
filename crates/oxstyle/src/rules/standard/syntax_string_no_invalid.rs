use crate::{
    context::LintContext,
    utils::{ValueTokenKind, decl_value_span, ident_name, tokenize_value},
};
use oxc_css_parser::{
    Allocator, ParserBuilder, Span, Syntax,
    ast::{AtRule, SimpleBlock, Statement, Stylesheet},
};

const SYNTAX_TYPE_NAMES: &[&str] = &[
    "angle",
    "color",
    "custom-ident",
    "image",
    "integer",
    "length",
    "length-percentage",
    "number",
    "percentage",
    "resolution",
    "string",
    "time",
    "url",
    "transform-function",
];

fn valid_syntax(value: &str) -> bool {
    let value = value.trim();
    if value == "*" || value.contains('\\') {
        return true;
    }
    if value.is_empty() || value.contains("||") {
        return false;
    }
    value.split('|').all(valid_component)
}

fn valid_component(component: &str) -> bool {
    let component = component.trim();
    if component.is_empty() {
        return false;
    }
    let (name, multiplier, is_type) = if let Some(start) = component.strip_prefix('<') {
        let Some(end) = start.find('>') else {
            return false;
        };
        let name = &start[..end];
        let suffix = start[end + 1..].trim();
        let multiplier = if suffix.is_empty() {
            None
        } else if suffix == "#" || suffix == "+" {
            Some(suffix)
        } else {
            return false;
        };
        (name, multiplier, true)
    } else if let Some(stripped) = component
        .strip_suffix('#')
        .or_else(|| component.strip_suffix('+'))
    {
        let mult = &component[stripped.len()..];
        (stripped.trim_end(), Some(mult), false)
    } else {
        (component, None, false)
    };

    if name.is_empty()
        || name
            .chars()
            .any(|ch| matches!(ch, '<' | '>' | '#' | '+' | '*' | '\'' | '"'))
    {
        return false;
    }

    if is_type {
        if name.eq_ignore_ascii_case("transform-list") {
            return multiplier.is_none();
        }
        SYNTAX_TYPE_NAMES
            .iter()
            .any(|ty| ty.eq_ignore_ascii_case(name))
    } else {
        let mut chars = name.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        (first.is_ascii_alphabetic() || matches!(first, '-' | '_') || !first.is_ascii())
            && chars
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') || !ch.is_ascii())
    }
}

crate::define_oxstyle_rule! {
    /// Reports invalid syntax strings in `@property` registrations.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/syntax-string-no-invalid>
    ///
    /// ### What it does
    ///
    /// Set to `true`. Only checks quoted `syntax` descriptor values, not whether the
    /// registration is otherwise complete. Accepts `*`, known type names and literal
    /// identifiers, with `|` alternatives and supported `+` and `#` multipliers.
    /// Does not fix violations.
    ///
    /// Example: `@property --foo { syntax: "<length> | <foo>" }` is reported for `<foo>`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid custom properties that never register. An invalid syntax string
    /// [invalidates the whole `@property` rule](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/At-rules/@property/syntax).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @property --foo {
    ///   syntax: "<bar>";
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @property --foo {
    ///   syntax: "<color>";
    /// }
    /// ```
    "syntax-string-no-invalid", correctness;
    #[derive(Debug, Default, Clone)]
    pub struct SyntaxStringNoInvalid;
}

impl SyntaxStringNoInvalid {
    fn check_block(&self, block: &SimpleBlock<'_>, offset: u32, ctx: &mut LintContext<'_>) {
        let source = &ctx.source[offset as usize..];
        for st in block.statements {
            let Statement::Declaration(decl) = st else {
                continue;
            };
            let Some(prop) = ident_name(&decl.name) else {
                continue;
            };
            if !prop.eq_ignore_ascii_case("syntax") {
                continue;
            }
            let Some(vspan) = decl_value_span(source, decl) else {
                continue;
            };
            for token in crate::utils::value_tokens(source, vspan) {
                if token.kind != ValueTokenKind::String {
                    continue;
                }
                let raw = token.raw;
                if raw.len() < 2 {
                    continue;
                }
                let inner = &raw[1..raw.len() - 1];
                if valid_syntax(inner) {
                    continue;
                }
                ctx.report(
                    Self::NAME,
                    Span {
                        start: offset + token.span.start,
                        end: offset + token.span.end,
                    },
                    format!("Invalid syntax string \"{inner}\""),
                );
            }
        }
    }
}

impl crate::rules::CssRule for SyntaxStringNoInvalid {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        Some(SyntaxStringNoInvalid)
    }
    fn run_once<'a>(&self, ctx: &mut crate::lint::context::LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
    }

    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::AtRule(at_rule) = node.kind() else {
            return;
        };
        self.check_at_rule(at_rule, ctx);
    }
}

crate::impl_rule_runner!(SyntaxStringNoInvalid, both = [AtRule]);

impl SyntaxStringNoInvalid {
    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if ctx
            .slice(at_rule.name.span)
            .eq_ignore_ascii_case("property")
            && let Some(block) = &at_rule.block
        {
            self.check_block(block, 0, ctx);
        }
    }

    fn check_stylesheet<'a>(&self, ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        if !ast.statements.is_empty() || ctx.syntax != Syntax::Css || !source.contains('@') {
            return;
        }
        let tokens = tokenize_value(
            source,
            Span {
                start: 0,
                end: source.len() as u32,
            },
        );
        let mut i = 0;
        while let Some(pair) = tokens.get(i..i + 2) {
            if pair[0].raw.eq_ignore_ascii_case("@property")
                && pair[1].raw == "{"
                && (i == 0 || matches!(tokens[i - 1].raw, "{" | "}" | ";"))
            {
                let start = pair[1].span.start;
                let allocator = Allocator::default();
                let mut parser = ParserBuilder::new(&allocator, &source[start as usize..]).build();
                let Ok(block) = parser.parse::<SimpleBlock>() else {
                    break;
                };
                self.check_block(&block, start, ctx);
                i += tokens[i..].partition_point(|token| token.span.start < start + block.span.end);
            } else {
                i += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::Config,
        project::pass::lint_once,
        tester::{Tester, reject},
    };
    use serde_json::json;

    fn rejected(syntax: &str) -> String {
        format!("Invalid syntax string \"{syntax}\"")
    }

    #[test]
    fn stylelint_test_suite_verbatim() {
        let config =
            Config::from_json_str(r#"{"rules":{"syntax-string-no-invalid":true}}"#).unwrap();
        let rules = crate::rules::build_rule_set(config.rules());

        let accept = [
            "@property {}",
            "@foo { syntax: \"<bar>\"; }",
            "@property { syntax: \"<color>\"; }",
            "@property { syntax: \"<length> | <percentage>\"; }",
            "@property { syntax: \"<color>+\"; }",
            "@property { syntax: \"<length>#\"; }",
            "@property { syntax: \"<length> | <color># | <percentage>\"; }",
            "@property { syntax: \"small | medium | large\"; }",
            "@property { syntax: \"<length> | auto\"; }",
            "@property { syntax: \"foo | <color>\"; }",
            "@property { syntax: \"<length> | <color>#\"; }",
            "@property { syntax: \"*\"; }",
        ];
        for code in accept {
            let pass = lint_once(code, Syntax::Css, &rules, false);
            assert!(
                pass.warnings.is_empty(),
                "Expected no warnings for `{code}`, got {:?}",
                pass.warnings
            );
        }

        let reject_cases = [
            (
                "@property { syntax: \"<alpha-value>\" }",
                "<alpha-value>",
                (1, 21, 1, 36),
            ),
            ("@property { syntax: \"<foo>\" }", "<foo>", (1, 21, 1, 28)),
            (
                "@property { syntax: \"<length> | <foo>\" }",
                "<length> | <foo>",
                (1, 21, 1, 39),
            ),
            (
                "@property { syntax: \"<alpha-value>+\" }",
                "<alpha-value>+",
                (1, 21, 1, 37),
            ),
            (
                "@property { syntax: \"<foo> | <bar>\" }",
                "<foo> | <bar>",
                (1, 21, 1, 36),
            ),
            (
                "@property { syntax: \"<length> || <color>\"; }",
                "<length> || <color>",
                (1, 21, 1, 42),
            ),
            (
                "@property { syntax: \"<length>*\"; }",
                "<length>*",
                (1, 21, 1, 32),
            ),
        ];
        for (code, inner, expected_span) in reject_cases {
            let pass = lint_once(code, Syntax::Css, &rules, false);
            let [warning] = pass.warnings.as_slice() else {
                panic!("Expected 1 warning for `{code}`, got {:?}", pass.warnings);
            };
            assert_eq!(
                warning.text,
                format!("{} (syntax-string-no-invalid)", rejected(inner))
            );
            assert_eq!(
                (
                    warning.line,
                    warning.column,
                    warning.end_line,
                    warning.end_column
                ),
                expected_span,
                "Span mismatch for `{code}`"
            );
        }
    }

    #[test]
    fn checks_the_block_when_the_property_name_is_missing() {
        let config =
            Config::from_json_str(r#"{"rules":{"syntax-string-no-invalid":true}}"#).unwrap();
        let code = "/* @property { syntax: '<foo>'; } */\na { content: '@property { syntax: x }'; }\n@PROPERTY /* name missing */ { syntax: '<length> | <foo>'; }\n@property { syntax: '<color>'; }";
        let pass = lint_once(
            code,
            Syntax::Css,
            &crate::rules::build_rule_set(config.rules()),
            false,
        );
        assert!(pass.parse_error.is_some());
        let [warning] = pass.warnings.as_slice() else {
            panic!("Expected one warning, got {:?}", pass.warnings);
        };
        assert_eq!(
            warning.text,
            "Invalid syntax string \"<length> | <foo>\" (syntax-string-no-invalid)"
        );
        assert_eq!(
            (
                warning.line,
                warning.column,
                warning.end_line,
                warning.end_column
            ),
            (3, 40, 3, 58)
        );
    }

    #[test]
    fn default_config() {
        let pass = vec![
            "@property --foo {}",
            "@foo { syntax: \"<bar>\"; }",
            "@property --foo { syntax: \"<color>\"; }",
            "@property --foo { syntax: \"<length> | <percentage>\"; }",
            "@property --foo { syntax: \"<color>+\"; }",
            "@property --foo { syntax: \"<length>#\"; }",
            "@property --foo { syntax: \"<length> | <color># | <percentage>\"; }",
            "@property --foo { syntax: \"small | medium | large\"; }",
            "@property --foo { syntax: \"<length> | auto\"; }",
            "@property --foo { syntax: \"foo | <color>\"; }",
            "@property --foo { syntax: \"<length> | <color>#\"; }",
            "@property --foo { syntax: \"<transform-list>\"; }",
            "@property --foo { syntax: \"*\"; }",
        ];
        let fail = vec![
            reject(
                "@property --foo { syntax: \"<alpha-value>\" }",
                None,
                rejected("<alpha-value>"),
                (1, 27, 1, 42),
            ),
            reject(
                "@property --foo { syntax: \"<foo>\" }",
                None,
                rejected("<foo>"),
                (1, 27, 1, 34),
            ),
            reject(
                "@property --foo { syntax: \"<length> | <foo>\" }",
                None,
                rejected("<length> | <foo>"),
                (1, 27, 1, 45),
            ),
            reject(
                "@property --foo { syntax: \"<alpha-value>+\" }",
                None,
                rejected("<alpha-value>+"),
                (1, 27, 1, 43),
            ),
            reject(
                "@property --foo { syntax: \"<foo> | <bar>\" }",
                None,
                rejected("<foo> | <bar>"),
                (1, 27, 1, 42),
            ),
            reject(
                "@property --foo { syntax: \"<length> || <color>\"; }",
                None,
                rejected("<length> || <color>"),
                (1, 27, 1, 48),
            ),
            reject(
                "@property --foo { syntax: \"<length>*\"; }",
                None,
                rejected("<length>*"),
                (1, 27, 1, 38),
            ),
            reject(
                "@property --foo { syntax: \"small |\" }",
                None,
                rejected("small |"),
                (1, 27, 1, 36),
            ),
        ];
        Tester::new("syntax-string-no-invalid", json!(true), &pass, &fail).test();
    }
}
