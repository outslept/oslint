//! Client settings accepted by the language server.
//!
//! The field names and defaults follow `@stylelint/language-server`. Settings are
//! read from the `stylelint` section (or a bare object when the client sends one)
//! and are optional: without them the server uses config files and the flags
//! passed on the command line.

use serde::Deserialize;
use serde_json::Value;
use tower_lsp_server::gen_lsp_types::DiagnosticSeverity;

const DEFAULT_LANGUAGE_IDS: &[&str] = &["css", "postcss"];

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum RunMode {
    OnSave,
    #[default]
    OnType,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum DisableRuleLocation {
    SameLine,
    #[default]
    SeparateLine,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct CodeActionSettings {
    pub disable_rule_comment: Option<DisableRuleCommentSettings>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct DisableRuleCommentSettings {
    pub location: Option<DisableRuleLocation>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct RulesSettings {
    pub customizations: Vec<RuleCustomization>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RuleCustomization {
    pub rule: String,
    pub severity: SeverityOverride,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SeverityOverride {
    Downgrade,
    Upgrade,
    Error,
    Warn,
    Info,
    Off,
    Default,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct LintFilesSettings {
    pub glob: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Settings {
    pub run: Option<RunMode>,
    pub validate: Option<Vec<String>>,
    pub snippet: Option<Vec<String>>,
    pub config: Option<Value>,
    pub config_file: Option<String>,
    pub config_basedir: Option<String>,
    pub custom_syntax: Option<String>,
    pub ignore_path: Option<String>,
    pub ignore_disables: Option<bool>,
    pub report_needless_disables: Option<bool>,
    pub report_invalid_scope_disables: Option<bool>,
    pub report_descriptionless_disables: Option<bool>,
    pub report_unscoped_disables: Option<bool>,
    pub code_action: Option<CodeActionSettings>,
    pub rules: Option<RulesSettings>,
    pub lint_files: Option<LintFilesSettings>,
}

impl Settings {
    /// Extracts the `stylelint` settings object, or the bare object when the
    /// client sends one without the `stylelint` key.
    pub(crate) fn extract(value: &Value) -> &Value {
        value
            .get("stylelint")
            .filter(|v| !v.is_null())
            .unwrap_or(value)
    }

    pub(crate) fn from_json(value: &Value) -> Result<Self, serde_json::Error> {
        let settings = Self::extract(value);
        if settings.is_null() {
            return Ok(Self::default());
        }
        serde_json::from_value(settings.clone())
    }

    pub(crate) fn validates(&self, language_id: &str) -> bool {
        match &self.validate {
            Some(ids) => contains_id(ids, language_id),
            None => DEFAULT_LANGUAGE_IDS.contains(&language_id),
        }
    }

    pub(crate) fn completes(&self, language_id: &str) -> bool {
        match &self.snippet {
            Some(ids) => contains_id(ids, language_id),
            None => DEFAULT_LANGUAGE_IDS.contains(&language_id),
        }
    }

    pub(crate) fn run_mode(&self) -> RunMode {
        self.run.unwrap_or_default()
    }

    pub(crate) fn disable_rule_location(&self) -> DisableRuleLocation {
        self.code_action
            .as_ref()
            .and_then(|action| action.disable_rule_comment.as_ref())
            .and_then(|comment| comment.location)
            .unwrap_or_default()
    }

    pub(crate) fn lint_files_glob(&self) -> &str {
        self.lint_files
            .as_ref()
            .and_then(|lint| lint.glob.as_deref())
            .filter(|glob| !glob.is_empty())
            .unwrap_or("**/*.css")
    }

    /// Severity of a diagnostic after applying `rules.customizations`.
    /// `None` means the diagnostic is turned off.
    pub(crate) fn customize_severity(
        &self,
        rule: &str,
        original: DiagnosticSeverity,
    ) -> Option<DiagnosticSeverity> {
        let Some(customizations) = self
            .rules
            .as_ref()
            .map(|rules| rules.customizations.as_slice())
            .filter(|customizations| !customizations.is_empty())
        else {
            return Some(original);
        };
        for customization in customizations.iter().rev() {
            let (negated, pattern) = customization
                .rule
                .strip_prefix('!')
                .map_or((false, customization.rule.as_str()), |pattern| {
                    (true, pattern)
                });
            let matches = if pattern.contains('*') {
                wildcard_match(pattern, rule)
            } else {
                pattern == rule
            };
            if negated == matches {
                continue;
            }
            use SeverityOverride::{Default, Downgrade, Error, Info, Off, Upgrade, Warn};
            return match customization.severity {
                Off => None,
                Error => Some(DiagnosticSeverity::Error),
                Warn => Some(DiagnosticSeverity::Warning),
                Info => Some(DiagnosticSeverity::Information),
                Default => Some(original),
                Upgrade => Some(if original == DiagnosticSeverity::Warning {
                    DiagnosticSeverity::Error
                } else {
                    original
                }),
                Downgrade => Some(if original == DiagnosticSeverity::Error {
                    DiagnosticSeverity::Warning
                } else {
                    DiagnosticSeverity::Information
                }),
            };
        }
        Some(original)
    }
}

fn contains_id(ids: &[String], language_id: &str) -> bool {
    ids.iter().any(|id| id == language_id)
}

/// Wildcard matching where `*` matches any sequence of characters.
fn wildcard_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut pi, mut ti, mut star, mut retry) = (0usize, 0usize, None, 0usize);
    while ti < text.len() {
        if pi < pattern.len() && pattern[pi] == text[ti] {
            pi += 1;
            ti += 1;
        } else if pi < pattern.len() && pattern[pi] == '*' {
            star = Some(pi);
            pi += 1;
            retry = ti;
        } else if let Some(star_index) = star {
            pi = star_index + 1;
            retry += 1;
            ti = retry;
        } else {
            return false;
        }
    }
    while pi < pattern.len() && pattern[pi] == '*' {
        pi += 1;
    }
    pi == pattern.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_wrapped_and_bare_settings() {
        let wrapped = Settings::from_json(&json!({
            "stylelint": { "run": "onSave", "reportNeedlessDisables": true }
        }))
        .unwrap();
        assert_eq!(wrapped.run, Some(RunMode::OnSave));
        assert_eq!(wrapped.report_needless_disables, Some(true));

        let bare = Settings::from_json(&json!({ "validate": ["less"] })).unwrap();
        assert!(bare.validates("less"));
        assert!(!bare.validates("css"));
    }

    #[test]
    fn defaults_match_the_stylelint_extension() {
        let settings = Settings::default();
        assert!(settings.validates("css"));
        assert!(settings.validates("postcss"));
        assert!(!settings.validates("scss"));
        assert_eq!(settings.run_mode(), RunMode::OnType);
        assert_eq!(
            settings.disable_rule_location(),
            DisableRuleLocation::SeparateLine
        );
        assert_eq!(settings.lint_files_glob(), "**/*.css");
    }

    #[test]
    fn severity_customizations_use_the_last_matching_rule() {
        let settings = Settings::from_json(&json!({
            "rules": { "customizations": [
                { "rule": "color-*", "severity": "warn" },
                { "rule": "!color-hex-*", "severity": "info" },
                { "rule": "color-named", "severity": "off" }
            ] }
        }))
        .unwrap();
        assert_eq!(
            settings.customize_severity("color-hex-length", DiagnosticSeverity::Error),
            Some(DiagnosticSeverity::Warning)
        );
        assert_eq!(
            settings.customize_severity("color-named", DiagnosticSeverity::Error),
            None
        );
        assert_eq!(
            settings.customize_severity("block-no-empty", DiagnosticSeverity::Error),
            Some(DiagnosticSeverity::Information)
        );
        assert_eq!(
            settings.customize_severity("color-test", DiagnosticSeverity::Error),
            Some(DiagnosticSeverity::Information)
        );
    }

    #[test]
    fn downgrade_and_upgrade_work_like_the_extension() {
        let settings = Settings::from_json(&json!({
            "rules": { "customizations": [
                { "rule": "a", "severity": "downgrade" },
                { "rule": "b", "severity": "downgrade" },
                { "rule": "c", "severity": "upgrade" }
            ] }
        }))
        .unwrap();
        assert_eq!(
            settings.customize_severity("a", DiagnosticSeverity::Error),
            Some(DiagnosticSeverity::Warning)
        );
        assert_eq!(
            settings.customize_severity("b", DiagnosticSeverity::Warning),
            Some(DiagnosticSeverity::Information)
        );
        assert_eq!(
            settings.customize_severity("c", DiagnosticSeverity::Warning),
            Some(DiagnosticSeverity::Error)
        );
    }

    #[test]
    fn wildcard_matching_handles_stars_and_edges() {
        assert!(wildcard_match("*", "anything"));
        assert!(wildcard_match("color-*", "color-hex-length"));
        assert!(wildcard_match("*-no-*", "property-no-unknown"));
        assert!(!wildcard_match("color-*", "block-no-empty"));
        assert!(!wildcard_match("a*b", "a"));
        assert!(wildcard_match("", ""));
    }
    #[test]
    fn malformed_settings_are_errors_and_null_yields_defaults() {
        assert!(Settings::from_json(&json!({ "run": 5 })).is_err());
        assert!(Settings::from_json(&json!({ "rules": { "customizations": [{}] } })).is_err());
        let null = Settings::from_json(&json!({ "stylelint": null })).unwrap();
        assert_eq!(null.run_mode(), RunMode::OnType);
    }

    #[test]
    fn wildcard_matching_handles_multiple_stars_and_literals() {
        assert!(wildcard_match("**", "anything"));
        assert!(wildcard_match("a*b*c", "axxbyyc"));
        assert!(!wildcard_match("a*b*c", "axxbyy"));
        assert!(wildcard_match("color-*-*", "color-hex-length"));
        assert!(!wildcard_match("color-*-*", "color-hex"));
        assert!(wildcard_match("literal", "literal"));
        assert!(!wildcard_match("literal", "literals"));
    }
}
