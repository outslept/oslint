//! Specifies the order of properties within declaration blocks
//! (`order/properties-order`).

use std::borrow::Cow;
use std::collections::HashMap;

use serde_json::{Map, Value};

use super::common::{
    ChildKind, Container, PropertySortMode, SortUnspecified, ascii_lowercase_cow,
    check_alphabetical_order, collect_containers, empty_line_fix, has_children,
    normalized_property_name, sort_properties, vendor_prefix,
};
use crate::{context::LintContext, rules::CssRule};

const NAME: &str = "order/properties-order";

crate::define_oxstyle_rule! {
    /// Specify the order of properties within declaration blocks.
    ///
    /// Reference: <https://github.com/hudochenkov/stylelint-order/blob/master/rules/properties-order/README.md>
    ///
    /// ### What it does
    ///
    /// The primary option is an array of unprefixed property names and optional
    /// groups (`{ properties, emptyLineBefore, noEmptyLineBetween, groupName, order }`).
    /// Prefixed properties precede the unprefixed form; shorthand properties precede
    /// their longhands. `unspecified` controls unlisted properties.
    ///
    /// ### Why is this bad?
    ///
    /// A project-specific property order groups related declarations and keeps blocks
    /// consistent.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    /// 	color: pink;
    /// 	top: 0;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    /// 	top: 0;
    /// 	color: pink;
    /// }
    /// ```
    "order/properties-order", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct PropertiesOrder {
        config: Config,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unspecified {
    Top,
    Bottom,
    Ignore,
    BottomAlphabetical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EmptyLineBefore {
    Always,
    Never,
    Threshold,
}

#[derive(Debug, Clone)]
struct Group {
    empty_line_before: Option<EmptyLineBefore>,
}

#[derive(Debug, Clone)]
struct OrderData {
    separated_group: usize,
    group_position: i32,
    expected_position: u32,
    group_name: Option<String>,
    no_empty_line_before_inside_group: bool,
}

#[derive(Debug, Clone)]
struct Config {
    order_map: HashMap<String, OrderData>,
    groups: Vec<Group>,
    flat_order: Vec<String>,
    unspecified: Unspecified,
    empty_line_before_unspecified: Option<EmptyLineBefore>,
    empty_line_minimum_property_threshold: f64,
}

impl PropertiesOrder {
    fn from_config(primary: &Value, secondary: Option<&Map<String, Value>>) -> Option<Self> {
        let config = parse_config(primary, secondary)?;
        Some(Self { config })
    }
}

impl CssRule for PropertiesOrder {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        Self::from_config(primary?, secondary.and_then(Value::as_object))
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let containers = collect_containers(ctx);
        for container in &containers {
            self.check_container(container, ctx);
        }
    }
}

crate::impl_rule_runner!(PropertiesOrder, run_once);

fn parse_empty_line_before(value: Option<&Value>) -> Option<Option<EmptyLineBefore>> {
    let Some(value) = value else {
        return Some(None);
    };
    let mode = match value.as_str()? {
        "always" => EmptyLineBefore::Always,
        "never" => EmptyLineBefore::Never,
        "threshold" => EmptyLineBefore::Threshold,
        _ => return None,
    };
    Some(Some(mode))
}

fn parse_config(primary: &Value, secondary: Option<&Map<String, Value>>) -> Option<Config> {
    let items = primary.as_array()?;
    let mut groups = Vec::new();
    let mut order_map = HashMap::new();
    let mut flat_order = Vec::new();
    let mut expected_position = 0u32;
    let mut separated_group = 1usize;
    let mut group_position = -1i32;

    // Top-level input is wrapped in a synthetic group (`appendGroup({ properties: input })`).
    group_position += 1;
    for item in items {
        if let Some(property) = item.as_str() {
            expected_position += 1;
            order_map.insert(
                property.to_owned(),
                OrderData {
                    separated_group,
                    group_position,
                    expected_position,
                    group_name: None,
                    no_empty_line_before_inside_group: false,
                },
            );
            flat_order.push(property.to_owned());
            continue;
        }
        let object = item.as_object()?;
        let properties_value = object.get("properties")?.as_array()?;
        let mut properties = Vec::with_capacity(properties_value.len());
        for property in properties_value {
            properties.push(property.as_str()?.to_owned());
        }
        let empty_line_before = parse_empty_line_before(object.get("emptyLineBefore"))?;
        let no_empty_line_between = match object.get("noEmptyLineBetween") {
            None => false,
            Some(Value::Bool(flag)) => *flag,
            Some(_) => return None,
        };
        let group_name = match object.get("groupName") {
            None => None,
            Some(Value::String(name)) => Some(name.clone()),
            Some(_) => return None,
        };
        let flexible = object.get("order").and_then(Value::as_str) == Some("flexible");
        groups.push(Group { empty_line_before });

        if empty_line_before.is_some() {
            separated_group += 1;
        }
        if flexible {
            expected_position += 1;
            group_position += 1;
            for property in properties {
                order_map.insert(
                    property.clone(),
                    OrderData {
                        separated_group,
                        group_position,
                        expected_position,
                        group_name: group_name.clone(),
                        no_empty_line_before_inside_group: no_empty_line_between,
                    },
                );
                flat_order.push(property);
            }
        } else {
            group_position += 1;
            for property in properties {
                expected_position += 1;
                order_map.insert(
                    property.clone(),
                    OrderData {
                        separated_group,
                        group_position,
                        expected_position,
                        group_name: group_name.clone(),
                        no_empty_line_before_inside_group: no_empty_line_between,
                    },
                );
                flat_order.push(property);
            }
        }
    }

    let unspecified = match secondary
        .and_then(|options| options.get("unspecified"))
        .and_then(Value::as_str)
    {
        None | Some("ignore") => Unspecified::Ignore,
        Some("top") => Unspecified::Top,
        Some("bottom") => Unspecified::Bottom,
        Some("bottomAlphabetical") => Unspecified::BottomAlphabetical,
        Some(_) => return None,
    };
    let empty_line_before_unspecified =
        match secondary.and_then(|options| options.get("emptyLineBeforeUnspecified")) {
            None => None,
            Some(value) => Some(match value.as_str()? {
                "always" => EmptyLineBefore::Always,
                "never" => EmptyLineBefore::Never,
                "threshold" => EmptyLineBefore::Threshold,
                _ => return None,
            }),
        };
    let empty_line_minimum_property_threshold =
        match secondary.and_then(|options| options.get("emptyLineMinimumPropertyThreshold")) {
            None => 0.0,
            Some(value) => value.as_f64()?,
        };

    Some(Config {
        order_map,
        groups,
        flat_order,
        unspecified,
        empty_line_before_unspecified,
        empty_line_minimum_property_threshold,
    })
}

impl PropertiesOrder {
    fn check_container(&self, container: &Container<'_>, ctx: &mut LintContext<'_>) {
        if !has_children(container) {
            return;
        }
        self.check_order(container, ctx);
        self.check_empty_lines(container, ctx);
    }
}

struct PropData<'a> {
    child_index: usize,
    name: &'a str,
    unprefixed: Cow<'a, str>,
    order_data: Option<&'a OrderData>,
}

impl PropertiesOrder {
    fn get_prop_data<'a>(&'a self, container: &'a Container<'a>, index: usize) -> PropData<'a> {
        let ChildKind::Declaration { prop, .. } = container.children[index].kind else {
            unreachable!("called only for declarations");
        };
        let unprefixed = normalized_property_name(prop);
        let order_data = self.config.order_map.get(unprefixed.as_ref());
        PropData {
            child_index: index,
            name: prop,
            unprefixed,
            order_data,
        }
    }
}

