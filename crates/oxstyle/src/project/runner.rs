//! Per-file lint pipeline shared by the CLI and the Node bindings.
//!
//! Stylesheets are linted whole; embedded markup files (Vue, Svelte, Astro, HTML)
//! are split into `<style>` sections and positions are mapped back to the file.

use super::file_kind::FileKind;
pub use super::fix::FixMode;
use super::fix::{FixRun, fix_with, non_overlapping_edit_info};
use super::pass::lint_once_with_path;
use crate::{
    config::ResolvedConfig,
    diagnostic::{EditInfo, StylelintWarning},
};
use memchr::{memchr, memchr_iter, memmem};
use oxc_css_parser::Syntax;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
};

pub const INTERNAL_ERROR_RULE: &str = "oxstyle-internal-error";

#[derive(Clone, Copy, Default)]
pub struct RunOptions {
    pub quiet: bool,
    /// `None` only reports; `Some(mode)` also applies safe fixes.
    pub fix: Option<FixMode>,
}

pub struct Outcome {
    pub warnings: Vec<StylelintWarning>,
    /// `Some` only with `fix` (the unchanged text if nothing was fixed).
    pub fixed: Option<String>,
    /// Applied fixes per rule, in first-application order.
    pub fixed_rules: Vec<(String, usize)>,
}

/// Lints one file. Stylesheets are linted whole; vue/svelte/astro/html are
/// linted per `<style>` section and positions are mapped back to the file.
///
/// `syntax_override` replaces the extension-derived syntax (for embedded
/// kinds: the default for a `<style>` without `lang`).
///
/// With `fix`, the returned warnings and their fix data describe the
/// returned (fixed) text; without it, they describe `source`. Fix data is
/// always in whole-file coordinates.
pub fn lint_file_text(
    source: &str,
    kind: FileKind,
    syntax_override: Option<Syntax>,
    resolved: &ResolvedConfig,
    run: RunOptions,
) -> Outcome {
    lint_file_text_with_path(source, kind, syntax_override, resolved, run, None)
}

pub(crate) fn lint_file_text_with_path(
    source: &str,
    kind: FileKind,
    syntax_override: Option<Syntax>,
    resolved: &ResolvedConfig,
    run: RunOptions,
    path: Option<&Path>,
) -> Outcome {
    let syntax = syntax_override.unwrap_or_else(|| kind.syntax());
    if !kind.is_embedded() {
        return lint_text(source, syntax, resolved, run, path);
    }

    let mut warnings = Vec::new();
    let mut fixed = run.fix.map(|_| String::with_capacity(source.len()));
    let mut fixed_rules: Vec<(String, usize)> = Vec::new();
    let mut cursor = 0;
    for section in style_sections(source, kind, syntax) {
        let outcome = lint_text(section.text, section.syntax, resolved, run, path);
        for (rule, count) in outcome.fixed_rules {
            match fixed_rules.iter_mut().find(|(name, _)| *name == rule) {
                Some((_, total)) => *total += count,
                None => fixed_rules.push((rule, count)),
            }
        }
        let origin = match fixed.as_mut() {
            Some(out) => {
                out.push_str(&source[cursor..section.start]);
                // Section warnings describe the fixed section, so they are
                // placed in the output text, which earlier sections may
                // have resized.
                let origin = Origin::at(out, out.len());
                out.push_str(outcome.fixed.as_deref().unwrap_or(section.text));
                cursor = section.start + section.text.len();
                origin
            }
            None => Origin::at(source, section.start),
        };
        warnings.extend(outcome.warnings.into_iter().map(|w| origin.shift(w)));
    }
    if let Some(out) = fixed.as_mut() {
        out.push_str(&source[cursor..]);
    }
    sort_warnings(&mut warnings);
    Outcome {
        warnings,
        fixed,
        fixed_rules,
    }
}

