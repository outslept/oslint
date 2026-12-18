//! Mapping between Stylelint language-server operations and the `oxstyle` engine.

use std::path::{Path, PathBuf};

use oxstyle::{
    ConfigPool, ErrorKind, Ignores, LintFlags, LintPatch, LintSettings, LoadedConfig, ProjectError,
    SourceText, Syntax, UsageError,
    diagnostic::{Issue, LineIndex},
    file_kind::{FileKind, syntax_from_name},
    lint_source,
    runner::FixMode,
};
use oxstyle_report::{Report, Severity, Warning};
use serde_json::Value;
use tower_lsp_server::gen_lsp_types::{
    Code, CodeDescription, Diagnostic, DiagnosticSeverity, Message, Range, Uri,
};

use crate::{
    Options,
    position::{position_from_utf16_offset, range_of_warning},
    settings::Settings,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoticeLevel {
    Error,
    Warning,
}

#[derive(Clone)]
pub(crate) struct Notice {
    pub kind: ErrorKind,
    pub level: NoticeLevel,
    pub message: String,
}

impl Notice {
    fn error(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            level: NoticeLevel::Error,
            message: message.into(),
        }
    }

    fn from_error(error: &ProjectError) -> Self {
        Self::error(error.kind(), error.to_string())
    }

    fn from_issue(issue: &Issue) -> Self {
        Self {
            kind: ErrorKind::Config,
            level: if issue.is_error() {
                NoticeLevel::Error
            } else {
                NoticeLevel::Warning
            },
            message: issue.to_string(),
        }
    }

    pub(crate) fn is_error(&self) -> bool {
        match self.kind {
            ErrorKind::Usage | ErrorKind::Config | ErrorKind::Io | ErrorKind::Lint => {
                self.level == NoticeLevel::Error
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct WarningEntry {
    pub warning: Warning,
    pub diagnostic: Diagnostic,
}

#[derive(Clone)]
pub(crate) struct Document {
    pub uri: Uri,
    pub path: Option<PathBuf>,
    pub language_id: String,
    pub version: i32,
    pub text: String,
    pub entries: Vec<WarningEntry>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Default)]
pub(crate) struct LintOutput {
    pub diagnostics: Vec<Diagnostic>,
    pub entries: Vec<WarningEntry>,
    pub fixed: Option<String>,
    pub notices: Vec<Notice>,
    pub fatal: bool,
}

struct Effective {
    custom_syntax: Option<Syntax>,
    quiet: bool,
    validate: bool,
}

enum InlineConfig {
    Absent,
    Ready(Box<LoadedConfig>),
    Failed,
}

pub(crate) struct CachedWorkspace {
    folder: PathBuf,
    effective: Effective,
    inline_config: InlineConfig,
    pool: ConfigPool,
    ignores: Option<Ignores>,
}

pub(crate) struct FileDiagnostics {
    pub path: PathBuf,
    pub diagnostics: Vec<Diagnostic>,
    pub entries: Vec<WarningEntry>,
    pub fatal: bool,
}

impl CachedWorkspace {
    pub(crate) fn build(
        options: &Options,
        settings: &Settings,
        folder: &Path,
    ) -> (Self, Vec<Notice>) {
        let mut notices = Vec::new();
        let folder_text = folder.to_string_lossy();
        let resolve = |value: &str| {
            let value = value.replace("${workspaceFolder}", &folder_text);
            let path = PathBuf::from(value);
            if path.is_absolute() {
                path
            } else {
                folder.join(path)
            }
        };
        let config = settings
            .config_file
            .as_deref()
            .filter(|path| !path.trim().is_empty())
            .map(&resolve)
            .or_else(|| options.config.clone());
        let config_basedir = settings
            .config_basedir
            .as_deref()
            .filter(|path| !path.trim().is_empty())
            .map(&resolve)
            .or_else(|| options.config_basedir.clone());
        let custom_syntax = match settings
            .custom_syntax
            .as_deref()
            .filter(|name| !name.trim().is_empty())
        {
            Some(name) => match syntax_from_name(name) {
                Some(syntax) => Some(syntax),
                None => {
                    let error =
                        ProjectError::Usage(UsageError::UnsupportedCustomSyntax(name.to_owned()));
                    notices.push(Notice::from_error(&error));
                    options.custom_syntax
                }
            },
            None => options.custom_syntax,
        };
        let mut patch = options.patch.clone();
        patch.fix = Some(false);
        if settings.ignore_disables == Some(true) {
            patch.ignore_disables = Some(true);
        }
        let flags = LintFlags {
            ignore_disables: None,
            report_needless_disables: settings.report_needless_disables,
            report_invalid_scope_disables: settings.report_invalid_scope_disables,
            report_descriptionless_disables: settings.report_descriptionless_disables,
            report_unscoped_disables: settings.report_unscoped_disables,
            compute_edit_info: None,
        }
        .patch();
        if flags.report_needless_disables.is_some() {
            patch.report_needless_disables = flags.report_needless_disables;
        }
        if flags.report_invalid_scope_disables.is_some() {
            patch.report_invalid_scope_disables = flags.report_invalid_scope_disables;
        }
        if flags.report_descriptionless_disables.is_some() {
            patch.report_descriptionless_disables = flags.report_descriptionless_disables;
        }
        if flags.report_unscoped_disables.is_some() {
            patch.report_unscoped_disables = flags.report_unscoped_disables;
        }
        let inline_value = settings
            .config
            .as_ref()
            .filter(|value| !value.is_null())
            .cloned();
        let inline_config = match &inline_value {
            Some(value) => {
                match LoadedConfig::from_json_with_cwd(value.clone(), folder, folder, patch.clone())
                {
                    Ok(config) => InlineConfig::Ready(Box::new(config)),
                    Err(error) => {
                        let error = ProjectError::from(error);
                        notices.push(Notice::from_error(&error));
                        InlineConfig::Failed
                    }
                }
            }
            None => InlineConfig::Absent,
        };
        let ignore_paths = match settings
            .ignore_path
            .as_deref()
            .filter(|path| !path.trim().is_empty())
        {
            Some(path) => vec![resolve(path)],
            None => options.ignore_path.clone(),
        };
        let effective = Effective {
            custom_syntax,
            quiet: options.quiet,
            validate: options.validate,
        };
        let pool = ConfigPool::with_config_basedir(
            config.as_deref(),
            folder,
            patch,
            config_basedir.as_deref(),
        );
        let ignores = match Ignores::new(
            folder,
            &ignore_paths,
            &options.ignore_pattern,
            options.default_ignores,
        ) {
            Ok(ignores) => Some(ignores),
            Err(error) => {
                notices.push(Notice::from_error(&error));
                None
            }
        };
        (
            Self {
                folder: folder.to_path_buf(),
                effective,
                inline_config,
                pool,
                ignores,
            },
            notices,
        )
    }

    fn load_config(&mut self, path: Option<&Path>) -> Result<ConfigSource, ConfigError> {
        match &self.inline_config {
            InlineConfig::Ready(_) => return Ok(ConfigSource::Inline),
            InlineConfig::Failed => return Err(ConfigError::InlineFailed),
            InlineConfig::Absent => {}
        }
        let directory = path.and_then(Path::parent).unwrap_or(&self.folder);
        let subject = path.unwrap_or(&self.folder);
        match self.pool.maybe_config_index(directory, subject) {
            Ok(Some(index)) => Ok(ConfigSource::Pool(index)),
            Ok(None) => Err(ConfigError::Report(ProjectError::no_config(subject))),
            Err(error) => Err(ConfigError::Report(ProjectError::from(error))),
        }
    }

    fn config(&self, source: ConfigSource) -> Option<&LoadedConfig> {
        match source {
            ConfigSource::Inline => match &self.inline_config {
                InlineConfig::Ready(config) => Some(config),
                _ => None,
            },
            ConfigSource::Pool(index) => self.pool.configs().get(index),
        }
    }
}

enum ConfigSource {
    Inline,
    Pool(usize),
}

enum ConfigError {
    InlineFailed,
    Report(ProjectError),
}

fn syntax_for_language_id(language_id: &str) -> Option<Syntax> {
    match language_id.to_ascii_lowercase().as_str() {
        "css" | "postcss" => Some(Syntax::Css),
        "scss" => Some(Syntax::Scss),
        "sass" | "sugarss" => Some(Syntax::Sass),
        "less" => Some(Syntax::Less),
        _ => None,
    }
}

pub(crate) fn language_id_for_path(path: &Path) -> &'static str {
    match FileKind::from_path(path) {
        Some(FileKind::Scss) => "scss",
        Some(FileKind::Sass) => "sass",
        Some(FileKind::Less) => "less",
        Some(FileKind::Vue) => "vue",
        Some(FileKind::Svelte) => "svelte",
        Some(FileKind::Astro) => "astro",
        Some(FileKind::Html) => "html",
        _ => "css",
    }
}

pub(crate) fn lint_text(
    workspace: &mut CachedWorkspace,
    settings: &Settings,
    path: Option<&Path>,
    language_id: &str,
    text: &str,
    fix: Option<FixMode>,
) -> LintOutput {
    let mut output = LintOutput::default();
    if !settings.validates(language_id) && fix.is_none() {
        return output;
    }
    let path_kind = path.and_then(FileKind::from_path);
    let language_syntax = syntax_for_language_id(language_id);
    if path_kind.is_none() && language_syntax.is_none() {
        return output;
    }
    let validate = workspace.effective.validate;
    let custom_syntax = workspace.effective.custom_syntax;
    let quiet = workspace.effective.quiet;
    let source = match workspace.load_config(path) {
        Ok(source) => source,
        Err(ConfigError::InlineFailed) => {
            output.fatal = true;
            return output;
        }
        Err(ConfigError::Report(error)) => {
            output.fatal = true;
            output.notices.push(Notice::from_error(&error));
            return output;
        }
    };
    let ignores = workspace.ignores.as_ref();
    let Some(config) = workspace.config(source) else {
        output.fatal = true;
        return output;
    };
    let mut has_error_issue = false;
    for issue in config.issues() {
        if issue.is_error() {
            has_error_issue = true;
        }
        output.notices.push(Notice::from_issue(issue));
    }
    if has_error_issue && validate {
        output.fatal = true;
        return output;
    }
    if let Some(path) = path
        && let Some(ignores) = ignores
        && ignores.ignores_input(path, config)
    {
        return output;
    }

    let (source, has_bom) = text
        .strip_prefix('\u{feff}')
        .map_or((text, false), |rest| (rest, true));
    let syntax_override = if custom_syntax.is_some() {
        custom_syntax
    } else if path_kind.is_some() {
        None
    } else {
        language_syntax
    };
    let linted = lint_source(
        source,
        path,
        config,
        LintSettings {
            custom_syntax: syntax_override,
            quiet,
            fix,
            compute_edit_info: fix.is_none(),
        },
    );
    if fix.is_some() {
        if linted.autofixed
            && let Some(fixed) = linted.fixed
        {
            output.fixed = Some(if has_bom {
                format!("\u{feff}{fixed}")
            } else {
                fixed
            });
        }
        return output;
    }

    let index = LineIndex::new(source);
    let bom_units = u32::from(has_bom);
    let report = Report::from_linted(linted);
    let rule_metadata = report.rule_metadata;
    let Some(result) = report.results.into_iter().next() else {
        return output;
    };
    for warning in result.warnings {
        let rule = warning.rule.clone().unwrap_or_default();
        let original = if warning.severity == Some(Severity::Warning) {
            DiagnosticSeverity::Warning
        } else {
            DiagnosticSeverity::Error
        };
        let Some(severity) = settings.customize_severity(&rule, original) else {
            continue;
        };
        let range = range_of_warning(source, &index, &warning, bom_units);
        let url = warning
            .url
            .clone()
            .or_else(|| rule_metadata.get(&rule).and_then(|meta| meta.url.clone()));
        let code_description = url
            .and_then(|url| url.parse::<Uri>().ok())
            .map(CodeDescription::new);
        let diagnostic = Diagnostic {
            range,
            severity: Some(severity),
            code: Some(Code::String(rule)),
            code_description,
            source: Some("Stylelint".to_owned()),
            message: Message::String(warning.text.clone()),
            tags: None,
            related_information: None,
            data: None,
        };
        output.entries.push(WarningEntry {
            warning,
            diagnostic: diagnostic.clone(),
        });
        output.diagnostics.push(diagnostic);
    }
    output
}

pub(crate) fn lint_in_inline_config(
    folder: &Path,
    path: Option<&Path>,
    language_id: &str,
    text: &str,
    rules: Value,
) -> LintOutput {
    let options = Options {
        cwd: folder.to_path_buf(),
        config: None,
        config_basedir: None,
        patch: LintPatch::default(),
        custom_syntax: None,
        quiet: false,
        validate: true,
        ignore_path: Vec::new(),
        ignore_pattern: Vec::new(),
        default_ignores: false,
    };
    let settings = Settings {
        config: Some(serde_json::json!({ "rules": rules })),
        ..Settings::default()
    };
    let (mut workspace, mut notices) = CachedWorkspace::build(&options, &settings, folder);
    let mut output = lint_text(
        &mut workspace,
        &settings,
        path,
        language_id,
        text,
        Some(FixMode::Strict),
    );
    notices.extend(output.notices);
    output.notices = notices;
    output
}

pub(crate) fn lint_files(
    options: &Options,
    settings: &Settings,
    folder: &Path,
    glob: &str,
) -> (Vec<FileDiagnostics>, Vec<Notice>) {
    let (mut workspace, mut notices) = CachedWorkspace::build(options, settings, folder);
    let pattern = folder.join(glob);
    let files = match &workspace.ignores {
        Some(ignores) => match ignores.list_files(&[pattern], folder, true) {
            Ok(files) => files,
            Err(error) => {
                notices.push(Notice::from_error(&error));
                return (Vec::new(), notices);
            }
        },
        None => return (Vec::new(), notices),
    };
    let mut results = Vec::new();
    for file in files {
        let Ok(source) = SourceText::read(&file) else {
            continue;
        };
        let language_id = language_id_for_path(&file);
        let output = lint_text(
            &mut workspace,
            settings,
            Some(&file),
            language_id,
            source.text(),
            None,
        );
        notices.extend(output.notices.iter().cloned());
        results.push(FileDiagnostics {
            path: file,
            diagnostics: output.diagnostics,
            entries: output.entries,
            fatal: output.fatal,
        });
    }
    (results, notices)
}

pub(crate) fn range_from_utf16_offsets(
    source_without_bom: &str,
    start: u32,
    end: u32,
    bom_units: u32,
) -> Range {
    let index = LineIndex::new(source_without_bom);
    let mut start_pos = position_from_utf16_offset(source_without_bom, &index, start);
    let mut end_pos = position_from_utf16_offset(source_without_bom, &index, end);
    if bom_units != 0 {
        if start_pos.line == 0 {
            start_pos.character += bom_units;
        }
        if end_pos.line == 0 {
            end_pos.character += bom_units;
        }
    }
    if end_pos < start_pos {
        end_pos = start_pos;
    }
    Range::new(start_pos, end_pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_preserve_the_domain_kind_and_level() {
        let config = Notice::from_error(&ProjectError::no_config(Path::new("a.css")));
        assert_eq!(config.kind, ErrorKind::Config);
        assert!(config.is_error());
        assert_eq!(config.message, "No configuration provided for a.css");

        let usage = Notice::from_error(&ProjectError::Usage(UsageError::UnsupportedCustomSyntax(
            "postcss-scss".into(),
        )));
        assert_eq!(usage.kind, ErrorKind::Usage);
        assert!(usage.is_error());

        let warning = Notice::from_issue(&Issue::warning("rules.x", "deprecated"));
        assert_eq!(warning.kind, ErrorKind::Config);
        assert!(!warning.is_error());
        assert_eq!(warning.message, "rules.x: deprecated");
    }
}
