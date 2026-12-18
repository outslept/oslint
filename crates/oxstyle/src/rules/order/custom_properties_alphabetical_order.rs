//! Specifies the alphabetical order of custom properties
//! (`order/custom-properties-alphabetical-order`).

use std::borrow::Cow;

use serde_json::Value;

use super::common::{
    ChildKind, Container, ascii_lowercase_cow, collect_containers, has_children,
    is_allowed_to_process,
};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Specify the alphabetical order of custom properties within declaration blocks.
    ///
    /// Reference: <https://github.com/hudochenkov/stylelint-order/blob/master/rules/custom-properties-alphabetical-order/README.md>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `true`. Only custom properties (`--*`) are checked;
    /// regular properties and preprocessor variables are ignored. Comments on a
    /// separate line before a property and shared-line comments after it move with
    /// the property when autofixed.
    ///
    /// ### Why is this bad?
    ///
    /// Alphabetical custom properties make declaration blocks predictable and easy to scan.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    /// 	--beta: 2;
    /// 	--alpha: 1;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    /// 	--alpha: 1;
    /// 	--beta: 2;
    /// }
    /// ```
    "order/custom-properties-alphabetical-order", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct CustomPropertiesAlphabeticalOrder;
}

impl CssRule for CustomPropertiesAlphabeticalOrder {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let containers = collect_containers(ctx);
        for container in &containers {
            check_container(container, ctx);
        }
    }
}

crate::impl_rule_runner!(CustomPropertiesAlphabeticalOrder, run_once);

const NAME: &str = CustomPropertiesAlphabeticalOrder::NAME;

fn check_container(container: &Container<'_>, ctx: &mut LintContext<'_>) {
    if !has_children(container) {
        return;
    }
    let mut previous: Option<(&str, usize)> = None;
    let mut cached_inner: Option<Option<String>> = None;
    for (index, child) in container.children.iter().enumerate() {
        let ChildKind::Declaration {
            prop,
            is_custom: true,
            is_standard: true,
            ..
        } = child.kind
        else {
            continue;
        };
        if let Some((previous_name, _)) = previous
            && ascii_lowercase_cow(previous_name).as_ref() > ascii_lowercase_cow(prop).as_ref()
        {
            let fix = cached_inner
                .get_or_insert_with(|| sort_custom_properties(container))
                .clone()
                .map(|inner| container.fix_inner(inner));
            ctx.report_with_fix(
                NAME,
                child.report_span,
                expected_message(prop, previous_name),
                fix,
            );
        }
        previous = Some((prop, index));
    }
}

fn expected_message(first: &str, second: &str) -> String {
    format!("Expected {first} to come before {second}")
}

#[derive(Clone)]
struct SortItem<'a> {
    name: Cow<'a, str>,
    child_index: usize,
    initial_index: f64,
    _marker: std::marker::PhantomData<&'a str>,
}

fn sort_custom_properties<'a>(container: &'a Container<'_>) -> Option<String> {
    if !is_allowed_to_process(container) {
        return None;
    }
    let mut items: Vec<SortItem<'a>> = Vec::new();
    let mut sort_property = vec![false; container.children.len()];
    let mut found = false;

    for (index, child) in container.children.iter().enumerate() {
        let ChildKind::Declaration {
            prop,
            is_custom: true,
            is_standard: true,
            ..
        } = child.kind
        else {
            continue;
        };
        found = true;
        sort_property[index] = true;
        let name: Cow<'a, str> = ascii_lowercase_cow(prop);
        let base_initial = index as f64;

        let mut before = Vec::new();
        let mut before_index = index;
        let mut offset = 0usize;
        while before_index > 0 {
            before_index -= 1;
            let candidate = &container.children[before_index];
            if !candidate.kind.is_comment()
                || candidate.leading.is_empty()
                || !candidate.leading.contains('\n')
            {
                break;
            }
            offset += 1;
            sort_property[before_index] = true;
            before.push(SortItem {
                name: name.clone(),
                child_index: before_index,
                initial_index: base_initial - 0.0001 * offset as f64,
                _marker: std::marker::PhantomData,
            });
        }
        before.reverse();

        let mut after = Vec::new();
        let mut after_index = index;
        let mut after_offset = 0usize;
        while after_index + 1 < container.children.len() {
            after_index += 1;
            let candidate = &container.children[after_index];
            if !candidate.kind.is_comment()
                || candidate.leading.is_empty()
                || candidate.leading.contains('\n')
            {
                break;
            }
            after_offset += 1;
            sort_property[after_index] = true;
            after.push(SortItem {
                name: name.clone(),
                child_index: after_index,
                initial_index: base_initial + 0.0001 * after_offset as f64,
                _marker: std::marker::PhantomData,
            });
        }

        items.extend(before);
        items.push(SortItem {
            name,
            child_index: index,
            initial_index: base_initial,
            _marker: std::marker::PhantomData,
        });
        items.extend(after);
    }

    if !found {
        return None;
    }

    items.sort_by(|a, b| {
        use std::cmp::Ordering;
        if a.name == b.name {
            a.initial_index
                .partial_cmp(&b.initial_index)
                .unwrap_or(Ordering::Equal)
        } else if a.name <= b.name {
            Ordering::Less
        } else {
            Ordering::Greater
        }
    });

    let mut order = Vec::with_capacity(container.children.len());
    let mut inserted = false;
    for (index, should_sort) in sort_property.iter().enumerate() {
        if *should_sort {
            if !inserted {
                inserted = true;
                order.extend(items.iter().map(|item| item.child_index));
            }
        } else {
            order.push(index);
        }
    }
    container.reordered_inner(&order, false)
}