/// Lints `source` as one stylesheet; with `run.fix` also applies fixes. A
/// panic inside a rule becomes an error warning for this file instead of
/// aborting the process.
fn lint_text(
    source: &str,
    syntax: Syntax,
    resolved: &ResolvedConfig,
    run: RunOptions,
    path: Option<&Path>,
) -> Outcome {
    guarded(source, run, || {
        lint_unguarded(source, syntax, resolved, run, path)
    })
}

fn lint_unguarded(
    source: &str,
    syntax: Syntax,
    resolved: &ResolvedConfig,
    run: RunOptions,
    path: Option<&Path>,
) -> Outcome {
    let rules = resolved.rule_set();
    let (options, scope) = (&resolved.options, &resolved.disable_scope);
    let pass = lint_once_with_path(
        source,
        syntax,
        rules,
        run.quiet,
        options,
        scope,
        path,
        run.fix.is_some(),
    );
    let (pass, fixed, fixed_rules) = match run.fix {
        Some(mode) if pass.parse_error.is_none() => {
            let fix_run = FixRun {
                syntax,
                rules,
                quiet: run.quiet,
                options,
                scope,
                path,
                mode,
            };
            // The returned pass already corresponds to the final text.
            let (fixed, pass) = fix_with(source, &fix_run, pass);
            let fixed_rules = pass.applied_fixers.clone();
            (pass, Some(fixed), fixed_rules)
        }
        // A fatal syntax error: nothing is fixed, the text is returned as is.
        Some(_) => (pass, Some(source.to_owned()), Vec::new()),
        None => (pass, None, Vec::new()),
    };
    let mut warnings = pass.into_warnings();
    sort_warnings(&mut warnings);
    Outcome {
        warnings,
        fixed,
        fixed_rules,
    }
}

fn guarded(source: &str, run: RunOptions, work: impl FnOnce() -> Outcome) -> Outcome {
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(outcome) => outcome,
        Err(payload) => {
            let message = payload
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".to_owned());
            Outcome {
                warnings: vec![StylelintWarning {
                    line: 1,
                    column: 1,
                    end_line: 1,
                    end_column: 1,
                    rule: INTERNAL_ERROR_RULE,
                    severity: "error",
                    text: format!("Internal error: {message} ({INTERNAL_ERROR_RULE})"),
                    fix: None,
                }],
                fixed: run.fix.map(|_| source.to_owned()),
                fixed_rules: Vec::new(),
            }
        }
    }
}

/// Stable, deterministic order: position first, then rule name.
fn sort_warnings(warnings: &mut [StylelintWarning]) {
    warnings.sort_by(|a, b| {
        (a.line, a.column, a.end_line, a.end_column, a.rule).cmp(&(
            b.line,
            b.column,
            b.end_line,
            b.end_column,
            b.rule,
        ))
    });
}

/// `computeEditInfo` data for each warning, in the order of `warnings`.
///
/// `source` must be the whole file the warnings were produced for (fix data
/// is in whole-file byte coordinates). Ranges are UTF-16 offsets. A fix that
/// overlaps an earlier one yields `None`, as in stylelint.
pub fn edit_infos(source: &str, warnings: &[StylelintWarning]) -> Vec<Option<EditInfo>> {
    let mut taken = Vec::new();
    warnings
        .iter()
        .map(|warning| {
            let fix = warning.fix.as_ref()?;
            let (start, end, text) = non_overlapping_edit_info(source, fix, &mut taken)?;
            Some(EditInfo {
                range: [start, end],
                text,
            })
        })
        .collect()
}

/// Where a section starts in a text: lines before it, the number of
/// characters before it on its first line (columns count Unicode scalars)
/// and its byte offset.
struct Origin {
    lines: usize,
    columns: usize,
    bytes: u32,
}

impl Origin {
    fn at(text: &str, start: usize) -> Self {
        let before = &text[..start];
        let lines = memchr_iter(b'\n', before.as_bytes()).count();
        let line_start = before.rfind('\n').map_or(0, |index| index + 1);
        let mut columns = before[line_start..].chars().count();
        if line_start == 0 && before.starts_with('\u{feff}') {
            columns -= 1;
        }
        Self {
            lines,
            columns,
            bytes: u32::try_from(start).unwrap_or(u32::MAX),
        }
    }

