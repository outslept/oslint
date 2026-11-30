//! Disallows unknown animations (`no-unknown-animations`).
//!
//! # Checked Constructs
//!
//! 1. **Keyframes collection (`getDeclaredAnimations`)**: Walks all `@keyframes`
//!    and vendor-prefixed `@-<vendor>-keyframes` rules across the stylesheet
//!    (case-insensitively) and records their declared names.
//! 2. **Animation declarations (`animation` and `animation-name`)**: Extracts
//!    candidate animation name identifiers via `findAnimationName` logic,
//!    skipping function calls (`steps(...)`, `cubic-bezier(...)`, `var(...)`),
//!    numbers/dimensions (`2s`, `100ms`), and standard animation keywords
//!    (`none`, `initial`, `inherit`, `unset`, `linear`, `ease`, `both`, etc.).
//! 3. **Non-standard syntax exclusions (`isStandardSyntaxValue`)**: If a
//!    declaration value contains preprocessor variables (`$var`, `@var`) or
//!    interpolations (`#{...}`, `@{...}`), the declaration is ignored.

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        ANIMATION_NAME_KEYWORDS, ANIMATION_SHORTHAND_KEYWORDS, ValueTokenKind,
        at_rule_prelude_span, decl_value_span, ident_name, is_standard_syntax_value,
        tokenize_value,
    },
};
use oxc_css_parser::{
    Span,
    ast::{AtRule, Declaration, Statement, Stylesheet},
};
use std::collections::HashSet;

/// Formats the diagnostic message for an unknown animation name.
#[inline]
#[must_use]
pub fn rejected_message(animation_name: &str) -> String {
    format!("Unknown animation \"{animation_name}\"")
}

crate::define_stx_lint! {
    /// Report animation identifiers that have no matching keyframes in the stylesheet.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/no-unknown-animations/>
    ///
    /// Enable with `true`; there are no rule-specific options. The rule checks
    /// `animation` and `animation-name`, skipping keywords and function contents.
    /// Both `@keyframes` and vendor-prefixed `@-*-keyframes` definitions count,
    /// regardless of order. Definitions in other stylesheets are not considered.
    ///
    /// ```css
    /// .notice { animation: fade 1s ease; } /* Needs @keyframes fade */
    /// ```
    "no-unknown-animations", correctness;
    #[derive(Debug, Default, Clone)]
    pub struct NoUnknownAnimations;
}

/// Recursively collects all `@`-rules in pre-order across the stylesheet.
fn collect_at_rules<'a>(at_rules: &mut Vec<&'a AtRule<'a>>, statements: &'a [Statement<'a>]) {
    for st in statements {
        match st {
            Statement::AtRule(a) => {
                at_rules.push(a);
                if let Some(b) = &a.block {
                    collect_at_rules(at_rules, &b.statements);
                }
            }
            Statement::QualifiedRule(r) => collect_at_rules(at_rules, &r.block.statements),
            Statement::KeyframeBlock(k) => collect_at_rules(at_rules, &k.block.statements),
            _ => {}
        }
    }
}
/// Recursively collects all declarations in pre-order across the stylesheet.
fn collect_decls<'a>(decls: &mut Vec<&'a Declaration<'a>>, statements: &'a [Statement<'a>]) {
    for st in statements {
        match st {
            Statement::Declaration(d) => decls.push(d),
            Statement::QualifiedRule(r) => collect_decls(decls, &r.block.statements),
            Statement::AtRule(a) => {
                if let Some(b) = &a.block {
                    collect_decls(decls, &b.statements);
                }
            }
            Statement::KeyframeBlock(k) => collect_decls(decls, &k.block.statements),
            _ => {}
        }
    }
}

