//! Built-in `stylelint-scss` rules.

mod at_each_key_value_single_line;
mod at_else_closing_brace_newline_after;
mod at_else_closing_brace_space_after;
mod at_else_empty_line_before;
mod at_else_if_parentheses_space_before;
mod at_extend_no_missing_placeholder;
mod at_function_named_arguments;
mod at_function_parentheses_space_before;
mod at_function_pattern;
mod at_if_closing_brace_newline_after;
mod at_if_closing_brace_space_after;
mod at_if_no_null;
mod at_import_partial_extension_allowed_list;
mod at_import_partial_extension_disallowed_list;
mod at_mixin_argumentless_call_parentheses;
mod at_mixin_named_arguments;
mod at_mixin_no_risky_nesting_selector;
mod at_mixin_parentheses_space_before;
mod at_mixin_pattern;
mod at_root_no_redundant;
mod at_rule_conditional_no_parentheses;
mod at_rule_no_unknown;
mod at_use_no_redundant_alias;
mod at_use_no_unnamespaced;
mod block_no_redundant_nesting;
mod comment_no_empty;
mod comment_no_loud;
mod declaration_nested_properties;
mod declaration_nested_properties_no_divided_groups;
mod declaration_property_value_no_unknown;
mod dimension_no_non_numeric_values;
mod dollar_variable_colon_newline_after;
mod dollar_variable_colon_space_after;
mod dollar_variable_colon_space_before;
mod dollar_variable_default;
mod dollar_variable_empty_line_after;
mod dollar_variable_empty_line_before;
mod dollar_variable_first_in_block;
mod dollar_variable_no_missing_interpolation;
mod dollar_variable_no_namespaced_assignment;
mod dollar_variable_pattern;
mod double_slash_comment_empty_line_before;
mod double_slash_comment_inline;
mod double_slash_comment_whitespace_inside;
mod function_calculation_no_interpolation;
mod function_color_channel;
mod function_color_relative;
mod function_disallowed_list;
mod function_no_unknown;
mod function_quote_no_quoted_strings_inside;
mod function_unquote_no_unquoted_strings_inside;
mod load_no_partial_leading_underscore;
mod load_partial_extension;
mod map_keys_quotes;
mod media_feature_value_dollar_variable;
mod no_dollar_variables;
mod no_duplicate_dollar_variables;
mod no_duplicate_load_rules;
mod no_duplicate_mixins;
mod no_global_function_names;
mod no_unused_private_members;
mod operator_no_newline_after;
mod operator_no_newline_before;
mod operator_no_unspaced;
mod partial_no_import;
mod percent_placeholder_pattern;
mod property_no_unknown;
mod selector_class_pattern;
mod selector_nest_combinators;
mod selector_no_redundant_nesting_selector;
mod selector_no_union_class_name;

pub(crate) mod common;
mod functions_data;
mod operator_parser;