    /// Maps a section warning to file coordinates. Only the first line of a
    /// section is offset horizontally; fix edits move by the byte offset.
    fn shift(&self, mut warning: StylelintWarning) -> StylelintWarning {
        if warning.line == 1 {
            warning.column += self.columns;
        }
        if warning.end_line == 1 {
            warning.end_column += self.columns;
        }
        warning.line += self.lines;
        warning.end_line += self.lines;
        if let Some(fix) = warning.fix.as_mut() {
            for edit in &mut fix.edits {
                edit.span.start += self.bytes;
                edit.span.end += self.bytes;
            }
        }
        warning
    }
}

/// A `<style>` block extracted from an embedded markup file: a byte range of the
/// original source linted as a standalone stylesheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StyleSection<'a> {
    text: &'a str,
    /// Byte offset of `text` in the original source.
    start: usize,
    syntax: Syntax,
}

/// Sections in source order. Skips `<script>` bodies and HTML comments, blank
/// blocks, `<style src="…">`, and unsupported `lang` values (stylus, …).
fn style_sections(source: &str, kind: FileKind, default_syntax: Syntax) -> Vec<StyleSection<'_>> {
    let bytes = source.as_bytes();
    let mut sections = Vec::new();
    let mut pos = if kind == FileKind::Astro {
        frontmatter_end(source)
    } else {
        0
    };
    while let Some(offset) = memchr(b'<', &bytes[pos..]) {
        let lt = pos + offset;
        let rest = &bytes[lt..];
        if rest.starts_with(b"<!--") {
            match memmem::find(&bytes[lt + 4..], b"-->") {
                Some(end) => pos = lt + 4 + end + 3,
                None => break,
            }
        } else if opens_tag(rest, b"script") {
            let Some(gt) = open_tag_end(bytes, lt + 7) else {
                break;
            };
            if bytes[gt - 1] == b'/' {
                pos = gt + 1;
            } else if let Some(close) = find_closing_tag(bytes, gt + 1, b"script") {
                pos = close + "</script".len();
            } else {
                break;
            }
        } else if opens_tag(rest, b"style") {
            let Some(gt) = open_tag_end(bytes, lt + 6) else {
                break;
            };
            let attrs = &source[lt + 6..gt];
            if attrs.ends_with('/') {
                pos = gt + 1;
                continue;
            }
            let Some(close) = find_closing_tag(bytes, gt + 1, b"style") else {
                break;
            };
            pos = close + "</style".len();
            if let Some(section) = make_section(source, gt + 1, close, attrs, default_syntax) {
                sections.push(section);
            }
        } else {
            pos = lt + 1;
        }
    }
    sections
}

fn make_section<'a>(
    source: &'a str,
    start: usize,
    end: usize,
    attrs: &str,
    default_syntax: Syntax,
) -> Option<StyleSection<'a>> {
    let attributes = parse_attributes(attrs);
    let find = |name: &str| {
        attributes
            .iter()
            .find(|attribute| attribute.0.eq_ignore_ascii_case(name))
    };
    if find("src").is_some() {
        return None;
    }
    let syntax = match find("lang") {
        Some((_, Some(value))) => syntax_for_lang(value)?,
        _ => default_syntax,
    };
    let text = &source[start..end];
    (!text.trim().is_empty()).then_some(StyleSection {
        text,
        start,
        syntax,
    })
}

fn syntax_for_lang(lang: &str) -> Option<Syntax> {
    match lang.trim().to_ascii_lowercase().as_str() {
        "css" | "postcss" | "pcss" => Some(Syntax::Css),
        "scss" => Some(Syntax::Scss),
        "sass" => Some(Syntax::Sass),
        "less" => Some(Syntax::Less),
        _ => None,
    }
}