/// Matches Stylelint's `atRuleRegexes.keyframesName` (`/^(?:-\w+-)?keyframes$/i`).
#[must_use]
fn is_keyframes_at_rule_name(name: &str) -> bool {
    if name.eq_ignore_ascii_case("keyframes") {
        return true;
    }
    let Some(rest) = name.strip_prefix('-') else {
        return false;
    };
    if rest.len() <= "keyframes".len() + 1 {
        return false;
    }
    let split_idx = rest.len() - "keyframes".len();
    if !rest.is_char_boundary(split_idx) || !rest[split_idx..].eq_ignore_ascii_case("keyframes") {
        return false;
    }
    let Some(vendor) = rest[..split_idx].strip_suffix('-') else {
        return false;
    };
    !vendor.is_empty()
        && vendor
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl Rule for NoUnknownAnimations {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        let source = ctx.source;

        let mut at_rules = Vec::new();
        collect_at_rules(&mut at_rules, &stylesheet.statements);

        let mut declared = HashSet::new();
        for at_rule in &at_rules {
            if is_keyframes_at_rule_name(at_rule.name.name)
                && let Some(sp) = at_rule_prelude_span(source, at_rule)
            {
                declared.insert(
                    source[sp.start as usize..sp.end as usize]
                        .trim()
                        .to_string(),
                );
            }
        }

        let mut decls = Vec::new();
        collect_decls(&mut decls, &stylesheet.statements);

        for decl in decls {
            let Some(prop) = ident_name(&decl.name) else {
                continue;
            };
            if !prop.eq_ignore_ascii_case("animation")
                && !prop.eq_ignore_ascii_case("animation-name")
            {
                continue;
            }
            let Some(vspan) = decl_value_span(source, decl) else {
                continue;
            };

            let tokens = tokenize_value(source, vspan);
            let mut depth = 0usize;
            let mut skip_from: Option<usize> = None;
            let mut candidates: Vec<(&str, Span)> = Vec::new();

            for token in &tokens {
                match token.kind {
                    ValueTokenKind::Function => {
                        depth += 1;
                        if skip_from.is_none() {
                            skip_from = Some(depth);
                        }
                    }
                    ValueTokenKind::Other if token.raw == "(" => {
                        depth += 1;
                    }
                    ValueTokenKind::CloseParen => {
                        depth = depth.saturating_sub(1);
                        if skip_from.is_some_and(|f| depth < f) {
                            skip_from = None;
                        }
                    }
                    _ if skip_from.is_some() => {}
                    ValueTokenKind::Other
                        if token.raw.starts_with('#')
                            || token.raw.starts_with('@')
                            || !is_standard_syntax_value(token.raw) =>
                    {
                        candidates.clear();
                        break;
                    }
                    ValueTokenKind::Dimension { .. } if !is_standard_syntax_value(token.raw) => {
                        candidates.clear();
                        break;
                    }
                    ValueTokenKind::Ident => {
                        if !is_standard_syntax_value(token.raw) {
                            candidates.clear();
                            break;
                        }
                        let lower = token.raw.to_ascii_lowercase();
                        if ANIMATION_NAME_KEYWORDS.contains(&lower.as_str())
                            || ANIMATION_SHORTHAND_KEYWORDS.contains(&lower.as_str())
                        {
                            continue;
                        }
                        candidates.push((token.raw, token.span));
                    }
                    _ => {}
                }
            }

            for (raw_name, span) in candidates {
                if declared.contains(raw_name) {
                    continue;
                }
                ctx.report(self.name(), span, rejected_message(raw_name));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::rejected_message;
    use crate::tester::{Tester, reject};
    use serde_json::json;

    #[test]
    fn stylelint_default_config() {
        let pass = [
            "@keyframes foo {} a { animation-name: foo; }",
            "a { animation-name: none; }",
            "a { animation-name: NONE; }",
            "a { animation-name: initial; }",
            "a { animation-name: INITIAL; }",
            "a { animation-name: inherit; }",
            "a { animation-name: unset; }",
            "a { animation-name: foo; } @keyframes foo {}",
            "a { animation: none; }",
            "a { animation: NONE; }",
            "a { animation: 2s linear 0s infinite alternate none; }",
            "a { animation: initial; }",
            "a { animation: INITIAL; }",
            "a { animation: 2s linear 0s infinite alternate initial; }",
            "a { animation: inherit; }",
            "a { animation: 2s linear 0s infinite alternate inherit; }",
            "a { animation: unset; }",
            "a { animation: 2s linear 0s infinite alternate unset; }",
            "@keyframes foo {} a { animation: foo 2s linear; }",
            "@-webkit-keyframes foo {} a { animation: foo 2s linear; }",
            "@keyframes foo {} a { animation: foo 1s ease 0.2s 1 both; }",
            "@kEyFrAmEs foo {} a { animation: foo 2s linear; }",
            "@KEYFRAMES foo {} a { animation: foo 2s linear; }",
            "@keyframes foo {} a { animation: linear foo 2s backwards; }",
            "@keyframes foo {} a { animation: $sassy-variable 2s linear; }",
            "@keyframes foo {} a { animation: var(--custom-property) 2s linear; }",
            "@keyframes foo {} a { animation: linear 2s @lessy-lessy; }",
            "@keyframes foo {} a { animation: steps(12, end) 2s foo; }",
            "@keyframes foo {} a { animation: foo 100ms cubic-bezier(0.1, 0.7, 1.0, 0.1); }",
            "@keyframes fOo {} a { animation: fOo 100Ms CuBiC-bEzIeR(0.1, 0.7, 1.0, 0.1); }",
            "@keyframes FOO {} a { animation: FOO 100MS CUBIC-BEZIER(0.1, 0.7, 1.0, 0.1); }",
            "@keyframes foo {} a { animation: foo .1s ease .2s 1 both; }",
            "@keyframes foo {} @keyframes bar {} a { animation-name: foo, bar; }",
            "@keyframes foo {} a { animation-name: none, foo; }",
        ];
        let fail = [
            reject(
                "a { animation-name: foo; }",
                None,
                rejected_message("foo"),
                (1, 21, 1, 24),
            ),
            reject(
                "a { aNiMaTiOn-NaMe: foo; }",
                None,
                rejected_message("foo"),
                (1, 21, 1, 24),
            ),
            reject(
                "a { ANIMATION-NAME: foo; }",
                None,
                rejected_message("foo"),
                (1, 21, 1, 24),
            ),
            reject(
                "@keyframes bar {} .baz { animation-name: foo; }",
                None,
                rejected_message("foo"),
                (1, 42, 1, 45),
            ),
            reject(
                "@-webkit-keyframes bar {} .baz { animation-name: foo; }",
                None,
                rejected_message("foo"),
                (1, 50, 1, 53),
            ),
            reject(
                "@kEyFrAmEs bar {} .baz { animation-name: foo; }",
                None,
                rejected_message("foo"),
                (1, 42, 1, 45),
            ),
            reject(
                "@KEYFRAMES bar {} .baz { animation-name: foo; }",
                None,
                rejected_message("foo"),
                (1, 42, 1, 45),
            ),
            reject(
                "a { animation: baz 100ms ease-in backwards; } @keyframes bar {}",
                None,
                rejected_message("baz"),
                (1, 16, 1, 19),
            ),
            reject(
                "a { animation: bAz 100Ms EaSe-In BaCkWaRdS; } @keyframes bAr {}",
                None,
                rejected_message("bAz"),
                (1, 16, 1, 19),
            ),
            reject(
                "a { animation: BAZ 100MS EASE-IN BACKWARDS; } @keyframes BAR {}",
                None,
                rejected_message("BAZ"),
                (1, 16, 1, 19),
            ),
            reject(
                "@keyframes foo {} a { animation-name: foo, bar; }",
                None,
                rejected_message("bar"),
                (1, 44, 1, 47),
            ),
            reject(
                "@keyframes foo {} a { animation-name: none, bar; }",
                None,
                rejected_message("bar"),
                (1, 45, 1, 48),
            ),
        ];
        Tester::new("no-unknown-animations", json!([true]), pass, fail).test();
    }

    #[test]
    fn stylelint_scss_interpolation() {
        Tester::new(
            "no-unknown-animations",
            json!([true]),
            [
                "@keyframes foo {} a { animation: foo 2s linear #{0.2 * $i}s both; }",
                "a { animation: unknown_anim 2s linear #{0.2 * $i}s both; }",
            ],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn vendor_prefixes_and_nested_function_parens() {
        Tester::new(
            "no-unknown-animations",
            json!(true),
            [
                "@-moz-keyframes slide {} a { animation: slide calc((1 + 1) * 1s) linear; }",
                "@-o-keyframes fade {} a { animation-name: fade; }",
            ],
            [reject(
                "@-moz-keyframes slide {} a { animation: calc((1 + 1) * 1s) linear missing; }",
                None,
                rejected_message("missing"),
                (1, 67, 1, 74),
            )],
        )
        .test();
    }
}
