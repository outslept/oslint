//! Built-in `stylelint-less` rules.

mod color_hex_case;
mod color_no_hex;
mod color_no_invalid_hex;
pub(crate) mod common;
mod container_name_pattern;
mod declaration_property_value_no_unknown;
mod no_duplicate_variables;

pub use color_hex_case::LessColorHexCase;
pub use color_no_hex::LessColorNoHex;
pub use color_no_invalid_hex::LessColorNoInvalidHex;
pub use container_name_pattern::LessContainerNamePattern;
pub use declaration_property_value_no_unknown::LessDeclarationPropertyValueNoUnknown;
pub use no_duplicate_variables::LessNoDuplicateVariables;

#[cfg(test)]
mod tests {
    use crate::rules::is_known_rule;

    #[test]
    fn all_stylelint_less_rules_are_registered() {
        for name in [
            "color-hex-case",
            "color-no-hex",
            "color-no-invalid-hex",
            "container-name-pattern",
            "declaration-property-value-no-unknown",
            "no-duplicate-variables",
        ] {
            assert!(is_known_rule(&format!("less/{name}")), "{name}");
        }
    }
}