impl PropertiesOrder {
    fn check_order(&self, container: &Container<'_>, ctx: &mut LintContext<'_>) {
        let properties: Vec<PropData<'_>> = container
            .children
            .iter()
            .enumerate()
            .filter(|(_, child)| child.kind.is_property())
            .map(|(index, _)| self.get_prop_data(container, index))
            .collect();
        if properties.len() < 2 {
            return;
        }
        let mut cached_inner: Option<Option<String>> = None;
        for index in 1..properties.len() {
            let checked = self.check_order_pair(&properties, index);
            if checked.is_correct {
                continue;
            }
            let first = &properties[checked.first_index];
            let second = &properties[checked.second_index];
            let group_name = second
                .order_data
                .and_then(|data| data.group_name.as_deref());
            let message = match group_name {
                Some(group) => format!(
                    "Expected \"{}\" to come before \"{}\" in group \"{group}\"",
                    second.name, first.name
                ),
                None => format!(
                    "Expected \"{}\" to come before \"{}\"",
                    second.name, first.name
                ),
            };
            let fix = cached_inner
                .get_or_insert_with(|| {
                    sort_properties(
                        container,
                        PropertySortMode::Ordered {
                            flat_order: &self.config.flat_order,
                            unspecified: match self.config.unspecified {
                                Unspecified::Top => SortUnspecified::Top,
                                Unspecified::BottomAlphabetical => {
                                    SortUnspecified::BottomAlphabetical
                                }
                                Unspecified::Bottom | Unspecified::Ignore => {
                                    SortUnspecified::Bottom
                                }
                            },
                        },
                    )
                })
                .clone()
                .map(|inner| container.fix_inner(inner));
            ctx.report_with_fix(
                NAME,
                container.children[second.child_index].report_span,
                message,
                fix,
            );
        }
    }

