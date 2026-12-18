use crate::context::LintContext;
use crate::lint::semantic::{AstKind, AstNode};
use crate::rules::CssRule;
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Disallow `!important` within declarations.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/declaration-no-important>
    ///
    /// ### What it does
    ///
    /// Reports the `!important` annotation of a declaration. The reported
    /// span runs from `!` to the end of `important`; the annotation is
    /// matched case-insensitively and may contain whitespace after `!`.
    ///
    /// ### Why is this bad?
    ///
    /// `!important` breaks the natural cascade and can only be overridden by
    /// another `!important`.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: pink !important; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: pink; }
    /// ```
    "declaration-no-important", restriction,
    short_description = "Disallow !important within declarations.";
    #[derive(Debug, Clone)]
    pub struct DeclarationNoImportant {}
}

pub const REJECTED_MSG: &str = "Disallowed !important";

impl CssRule for DeclarationNoImportant {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self {})
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        if let Some(important) = &decl.important {
            ctx.report(Self::NAME, important.span, REJECTED_MSG);
        }
    }
}

crate::impl_rule_runner!(DeclarationNoImportant, run = [Declaration]);

#[cfg(test)]
mod tests {
    use super::{DeclarationNoImportant, REJECTED_MSG};
    use crate::tester::{Tester, reject};
    use serde_json::json;

    const RULE_NAME: &str = DeclarationNoImportant::NAME;

    #[test]
    fn stylelint_default_config() {
        let pass = ["a { color: pink; }"];
        let fail = [
            reject(
                "a { color: pink !important; }",
                None,
                REJECTED_MSG,
                (1, 17, 1, 27),
            ),
            reject(
                "a { color: pink ! important; }",
                None,
                REJECTED_MSG,
                (1, 17, 1, 28),
            ),
            reject(
                "a { color: pink!important; }",
                None,
                REJECTED_MSG,
                (1, 16, 1, 26),
            ),
        ];
        Tester::new(RULE_NAME, json!([true]), pass, fail).test();
    }
}
