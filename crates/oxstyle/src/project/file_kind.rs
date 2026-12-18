use std::path::Path;

use crate::Syntax;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileKind {
    Css,
    Scss,
    Sass,
    Less,
    Vue,
    Svelte,
    Astro,
    Html,
}

/// File extension (lowercase) to file kind mapping.
pub const EXTENSIONS: &[(&str, FileKind)] = &[
    ("css", FileKind::Css),
    ("pcss", FileKind::Css),
    ("postcss", FileKind::Css),
    ("scss", FileKind::Scss),
    ("sass", FileKind::Sass),
    ("sss", FileKind::Sass),
    ("sugarss", FileKind::Sass),
    ("less", FileKind::Less),
    ("vue", FileKind::Vue),
    ("svelte", FileKind::Svelte),
    ("astro", FileKind::Astro),
    ("html", FileKind::Html),
    ("htm", FileKind::Html),
    ("xhtml", FileKind::Html),
];

impl FileKind {
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?;
        EXTENSIONS
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(ext))
            .map(|&(_, kind)| kind)
    }

    /// Styles live inside markup (`<style>`) rather than filling the whole file.
    pub fn is_embedded(self) -> bool {
        matches!(self, Self::Vue | Self::Svelte | Self::Astro | Self::Html)
    }

    /// Default syntax for the file kind; embedded kinds use CSS (the section `lang`
    /// picks the dialect).
    pub fn syntax(self) -> Syntax {
        match self {
            Self::Scss => Syntax::Scss,
            Self::Sass => Syntax::Sass,
            Self::Less => Syntax::Less,
            Self::Css | Self::Vue | Self::Svelte | Self::Astro | Self::Html => Syntax::Css,
        }
    }
}

/// Syntax name from `--custom-syntax` / `customSyntax` (built-ins only; JS modules are unsupported).
pub fn syntax_from_name(name: &str) -> Option<Syntax> {
    match name {
        "css" | "postcss" | "postcss-safe-parser" => Some(Syntax::Css),
        "scss" | "postcss-scss" => Some(Syntax::Scss),
        "sass" | "sugarss" | "postcss-sass" => Some(Syntax::Sass),
        "less" | "postcss-less" => Some(Syntax::Less),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(path: &str) -> Option<FileKind> {
        FileKind::from_path(Path::new(path))
    }

    #[test]
    fn detects_by_extension_case_insensitively() {
        assert_eq!(kind("a.css"), Some(FileKind::Css));
        assert_eq!(kind("A.CSS"), Some(FileKind::Css));
        assert_eq!(kind("dir/a.pcss"), Some(FileKind::Css));
        assert_eq!(kind("a.scss"), Some(FileKind::Scss));
        assert_eq!(kind("a.sss"), Some(FileKind::Sass));
        assert_eq!(kind("a.less"), Some(FileKind::Less));
        assert_eq!(kind("a.vue"), Some(FileKind::Vue));
        assert_eq!(kind("a.Svelte"), Some(FileKind::Svelte));
        assert_eq!(kind("a.astro"), Some(FileKind::Astro));
        assert_eq!(kind("a.htm"), Some(FileKind::Html));
        assert_eq!(kind("a.txt"), None);
        assert_eq!(kind("css"), None);
    }

    #[test]
    fn embedded_kinds_use_css_syntax() {
        for k in [
            FileKind::Vue,
            FileKind::Svelte,
            FileKind::Astro,
            FileKind::Html,
        ] {
            assert!(k.is_embedded());
            assert!(matches!(k.syntax(), Syntax::Css));
        }
        assert!(!FileKind::Scss.is_embedded());
        assert!(matches!(FileKind::Scss.syntax(), Syntax::Scss));
    }

    #[test]
    fn syntax_names() {
        assert!(matches!(
            syntax_from_name("postcss-scss"),
            Some(Syntax::Scss)
        ));
        assert!(matches!(syntax_from_name("sugarss"), Some(Syntax::Sass)));
        assert!(syntax_from_name("stylus").is_none());
    }

    #[test]
    fn js_custom_syntax_modules_differ_from_stylelint_they_are_not_supported() {
        // D2: postcss-html and naive css-in-js are JS modules loaded at runtime; oxstyle
        // does not execute customSyntax modules, so these upstream cases are omitted.
        for name in [
            "postcss-html",
            "naiveCssInJs",
            "naive-css-in-js",
            "postcss-naive-css-in-js",
        ] {
            assert_eq!(syntax_from_name(name), None, "{name}");
        }
    }
}