    fn check_order_pair<'a>(&self, properties: &[PropData<'a>], index: usize) -> OrderCheck {
        let first = &properties[index - 1];
        let second = &properties[index];
        let first_prop_name = ascii_lowercase_cow(first.name);
        let second_prop_name = ascii_lowercase_cow(second.name);
        let first_unprefixed = ascii_lowercase_cow(first.unprefixed.as_ref());
        let second_unprefixed = ascii_lowercase_cow(second.unprefixed.as_ref());

        if first_unprefixed == second_unprefixed {
            if vendor_prefix(first_prop_name.as_ref()).is_empty()
                && !vendor_prefix(second_prop_name.as_ref()).is_empty()
            {
                return OrderCheck::incorrect(index - 1, index);
            }
            return OrderCheck::correct();
        }

        let first_specified = first.order_data.is_some();
        let second_specified = second.order_data.is_some();
        if first_specified && second_specified {
            let correct = first.order_data.expect("specified").expected_position
                <= second.order_data.expect("specified").expected_position;
            return OrderCheck::from_bool(correct, index - 1, index);
        }

        if !first_specified && second_specified {
            let earlier_specified = (0..index.saturating_sub(1))
                .rev()
                .find(|&i| properties[i].order_data.is_some());
            if let Some(prior_index) = earlier_specified {
                let prior_position = properties[prior_index]
                    .order_data
                    .expect("specified")
                    .expected_position;
                let current_position = second.order_data.expect("specified").expected_position;
                if prior_position > current_position {
                    return OrderCheck::incorrect(prior_index, index);
                }
            }
        }

        match self.config.unspecified {
            Unspecified::BottomAlphabetical if first_specified && !second_specified => {
                OrderCheck::correct()
            }
            Unspecified::BottomAlphabetical if !first_specified && !second_specified => {
                let correct = check_alphabetical_order(
                    first.name,
                    first.unprefixed.as_ref(),
                    second.name,
                    second.unprefixed.as_ref(),
                );
                OrderCheck::from_bool(correct, index - 1, index)
            }
            Unspecified::BottomAlphabetical if !first_specified => {
                OrderCheck::incorrect(index - 1, index)
            }
            _ => {
                if !first_specified && !second_specified {
                    return OrderCheck::correct();
                }
                match self.config.unspecified {
                    Unspecified::Ignore if !first_specified || !second_specified => {
                        OrderCheck::correct()
                    }
                    Unspecified::Top if !first_specified => OrderCheck::correct(),
                    Unspecified::Top if !second_specified => {
                        OrderCheck::incorrect(index - 1, index)
                    }
                    Unspecified::Bottom if !second_specified => OrderCheck::correct(),
                    Unspecified::Bottom if !first_specified => {
                        OrderCheck::incorrect(index - 1, index)
                    }
                    _ => OrderCheck::correct(),
                }
            }
        }
    }
}

struct OrderCheck {
    is_correct: bool,
    first_index: usize,
    second_index: usize,
}

impl OrderCheck {
    fn correct() -> Self {
        Self {
            is_correct: true,
            first_index: 0,
            second_index: 0,
        }
    }

    fn incorrect(first_index: usize, second_index: usize) -> Self {
        Self {
            is_correct: false,
            first_index,
            second_index,
        }
    }

    fn from_bool(correct: bool, first_index: usize, second_index: usize) -> Self {
        if correct {
            Self::correct()
        } else {
            Self::incorrect(first_index, second_index)
        }
    }
}

impl PropertiesOrder {
    fn check_empty_lines(&self, container: &Container<'_>, ctx: &mut LintContext<'_>) {
        let props_count = container
            .children
            .iter()
            .filter(|child| child.kind.is_property())
            .count();
        let all_nodes = container.children.len();

        for index in 1..all_nodes {
            let previous = match previous_for_empty_line(container, index) {
                Some(previous) => previous,
                None => continue,
            };
            if !container.children[previous].kind.is_property()
                || !container.children[index].kind.is_property()
            {
                continue;
            }
            let first_data = self.get_prop_data(container, previous);
            let second_data = self.get_prop_data(container, index);
            self.check_empty_line_before(container, &first_data, &second_data, props_count, ctx);
        }

        if let Some(first) = container.children.first()
            && first.kind.is_property()
        {
            let first_data = self.get_prop_data(container, 0);
            self.check_first_prop_empty_line(container, &first_data, ctx);
        }
    }