#[cfg(test)]
mod tests {
    use super::expected_message;
    use crate::tester::{Tester, reject_message};
    use serde_json::json;

    const NAME: &str = "order/custom-properties-alphabetical-order";

    #[test]
    fn basic_order_and_fix() {
        let pass = [
            "a { --alpha: 1; --beta: 2; --gamma: 3; }",
            "a { --Alpha: 1; --alpha: 2; --Beta: 3; }",
            "a { z-index: 1; --alpha: 1; --beta: 2; }",
            "a { --alpha: 1; color: red; }",
            "a { }",
        ];
        let fail = [
            reject_message(
                "a { --beta: 2; --alpha: 1; }",
                Some("a { --alpha: 1; --beta: 2; }"),
                expected_message("--alpha", "--beta"),
            ),
            reject_message(
                "a { --alpha: 1; --gamma: 3; --beta: 2; }",
                Some("a { --alpha: 1; --beta: 2; --gamma: 3; }"),
                expected_message("--beta", "--gamma"),
            ),
            reject_message(
                "a { --beta: 2; z-index: 1; --alpha: 1; }",
                Some("a { --alpha: 1; --beta: 2; z-index: 1; }"),
                expected_message("--alpha", "--beta"),
            ),
            reject_message(
                "a { --beta: 2; &:hover {} --alpha: 1; }",
                Some("a { --alpha: 1; --beta: 2; &:hover {} }"),
                expected_message("--alpha", "--beta"),
            ),
        ];
        Tester::new(NAME, json!(true), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn comments_move_with_their_property() {
        let fail = [
            reject_message(
                "a {\n\t/* secondary */\n\t--color-secondary: red;\n\t/* primary */\n\t--color-primary: blue;\n}",
                Some(
                    "a {\n\t/* primary */\n\t--color-primary: blue;\n\t/* secondary */\n\t--color-secondary: red;\n}",
                ),
                expected_message("--color-primary", "--color-secondary"),
            ),
            reject_message(
                "a {\n\t--beta: 2; /* second */\n\t--alpha: 1; /* first */\n}",
                Some("a {\n\t--alpha: 1; /* first */\n\t--beta: 2; /* second */\n}"),
                expected_message("--alpha", "--beta"),
            ),
            reject_message(
                "a {\n\t--beta: 2; /* b1 */ /* b2 */\n\t--alpha: 1; /* a1 */ /* a2 */\n}",
                Some("a {\n\t--alpha: 1; /* a1 */ /* a2 */\n\t--beta: 2; /* b1 */ /* b2 */\n}"),
                expected_message("--alpha", "--beta"),
            ),
        ];
        Tester::new(NAME, json!(true), [], fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_and_less_variables_are_ignored() {
        let pass = [
            "a { $scss: 0; $a: 0; --alpha: 1; }",
            "a { @less: 0; @a: 0; --alpha: 1; }",
        ];
        Tester::new(NAME, json!(true), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