/// `<name` followed by whitespace, `>` or `/` (so `<styles>` is not `<style>`).
fn opens_tag(rest: &[u8], name: &[u8]) -> bool {
    let end = 1 + name.len();
    rest.len() > end
        && rest[1..end].eq_ignore_ascii_case(name)
        && (rest[end].is_ascii_whitespace() || matches!(rest[end], b'>' | b'/'))
}

/// Index of the `>` that closes the open tag; quoted attribute values may
/// contain `>`.
fn open_tag_end(bytes: &[u8], from: usize) -> Option<usize> {
    let mut quote = None;
    for (index, &byte) in bytes.iter().enumerate().skip(from) {
        match quote {
            Some(q) if byte == q => quote = None,
            Some(_) => {}
            None => match byte {
                b'"' | b'\'' => quote = Some(byte),
                b'>' => return Some(index),
                _ => {}
            },
        }
    }
    None
}

/// Index of `</name` (ASCII case-insensitive) at or after `from`.
fn find_closing_tag(bytes: &[u8], from: usize, name: &[u8]) -> Option<usize> {
    let mut pos = from;
    while let Some(offset) = memchr(b'<', bytes.get(pos..)?) {
        let lt = pos + offset;
        let name_end = lt + 2 + name.len();
        if bytes.get(lt + 1) == Some(&b'/')
            && bytes
                .get(lt + 2..name_end)
                .is_some_and(|candidate| candidate.eq_ignore_ascii_case(name))
        {
            return Some(lt);
        }
        pos = lt + 1;
    }
    None
}