    fn check_empty_line_before(
        &self,
        container: &Container<'_>,
        first: &PropData<'_>,
        second: &PropData<'_>,
        props_count: usize,
        ctx: &mut LintContext<'_>,
    ) {
        let first_specified = first.order_data.is_some();
        let second_specified = second.order_data.is_some();
        let first_group = first.order_data.map_or(1, |data| data.separated_group);
        let second_group = second.order_data.map_or(1, |data| data.separated_group);
        let start_of_specified_group = second_specified && first_group != second_group;
        let start_of_unspecified_group = first_specified && !second_specified;

        if start_of_specified_group || start_of_unspecified_group {
            let mut empty_line_before = if start_of_unspecified_group {
                self.config.empty_line_before_unspecified
            } else {
                second_group
                    .checked_sub(2)
                    .and_then(|index| self.config.groups.get(index))
                    .and_then(|group| group.empty_line_before)
            };
            if start_of_unspecified_group {
                empty_line_before = self.config.empty_line_before_unspecified;
            }
            let below_threshold =
                (props_count as f64) < self.config.empty_line_minimum_property_threshold;
            let insert_lines =
                empty_line_before == Some(EmptyLineBefore::Threshold) && !below_threshold;
            let remove_lines =
                empty_line_before == Some(EmptyLineBefore::Threshold) && below_threshold;
            let has_empty = has_empty_line_before(container, second.child_index);
            if (empty_line_before == Some(EmptyLineBefore::Always) || insert_lines) && !has_empty {
                let child = &container.children[second.child_index];
                ctx.report_with_fix(
                    NAME,
                    child.report_span,
                    format!("Expected an empty line before property \"{}\"", second.name),
                    empty_line_fix(child, true, container.newline),
                );
            } else if (empty_line_before == Some(EmptyLineBefore::Never) || remove_lines)
                && has_empty
            {
                let child = &container.children[second.child_index];
                ctx.report_with_fix(
                    NAME,
                    child.report_span,
                    format!("Unexpected empty line before property \"{}\"", second.name),
                    empty_line_fix(child, false, container.newline),
                );
            }
        }

        if first_specified
            && second_specified
            && first.order_data.expect("specified").group_position
                == second.order_data.expect("specified").group_position
            && second
                .order_data
                .expect("specified")
                .no_empty_line_before_inside_group
            && has_empty_line_before(container, second.child_index)
        {
            let child = &container.children[second.child_index];
            ctx.report_with_fix(
                NAME,
                child.report_span,
                format!("Unexpected empty line before property \"{}\"", second.name),
                empty_line_fix(child, false, container.newline),
            );
        }
    }

    fn check_first_prop_empty_line(
        &self,
        container: &Container<'_>,
        prop: &PropData<'_>,
        ctx: &mut LintContext<'_>,
    ) {
        let require_no_empty = if let Some(order_data) = prop.order_data {
            order_data
                .separated_group
                .checked_sub(2)
                .and_then(|index| self.config.groups.get(index))
                .is_some_and(|group| group.empty_line_before.is_some())
        } else {
            self.config.empty_line_before_unspecified.is_some()
        };
        if require_no_empty && has_empty_line_before(container, prop.child_index) {
            let child = &container.children[prop.child_index];
            ctx.report_with_fix(
                NAME,
                child.report_span,
                format!("Unexpected empty line before property \"{}\"", prop.name),
                empty_line_fix(child, false, container.newline),
            );
        }
    }
}

fn previous_for_empty_line(container: &Container<'_>, index: usize) -> Option<usize> {
    let previous = container.previous_non_shared_comment(index)?;
    Some(previous)
}

/// `hasEmptyLineBefore(decl)` from stylelint-order.
fn has_empty_line_before(container: &Container<'_>, index: usize) -> bool {
    let child = &container.children[index];
    if child.leading.bytes().filter(|&b| b == b'\n').count() >= 2 {
        return true;
    }
    let Some(previous) = index.checked_sub(1) else {
        return false;
    };
    let previous = &container.children[previous];
    if !previous.kind.is_comment() {
        return false;
    }
    previous.leading.bytes().filter(|&b| b == b'\n').count() >= 2
}