pub use at_each_key_value_single_line::ScssAtEachKeyValueSingleLine;
pub use at_else_closing_brace_newline_after::ScssAtElseClosingBraceNewlineAfter;
pub use at_else_closing_brace_space_after::ScssAtElseClosingBraceSpaceAfter;
pub use at_else_empty_line_before::ScssAtElseEmptyLineBefore;
pub use at_else_if_parentheses_space_before::ScssAtElseIfParenthesesSpaceBefore;
pub use at_extend_no_missing_placeholder::ScssAtExtendNoMissingPlaceholder;
pub use at_function_named_arguments::ScssAtFunctionNamedArguments;
pub use at_function_parentheses_space_before::ScssAtFunctionParenthesesSpaceBefore;
pub use at_function_pattern::ScssAtFunctionPattern;
pub use at_if_closing_brace_newline_after::ScssAtIfClosingBraceNewlineAfter;
pub use at_if_closing_brace_space_after::ScssAtIfClosingBraceSpaceAfter;
pub use at_if_no_null::ScssAtIfNoNull;
pub use at_import_partial_extension_allowed_list::ScssAtImportPartialExtensionAllowedList;
pub use at_import_partial_extension_disallowed_list::ScssAtImportPartialExtensionDisallowedList;
pub use at_mixin_argumentless_call_parentheses::ScssAtMixinArgumentlessCallParentheses;
pub use at_mixin_named_arguments::ScssAtMixinNamedArguments;
pub use at_mixin_no_risky_nesting_selector::ScssAtMixinNoRiskyNestingSelector;
pub use at_mixin_parentheses_space_before::ScssAtMixinParenthesesSpaceBefore;
pub use at_mixin_pattern::ScssAtMixinPattern;
pub use at_root_no_redundant::ScssAtRootNoRedundant;
pub use at_rule_conditional_no_parentheses::ScssAtRuleConditionalNoParentheses;
pub use at_rule_no_unknown::ScssAtRuleNoUnknown;
pub use at_use_no_redundant_alias::ScssAtUseNoRedundantAlias;
pub use at_use_no_unnamespaced::ScssAtUseNoUnnamespaced;
pub use block_no_redundant_nesting::ScssBlockNoRedundantNesting;
pub use comment_no_empty::ScssCommentNoEmpty;
pub use comment_no_loud::ScssCommentNoLoud;
pub use declaration_nested_properties::ScssDeclarationNestedProperties;
pub use declaration_nested_properties_no_divided_groups::ScssDeclarationNestedPropertiesNoDividedGroups;
pub use declaration_property_value_no_unknown::ScssDeclarationPropertyValueNoUnknown;
pub use dimension_no_non_numeric_values::ScssDimensionNoNonNumericValues;
pub use dollar_variable_colon_newline_after::ScssDollarVariableColonNewlineAfter;
pub use dollar_variable_colon_space_after::ScssDollarVariableColonSpaceAfter;
pub use dollar_variable_colon_space_before::ScssDollarVariableColonSpaceBefore;
pub use dollar_variable_default::ScssDollarVariableDefault;
pub use dollar_variable_empty_line_after::ScssDollarVariableEmptyLineAfter;
pub use dollar_variable_empty_line_before::ScssDollarVariableEmptyLineBefore;
pub use dollar_variable_first_in_block::ScssDollarVariableFirstInBlock;
pub use dollar_variable_no_missing_interpolation::ScssDollarVariableNoMissingInterpolation;
pub use dollar_variable_no_namespaced_assignment::ScssDollarVariableNoNamespacedAssignment;
pub use dollar_variable_pattern::ScssDollarVariablePattern;
pub use double_slash_comment_empty_line_before::ScssDoubleSlashCommentEmptyLineBefore;
pub use double_slash_comment_inline::ScssDoubleSlashCommentInline;
pub use double_slash_comment_whitespace_inside::ScssDoubleSlashCommentWhitespaceInside;
pub use function_calculation_no_interpolation::ScssFunctionCalculationNoInterpolation;
pub use function_color_channel::ScssFunctionColorChannel;
pub use function_color_relative::ScssFunctionColorRelative;
pub use function_disallowed_list::ScssFunctionDisallowedList;
pub use function_no_unknown::ScssFunctionNoUnknown;
pub use function_quote_no_quoted_strings_inside::ScssFunctionQuoteNoQuotedStringsInside;
pub use function_unquote_no_unquoted_strings_inside::ScssFunctionUnquoteNoUnquotedStringsInside;
pub use load_no_partial_leading_underscore::ScssLoadNoPartialLeadingUnderscore;
pub use load_partial_extension::ScssLoadPartialExtension;
pub use map_keys_quotes::ScssMapKeysQuotes;
pub use media_feature_value_dollar_variable::ScssMediaFeatureValueDollarVariable;
pub use no_dollar_variables::ScssNoDollarVariables;
pub use no_duplicate_dollar_variables::ScssNoDuplicateDollarVariables;
pub use no_duplicate_load_rules::ScssNoDuplicateLoadRules;
pub use no_duplicate_mixins::ScssNoDuplicateMixins;
pub use no_global_function_names::ScssNoGlobalFunctionNames;
pub use no_unused_private_members::ScssNoUnusedPrivateMembers;
pub use operator_no_newline_after::ScssOperatorNoNewlineAfter;
pub use operator_no_newline_before::ScssOperatorNoNewlineBefore;
pub use operator_no_unspaced::ScssOperatorNoUnspaced;
pub use partial_no_import::ScssPartialNoImport;
pub use percent_placeholder_pattern::ScssPercentPlaceholderPattern;
pub use property_no_unknown::ScssPropertyNoUnknown;
pub use selector_class_pattern::ScssSelectorClassPattern;
pub use selector_nest_combinators::ScssSelectorNestCombinators;
pub use selector_no_redundant_nesting_selector::ScssSelectorNoRedundantNestingSelector;
pub use selector_no_union_class_name::ScssSelectorNoUnionClassName;