fn parse_attributes(attrs: &str) -> Vec<(&str, Option<&str>)> {
    let bytes = attrs.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && !matches!(bytes[i], b'=' | b'/')
        {
            i += 1;
        }
        if name_start == i {
            break;
        }
        let name = &attrs[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes.get(i) != Some(&b'=') {
            out.push((name, None));
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        match bytes.get(i) {
            Some(&quote) if quote == b'"' || quote == b'\'' => {
                let value_start = i + 1;
                let value_end = attrs[value_start..]
                    .find(quote as char)
                    .map_or(attrs.len(), |p| value_start + p);
                out.push((name, Some(&attrs[value_start..value_end])));
                i = value_end + 1;
            }
            _ => {
                let value_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                out.push((name, Some(&attrs[value_start..i])));
            }
        }
    }
    out
}

/// Byte offset just after the closing `---` fence of an Astro frontmatter, or
/// 0 when there is none. The JS inside may mention `<style>`.
fn frontmatter_end(source: &str) -> usize {
    let body = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut offset = source.len() - body.len();
    let mut lines = body.split_inclusive('\n');
    match lines.next() {
        Some(first) if first.trim_end() == "---" => offset += first.len(),
        _ => return 0,
    }
    for line in lines {
        offset += line.len();
        if line.trim_end() == "---" {
            return offset;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::super::file_kind::FileKind;
    use super::{
        FixMode, INTERNAL_ERROR_RULE, Outcome, RunOptions, edit_infos, guarded, lint_file_text,
        sort_warnings,
    };
    use crate::{
        config::{Config, ConfigStore, ResolvedConfig},
        diagnostic::StylelintWarning,
        lint::LintPatch,
    };
    use std::sync::Arc;

    fn resolved(config: &str) -> Arc<ResolvedConfig> {
        ConfigStore::new(Config::from_json_str(config).unwrap(), LintPatch::default()).resolve(None)
    }

    fn fixing() -> RunOptions {
        RunOptions {
            quiet: false,
            fix: Some(FixMode::Strict),
        }
    }

    fn warning(line: usize, column: usize, rule: &'static str) -> StylelintWarning {
        StylelintWarning {
            line,
            column,
            end_line: line,
            end_column: column,
            rule,
            severity: "error",
            text: String::new(),
            fix: None,
        }
    }

    #[test]
    fn panic_becomes_an_internal_error_warning() {
        let outcome: Outcome = guarded("a {}", fixing(), || panic!("boom"));
        assert_eq!(outcome.warnings.len(), 1);
        assert_eq!(outcome.warnings[0].rule, INTERNAL_ERROR_RULE);
        assert!(outcome.warnings[0].text.contains("boom"));
        assert_eq!(outcome.fixed.as_deref(), Some("a {}"));
    }

    #[test]
    fn warnings_sort_by_position_then_rule() {
        let mut list = vec![warning(2, 1, "a"), warning(1, 5, "z"), warning(1, 5, "b")];
        sort_warnings(&mut list);
        let order: Vec<_> = list.iter().map(|w| (w.line, w.rule)).collect();
        assert_eq!(order, [(1, "b"), (1, "z"), (2, "a")]);
    }

    const BLOCK_NO_EMPTY: &str = r#"{"rules":{"block-no-empty":true}}"#;

    #[test]
    fn style_warnings_use_file_lines() {
        let source = "<template><p/></template>\n<style>\na {}\n</style>\n";
        let run = RunOptions::default();
        let out = lint_file_text(source, FileKind::Vue, None, &resolved(BLOCK_NO_EMPTY), run);
        assert_eq!(out.warnings.len(), 1);
        assert_eq!(out.warnings[0].line, 3);
    }

    #[test]
    fn first_line_columns_are_offset_in_scalars() {
        let run = RunOptions::default();
        let config = resolved(BLOCK_NO_EMPTY);
        let prefix = "<p>色</p><style>";
        let embedded = lint_file_text(
            &format!("{prefix}a {{}}</style>"),
            FileKind::Html,
            None,
            &config,
            run,
        );
        let plain = lint_file_text("a {}", FileKind::Css, None, &config, run);
        assert_eq!(embedded.warnings[0].line, 1);
        assert_eq!(
            embedded.warnings[0].column,
            plain.warnings[0].column + prefix.chars().count()
        );
        assert_eq!(
            embedded.warnings[0].end_column,
            plain.warnings[0].end_column + prefix.chars().count()
        );
    }

    #[test]
    fn fixes_are_spliced_back_into_the_file() {
        let source = "<p>x</p>\n<style>\na { color: #ffffff; }\n</style>\n<style lang=\"scss\">\nb { color: #ffffff; }\n</style>\n";
        let config = resolved(r#"{"rules":{"color-hex-length":"short"}}"#);
        let out = lint_file_text(source, FileKind::Svelte, None, &config, fixing());
        assert_eq!(
            out.fixed.as_deref(),
            Some(
                "<p>x</p>\n<style>\na { color: #fff; }\n</style>\n<style lang=\"scss\">\nb { color: #fff; }\n</style>\n"
            )
        );
    }

    #[test]
    fn fix_warnings_follow_earlier_size_changes() {
        // The first fix shortens the line, so the remaining warning of the
        // second section moves left in the fixed file.
        let source = "<style>a { color: #ffffff; }</style><style>b {}</style>";
        let config = resolved(r#"{"rules":{"color-hex-length":"short","block-no-empty":true}}"#);
        let out = lint_file_text(source, FileKind::Html, None, &config, fixing());
        let fixed_text = "<style>a { color: #fff; }</style><style>b {}</style>";
        assert_eq!(out.fixed.as_deref(), Some(fixed_text));
        let plain = lint_file_text("b {}", FileKind::Css, None, &config, RunOptions::default());
        let prefix = "<style>a { color: #fff; }</style><style>".chars().count();
        assert_eq!(out.warnings.len(), 1);
        assert_eq!(out.warnings[0].line, 1);
        assert_eq!(out.warnings[0].column, plain.warnings[0].column + prefix);
    }

    #[test]
    fn section_edit_info_is_in_whole_file_utf16_coordinates() {
        let source = "<p>色😀</p>\n<style>\na { color: #ffffff; }\n</style>\n";
        let config = resolved(r#"{"rules":{"color-hex-length":"short"}}"#);
        let out = lint_file_text(source, FileKind::Vue, None, &config, RunOptions::default());
        let infos = edit_infos(source, &out.warnings);
        let info = infos[0].as_ref().expect("edit info for the section fix");
        let mut units: Vec<u16> = source.encode_utf16().collect();
        units.splice(
            info.range[0] as usize..info.range[1] as usize,
            info.text.encode_utf16(),
        );
        assert_eq!(
            String::from_utf16(&units).unwrap(),
            "<p>色😀</p>\n<style>\na { color: #fff; }\n</style>\n"
        );
    }

    #[test]
    fn markup_without_styles_is_clean_and_unchanged() {
        let out = lint_file_text(
            "<p>hi</p>",
            FileKind::Html,
            None,
            &resolved(BLOCK_NO_EMPTY),
            fixing(),
        );
        assert!(out.warnings.is_empty());
        assert_eq!(out.fixed.as_deref(), Some("<p>hi</p>"));
    }

    #[test]
    fn fatal_syntax_error_returns_the_text_unchanged() {
        let source = "a { color: red;";
        let out = lint_file_text(
            source,
            FileKind::Css,
            None,
            &resolved(BLOCK_NO_EMPTY),
            fixing(),
        );
        assert_eq!(out.fixed.as_deref(), Some(source));
    }

    #[test]
    fn ignore_disables_lets_fixes_through_directives() {
        let source = "/* stylelint-disable color-hex-length */\na { color: #ffffff; }\n";
        let plain = resolved(r#"{"rules":{"color-hex-length":"short"}}"#);
        let ignoring = resolved(r#"{"rules":{"color-hex-length":"short"},"ignoreDisables":true}"#);
        let kept = lint_file_text(source, FileKind::Css, None, &plain, fixing());
        assert_eq!(kept.fixed.as_deref(), Some(source));
        let fixed = lint_file_text(source, FileKind::Css, None, &ignoring, fixing());
        assert!(fixed.fixed.unwrap().contains("#fff;"));
    }
}

#[cfg(test)]
mod section_tests {
    use super::super::file_kind::FileKind;
    use super::{StyleSection, style_sections};
    use oxc_css_parser::Syntax;

    fn sections(source: &str, kind: FileKind) -> Vec<StyleSection<'_>> {
        style_sections(source, kind, Syntax::Css)
    }

    #[test]
    fn extracts_every_style_block_with_offsets() {
        let source = "<template><p/></template>\n<style>\na {}\n</style>\n<style lang=\"scss\" scoped>\nb { c { d: e } }\n</style>\n";
        let found = sections(source, FileKind::Vue);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].text, "\na {}\n");
        assert_eq!(found[0].syntax, Syntax::Css);
        assert_eq!(found[1].syntax, Syntax::Scss);
        for section in &found {
            assert!(source[section.start..].starts_with(section.text));
        }
    }

    #[test]
    fn skips_scripts_comments_and_unsupported_blocks() {
        let source = concat!(
            "<!-- <style>a{}</style> -->\n",
            "<script>const s = '<style>b{}</style>';</script>\n",
            "<style lang=\"stylus\">c\n  d e</style>\n",
            "<style src=\"./x.css\"></style>\n",
            "<style>   </style>\n",
            "<styles>f{}</styles>\n",
            "<style>g { h: i }</style>\n",
        );
        let found = sections(source, FileKind::Html);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].text, "g { h: i }");
    }

    #[test]
    fn tags_are_case_insensitive_and_quotes_may_contain_gt() {
        let source = "<STYLE data-x=\"a>b\" LANG='less'>@a: 1;</STYLE>";
        let found = sections(source, FileKind::Html);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].text, "@a: 1;");
        assert_eq!(found[0].syntax, Syntax::Less);
    }

    #[test]
    fn astro_frontmatter_is_not_scanned() {
        let source = "---\nconst s = '<style>x{}</style>';\n---\n<style>a { b: c }</style>\n";
        let found = sections(source, FileKind::Astro);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].text, "a { b: c }");
    }

    #[test]
    fn unclosed_or_self_closing_style_yields_nothing() {
        assert!(sections("<style>a {}", FileKind::Html).is_empty());
        assert!(sections("<style />", FileKind::Svelte).is_empty());
    }
}