/// Validates the `properties-order` primary option for config diagnostics.
pub(crate) fn is_valid_primary(value: &Value) -> bool {
    let Some(items) = value.as_array() else {
        return false;
    };
    for item in items {
        if item.is_string() {
            continue;
        }
        let Some(object) = item.as_object() else {
            return false;
        };
        let Some(properties) = object.get("properties").and_then(Value::as_array) else {
            return false;
        };
        if !properties.iter().all(Value::is_string) {
            return false;
        }
        if let Some(empty_line) = object.get("emptyLineBefore")
            && !matches!(empty_line.as_str(), Some("always" | "never" | "threshold"))
        {
            return false;
        }
        if let Some(no_empty_line) = object.get("noEmptyLineBetween")
            && !no_empty_line.is_boolean()
        {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::NAME;
    use crate::tester::{Tester, reject_message, reject_messages};
    use serde_json::json;

    fn expected(first: &str, second: &str) -> String {
        format!("Expected \"{first}\" to come before \"{second}\"")
    }

    fn expected_group(first: &str, second: &str, group: &str) -> String {
        format!("Expected \"{first}\" to come before \"{second}\" in group \"{group}\"")
    }

    fn expected_empty(property: &str) -> String {
        format!("Expected an empty line before property \"{property}\"")
    }

    fn rejected_empty(property: &str) -> String {
        format!("Unexpected empty line before property \"{property}\"")
    }

    #[test]
    fn stylelint_order_flat_order() {
        let config = json!([[
            "my",
            "transform",
            "font-smoothing",
            "top",
            "transition",
            "border",
            "color"
        ]]);
        let pass = [
            "a { color: pink; }",
            "a { color: pink; color: red; }",
            "a { top: 0; color: pink; }",
            "a { -moz-transform: scale(1); -webkit-transform: scale(1); transform: scale(1); }",
            "a { -webkit-transform: scale(1); -moz-transform: scale(1); transform: scale(1); }",
            "a { -webkit-font-smoothing: antialiased; top: 0; color: pink; }",
            "a { top: 0; color: pink; width: 0; height: 0; }",
            "a { @media (min-width: 10px) { color: pink; } top: 0; }",
            "a { border: 1px solid; color: pink; }",
            "a { transition: none; border: 1px solid; }",
            "a { top: 0; Top: 0; color: pink; }",
            "a { Top: 0; top: 0; color: pink; }",
        ];
        let fail = [
            reject_message(
                "a { color: pink; top: 0; }",
                Some("a { top: 0; color: pink; }"),
                expected("top", "color"),
            ),
            reject_message(
                "a { Color: pink; top: 0; }",
                Some("a { top: 0; Color: pink; }"),
                expected("top", "Color"),
            ),
            reject_message(
                "a { Top: 0; color: pink; top: 0; }",
                Some("a { Top: 0; top: 0; color: pink; }"),
                expected("top", "color"),
            ),
            reject_message(
                "a { top: 0; transform: scale(1); color: pink; }",
                Some("a { transform: scale(1); top: 0; color: pink; }"),
                expected("transform", "top"),
            ),
            reject_message(
                "a { -moz-transform: scale(1); transform: scale(1); -webkit-transform: scale(1); }",
                Some(
                    "a { -moz-transform: scale(1); -webkit-transform: scale(1); transform: scale(1); }",
                ),
                expected("-webkit-transform", "transform"),
            ),
            reject_message(
                "a { color: pink; -webkit-font-smoothing: antialiased; }",
                Some("a { -webkit-font-smoothing: antialiased; color: pink; }"),
                expected("-webkit-font-smoothing", "color"),
            ),
            reject_message(
                "a { color: pink; border: 1px solid; }",
                Some("a { border: 1px solid; color: pink; }"),
                expected("border", "color"),
            ),
            reject_message(
                "a { border: 1px solid; transition: \"foo\"; }",
                Some("a { transition: \"foo\"; border: 1px solid; }"),
                expected("transition", "border"),
            ),
            reject_message(
                "a { @media (min-width: 10px) { color: pink; top: 0; } transform: scale(1); }",
                Some(
                    "a { @media (min-width: 10px) { top: 0; color: pink; } transform: scale(1); }",
                ),
                expected("top", "color"),
            ),
        ];
        Tester::new(NAME, config, pass, fail).with_fix(true).test();
    }

    #[test]
    fn stylelint_order_groups_and_message() {
        let config = json!([[
            {"groupName": "font", "properties": ["font-size", "font-weight"]},
            "height",
            "width"
        ]]);
        let pass = ["a { font-size: 2px; font-weight: bold; height: 1px; width: 2px; }"];
        let fail = [
            reject_message(
                "a { height: 1px; font-weight: bold; }",
                None,
                expected_group("font-weight", "height", "font"),
            ),
            reject_message(
                "a { font-weight: bold; font-size: 2px; height: 1px; }",
                None,
                expected_group("font-size", "font-weight", "font"),
            ),
        ];
        Tester::new(NAME, config, pass, fail).test();
    }

    #[test]
    fn stylelint_order_group_order_and_fix() {
        let config = json!([[
            "height",
            "width",
            {"properties": ["color", "font-size", "font-weight"]}
        ]]);
        let pass = [
            "a { height: 1px; width: 2px; color: pink; font-size: 2px; font-weight: bold; }",
            "a { height: 10px; background: orange; }",
            "a { font-weight: bold; background: orange; }",
        ];
        let fail = [
            reject_message(
                "a { width: 2px; color: pink; font-size: 2px; font-weight: bold; height: 1px; }",
                Some(
                    "a { height: 1px; width: 2px; color: pink; font-size: 2px; font-weight: bold; }",
                ),
                expected("height", "font-weight"),
            ),
            reject_message(
                "a { height: 1px; color: pink; width: 2px; font-size: 2px; font-weight: bold; }",
                Some(
                    "a { height: 1px; width: 2px; color: pink; font-size: 2px; font-weight: bold; }",
                ),
                expected("width", "color"),
            ),
            reject_message(
                "a { height: 1px; width: 2px; font-size: 2px; color: pink; font-weight: bold; }",
                Some(
                    "a { height: 1px; width: 2px; color: pink; font-size: 2px; font-weight: bold; }",
                ),
                expected("color", "font-size"),
            ),
            reject_message(
                "a { height: 1px; width: 2px; font-size: 2px; font-weight: bold; color: pink; }",
                Some(
                    "a { height: 1px; width: 2px; color: pink; font-size: 2px; font-weight: bold; }",
                ),
                expected("color", "font-weight"),
            ),
            reject_message(
                "a { height: 1px; width: 2px; color: pink; font-weight: bold; font-size: 2px; }",
                Some(
                    "a { height: 1px; width: 2px; color: pink; font-size: 2px; font-weight: bold; }",
                ),
                expected("font-size", "font-weight"),
            ),
        ];
        Tester::new(NAME, config, pass, fail).with_fix(true).test();
    }
    #[test]
    fn flexible_group() {
        let config = json!([[
            "height",
            "width",
            {"order": "flexible", "properties": ["color", "font-size", "font-weight"]}
        ]]);
        let pass = [
            "a { height: 1px; width: 2px; color: pink; font-size: 2px; font-weight: bold; }",
            "a { height: 1px; width: 2px; font-weight: bold; font-size: 2px; color: pink; }",
        ];
        let fail = [
            reject_message(
                "a { height: 1px; font-weight: bold; width: 2px; }",
                Some("a { height: 1px; width: 2px; font-weight: bold; }"),
                expected("width", "font-weight"),
            ),
            reject_message(
                "a { width: 2px; height: 1px; }",
                Some("a { height: 1px; width: 2px; }"),
                expected("height", "width"),
            ),
        ];
        Tester::new(NAME, config, pass, fail).with_fix(true).test();
    }

    #[test]
    fn unspecified_options() {
        let pass_top = [
            "a { top: 0; height: 1px; color: pink; }",
            "a { bottom: 0; top: 0; }",
        ];
        let fail_top = [
            reject_message(
                "a { height: 1px; top: 0; }",
                Some("a { top: 0; height: 1px; }"),
                expected("top", "height"),
            ),
            reject_message(
                "a { color: 1px; top: 0; }",
                Some("a { top: 0; color: 1px; }"),
                expected("top", "color"),
            ),
        ];
        Tester::new(
            NAME,
            json!([["height", "color"], {"unspecified": "top"}]),
            pass_top,
            fail_top,
        )
        .with_fix(true)
        .test();

        let fail_bottom = [
            reject_message(
                "a { bottom: 0; height: 1px; }",
                Some("a { height: 1px; bottom: 0; }"),
                expected("height", "bottom"),
            ),
            reject_message(
                "a { bottom: 0; color: 1px; }",
                Some("a { color: 1px; bottom: 0; }"),
                expected("color", "bottom"),
            ),
        ];
        Tester::new(
            NAME,
            json!([["height", "color"], {"unspecified": "bottom"}]),
            [
                "a { height: 1px; color: pink; bottom: 0; }",
                "a { bottom: 0; top: 0; }",
            ],
            fail_bottom,
        )
        .with_fix(true)
        .test();

        let fail_alpha = [
            reject_message(
                "a { align-items: flex-end; all: initial; }",
                Some("a { all: initial; align-items: flex-end; }"),
                expected("all", "align-items"),
            ),
            reject_message(
                "a { compose: b; top: 0; bottom: 0; }",
                Some("a { compose: b; bottom: 0; top: 0; }"),
                expected("bottom", "top"),
            ),
        ];
        Tester::new(
            NAME,
            json!([["all", "compose"], {"unspecified": "bottomAlphabetical"}]),
            ["a { all: initial; compose: b; bottom: 0; top: 0; }"],
            fail_alpha,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn empty_line_before_groups() {
        let config = json!([[
            {"emptyLineBefore": "always", "properties": ["display"]},
            {"emptyLineBefore": "always", "properties": ["position"]},
            {"emptyLineBefore": "always", "properties": ["border-bottom", "font-style"]}
        ]]);
        let pass = [
            "\n\t\t\t\ta {\n\t\t\t\t\tdisplay: none;\n\n\t\t\t\t\tposition: absolute;\n\n\t\t\t\t\tborder-bottom: 1px solid red;\n\t\t\t\t\tfont-style: italic;\n\t\t\t\t}\n\t\t\t",
            "\n\t\t\t\ta {\n\t\t\t\t\tdisplay: none; /* comment */\n\n\t\t\t\t\tposition: absolute;\n\t\t\t\t}\n\t\t\t",
        ];
        let fail = [
            reject_message(
                "\n\t\t\t\ta {\n\t\t\t\t\tdisplay: none;\n\t\t\t\t\tposition: absolute;\n\n\t\t\t\t\tborder-bottom: 1px solid red;\n\t\t\t\t\tfont-style: italic;\n\t\t\t\t}\n\t\t\t",
                Some(
                    "\n\t\t\t\ta {\n\t\t\t\t\tdisplay: none;\n\n\t\t\t\t\tposition: absolute;\n\n\t\t\t\t\tborder-bottom: 1px solid red;\n\t\t\t\t\tfont-style: italic;\n\t\t\t\t}\n\t\t\t",
                ),
                expected_empty("position"),
            ),
            reject_message(
                "\n\t\t\t\ta {\n\t\t\t\t\tdisplay: none;\n\n\t\t\t\t\tposition: absolute;\n\t\t\t\t\tborder-bottom: 1px solid red;\n\t\t\t\t\tfont-style: italic;\n\t\t\t\t}\n\t\t\t",
                Some(
                    "\n\t\t\t\ta {\n\t\t\t\t\tdisplay: none;\n\n\t\t\t\t\tposition: absolute;\n\n\t\t\t\t\tborder-bottom: 1px solid red;\n\t\t\t\t\tfont-style: italic;\n\t\t\t\t}\n\t\t\t",
                ),
                expected_empty("border-bottom"),
            ),
            reject_message(
                "\n\t\t\t\ta {\n\n\t\t\t\t\tdisplay: none;\n\t\t\t\t}\n\t\t\t",
                Some("\n\t\t\t\ta {\n\t\t\t\t\tdisplay: none;\n\t\t\t\t}\n\t\t\t"),
                rejected_empty("display"),
            ),
        ];
        Tester::new(NAME, config, pass, fail).with_fix(true).test();
    }

    #[test]
    fn fix_order_and_empty_lines_together() {
        let config = json!([[
            {"emptyLineBefore": "always", "properties": ["width", "height"]},
            {"emptyLineBefore": "always", "properties": ["font-size", "font-family"]},
            {"emptyLineBefore": "always", "properties": ["background-repeat"]}
        ]]);
        let code = "\n\t\t\t\ta {\n\t\t\t\t\twidth: 100%;\n\t\t\t\t\tfont-size: 14px;\n\t\t\t\t\theight: 100%;\n\t\t\t\t\tfont-family: \"Arial\", \"Helvetica\", sans-serif;\n\t\t\t\t\tbackground-repeat: no-repeat;\n\t\t\t\t}\n\t\t\t";
        let fixed = "\n\t\t\t\ta {\n\t\t\t\t\twidth: 100%;\n\t\t\t\t\theight: 100%;\n\n\t\t\t\t\tfont-size: 14px;\n\t\t\t\t\tfont-family: \"Arial\", \"Helvetica\", sans-serif;\n\n\t\t\t\t\tbackground-repeat: no-repeat;\n\t\t\t\t}\n\t\t\t";
        let fail = [reject_messages(
            code,
            Some(fixed),
            vec![
                expected("height", "font-size"),
                expected_empty("font-size"),
                expected_empty("height"),
                expected_empty("font-family"),
                expected_empty("background-repeat"),
            ],
        )];
        Tester::new(NAME, config, [], fail).with_fix(true).test();
    }

    #[test]
    fn empty_line_before_unspecified() {
        let config = json!([["height", "width"], {"unspecified": "bottom", "emptyLineBeforeUnspecified": "always"}]);
        let pass = [
            "\n\t\t\t\ta {\n\t\t\t\t\theight: 20px;\n\n\t\t\t\t\tfont-style: italic;\n\t\t\t\t}\n\t\t\t",
            "\n\t\t\t\ta {\n\t\t\t\t\tfont-style: italic;\n\t\t\t\t}\n\t\t\t",
        ];
        let fail = [
            reject_message(
                "\n\t\t\t\ta {\n\t\t\t\t\theight: 20px;\n\t\t\t\t\twidth: 20px;\n\t\t\t\t\tfont-style: italic;\n\t\t\t\t}\n\t\t\t",
                Some(
                    "\n\t\t\t\ta {\n\t\t\t\t\theight: 20px;\n\t\t\t\t\twidth: 20px;\n\n\t\t\t\t\tfont-style: italic;\n\t\t\t\t}\n\t\t\t",
                ),
                expected_empty("font-style"),
            ),
            reject_message(
                "\n\t\t\t\ta {\n\n\t\t\t\t\tfont-style: italic;\n\t\t\t\t}\n\t\t\t",
                Some("\n\t\t\t\ta {\n\t\t\t\t\tfont-style: italic;\n\t\t\t\t}\n\t\t\t"),
                rejected_empty("font-style"),
            ),
        ];
        Tester::new(NAME, config, pass, fail).with_fix(true).test();
    }

    #[test]
    fn threshold() {
        let config = json!([[
            {"emptyLineBefore": "threshold", "properties": ["width", "height"]},
            {"emptyLineBefore": "threshold", "properties": ["font-size", "font-family"]},
            {"emptyLineBefore": "threshold", "properties": ["background-repeat"]}
        ], {"emptyLineMinimumPropertyThreshold": 4}]);
        let code = "\n\t\t\t\ta {\n\t\t\t\t\twidth: 100%;\n\t\t\t\t\tfont-size: 14px;\n\t\t\t\t\theight: 100%;\n\t\t\t\t\tfont-family: \"Arial\", \"Helvetica\", sans-serif;\n\t\t\t\t\tbackground-repeat: no-repeat;\n\t\t\t\t}\n\t\t\t";
        let fixed = "\n\t\t\t\ta {\n\t\t\t\t\twidth: 100%;\n\t\t\t\t\theight: 100%;\n\n\t\t\t\t\tfont-size: 14px;\n\t\t\t\t\tfont-family: \"Arial\", \"Helvetica\", sans-serif;\n\n\t\t\t\t\tbackground-repeat: no-repeat;\n\t\t\t\t}\n\t\t\t";
        let fail = [reject_messages(
            code,
            Some(fixed),
            vec![
                expected("height", "font-size"),
                expected_empty("font-size"),
                expected_empty("height"),
                expected_empty("font-family"),
                expected_empty("background-repeat"),
            ],
        )];
        Tester::new(NAME, config, [], fail).with_fix(true).test();
    }

    #[test]
    fn no_empty_line_between() {
        let config = json!([[
            {"noEmptyLineBetween": true, "properties": ["display", "vertical-align", "content"]},
            {"noEmptyLineBetween": true, "properties": ["position", "top", "bottom"]}
        ]]);
        let pass = [
            "a {\n\tdisplay: block;\n\tvertical-align: middle;\n\tcontent: \"\";\n\tposition: absolute;\n\ttop: 0;\n\tbottom: 0;\n}",
            "a {\n\tdisplay: block;\n\tvertical-align: middle;\n\tcontent: \"\";\n\n\tposition: absolute;\n\ttop: 0;\n\tbottom: 0;\n}",
        ];
        let fail = [
            reject_message(
                "a {\n\tdisplay: block;\n\n\tvertical-align: middle;\n\tcontent: \"\";\n}",
                Some("a {\n\tdisplay: block;\n\tvertical-align: middle;\n\tcontent: \"\";\n}"),
                rejected_empty("vertical-align"),
            ),
            reject_message(
                "a {\n\tdisplay: block;\n\tvertical-align: middle;\n\n\n\tcontent: \"\";\n}",
                Some("a {\n\tdisplay: block;\n\tvertical-align: middle;\n\tcontent: \"\";\n}"),
                rejected_empty("content"),
            ),
        ];
        Tester::new(NAME, config, pass, fail).with_fix(true).test();
    }

    #[test]
    fn scss_and_less_variables_are_not_properties() {
        let pass = [
            "a { $height: 1px; color: blue; top: 0; }",
            "a { @height: 1px; color: blue; top: 0; }",
        ];
        Tester::new(NAME, json!([["color", "top"]]), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
        Tester::new(NAME, json!([["color", "top"]]), [pass[1]], [])
            .with_custom_syntax("postcss-less")
            .test();
    }
}