#[cfg(test)]
mod tests {
    use crate::{rules::is_known_rule, tester::Tester};
    use serde_json::json;

    #[test]
    fn all_stylelint_scss_rules_are_registered() {
        let names = [
            "at-each-key-value-single-line",
            "at-else-closing-brace-newline-after",
            "at-else-closing-brace-space-after",
            "at-else-empty-line-before",
            "at-else-if-parentheses-space-before",
            "at-extend-no-missing-placeholder",
            "at-function-named-arguments",
            "at-function-parentheses-space-before",
            "at-function-pattern",
            "at-if-closing-brace-newline-after",
            "at-if-closing-brace-space-after",
            "at-if-no-null",
            "at-import-partial-extension-allowed-list",
            "at-import-partial-extension-disallowed-list",
            "at-mixin-argumentless-call-parentheses",
            "at-mixin-named-arguments",
            "at-mixin-no-risky-nesting-selector",
            "at-mixin-parentheses-space-before",
            "at-mixin-pattern",
            "at-root-no-redundant",
            "at-rule-conditional-no-parentheses",
            "at-rule-no-unknown",
            "at-use-no-redundant-alias",
            "at-use-no-unnamespaced",
            "block-no-redundant-nesting",
            "comment-no-empty",
            "comment-no-loud",
            "declaration-nested-properties",
            "declaration-nested-properties-no-divided-groups",
            "declaration-property-value-no-unknown",
            "dimension-no-non-numeric-values",
            "dollar-variable-colon-newline-after",
            "dollar-variable-colon-space-after",
            "dollar-variable-colon-space-before",
            "dollar-variable-default",
            "dollar-variable-empty-line-after",
            "dollar-variable-empty-line-before",
            "dollar-variable-first-in-block",
            "dollar-variable-no-missing-interpolation",
            "dollar-variable-no-namespaced-assignment",
            "dollar-variable-pattern",
            "double-slash-comment-empty-line-before",
            "double-slash-comment-inline",
            "double-slash-comment-whitespace-inside",
            "function-calculation-no-interpolation",
            "function-color-channel",
            "function-color-relative",
            "function-disallowed-list",
            "function-no-unknown",
            "function-quote-no-quoted-strings-inside",
            "function-unquote-no-unquoted-strings-inside",
            "load-no-partial-leading-underscore",
            "load-partial-extension",
            "map-keys-quotes",
            "media-feature-value-dollar-variable",
            "no-dollar-variables",
            "no-duplicate-dollar-variables",
            "no-duplicate-load-rules",
            "no-duplicate-mixins",
            "no-global-function-names",
            "no-unused-private-members",
            "operator-no-newline-after",
            "operator-no-newline-before",
            "operator-no-unspaced",
            "partial-no-import",
            "percent-placeholder-pattern",
            "property-no-unknown",
            "selector-class-pattern",
            "selector-nest-combinators",
            "selector-no-redundant-nesting-selector",
            "selector-no-union-class-name",
        ];
        for name in names {
            assert!(is_known_rule(&format!("scss/{name}")), "{name}");
        }
    }

    #[test]
    fn representative_rules_report_and_fix() {
        Tester::new(
            "scss/at-rule-no-unknown",
            json!([true]),
            ["a { color: red; }"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
        Tester::new("scss/block-no-redundant-nesting", json!([true]), [], [])
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
