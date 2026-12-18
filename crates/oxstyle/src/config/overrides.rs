//! Selecting the `overrides[]` entries that apply to a file. Globs are compiled once and
//! the result is a bit mask. The mask is the cache key in `ConfigStore`: files with the
//! same set of matching overrides share one resolved configuration.

use std::path::{Path, PathBuf};

use ignore::overrides::{Override, OverrideBuilder};

use super::load::normalize;

/// The mask is a `u64`, hence the limit.
pub(super) const MAX_OVERRIDES: usize = 64;

pub(super) fn compile(root: &Path, patterns: &[String]) -> Result<Override, ignore::Error> {
    let mut builder = OverrideBuilder::new(root);
    for pattern in patterns {
        builder.add(pattern)?;
    }
    builder.build()
}

pub(super) struct OverrideSelector {
    cwd: PathBuf,
    matchers: Vec<Override>,
}

impl OverrideSelector {
    /// # Panics
    ///
    /// If there are more than [`MAX_OVERRIDES`] matchers: the mask would silently wrap.
    /// `raw::build` truncates the list before it gets here, so this is a programming error.
    pub(super) fn new(cwd: PathBuf, matchers: Vec<Override>) -> Self {
        assert!(
            matchers.len() <= MAX_OVERRIDES,
            "at most {MAX_OVERRIDES} overrides are supported, got {}",
            matchers.len()
        );
        Self { cwd, matchers }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.matchers.is_empty()
    }

    /// Bit `i` is set when `overrides[i]` matches the file.
    ///
    /// Relative paths are joined to the working directory; `.` and `..` segments are
    /// resolved lexically (symlinks are not followed). Allocates only when one of those
    /// steps is needed.
    pub(super) fn select(&self, path: &Path) -> u64 {
        let joined;
        let path = if path.is_absolute() {
            path
        } else {
            joined = self.cwd.join(path);
            joined.as_path()
        };
        let path = normalize(path);
        let mut mask = 0u64;
        for (index, matcher) in self.matchers.iter().enumerate() {
            if matcher.matched(&*path, false).is_whitelist() {
                mask |= 1u64 << index;
            }
        }
        mask
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::load::current_dir;

    fn globs(patterns: &[&str]) -> Vec<String> {
        patterns.iter().map(|p| (*p).to_owned()).collect()
    }

    fn selector_for(root: &Path, patterns: &[&str]) -> OverrideSelector {
        let matcher = compile(root, &globs(patterns)).unwrap();
        OverrideSelector::new(root.to_path_buf(), vec![matcher])
    }

    #[test]
    fn mask_has_one_bit_per_matching_override() {
        let root = current_dir();
        let scss = compile(&root, &globs(&["*.scss"])).unwrap();
        let src = compile(&root, &globs(&["src/**", "!src/vendor/**"])).unwrap();
        let selector = OverrideSelector::new(root.clone(), vec![scss, src]);
        assert_eq!(selector.select(&root.join("x.scss")), 0b01);
        assert_eq!(selector.select(Path::new("src/a.css")), 0b10);
        assert_eq!(selector.select(Path::new("src/a.scss")), 0b11);
        assert_eq!(selector.select(Path::new("src/vendor/a.scss")), 0b01);
        assert_eq!(selector.select(Path::new("lib/a.css")), 0);
    }

    #[test]
    fn relative_and_absolute_paths_select_the_same_overrides() {
        let root = current_dir();
        let selector = selector_for(&root, &["src/**"]);
        let relative = Path::new("src").join("a.css");
        let absolute = root.join("src").join("a.css");
        assert_eq!(selector.select(&relative), 1);
        assert_eq!(selector.select(&absolute), 1);
    }

    #[test]
    fn parent_segments_are_resolved_before_matching() {
        let root = current_dir();
        let selector = selector_for(&root, &["src/**"]);
        assert_eq!(selector.select(Path::new("lib/../src/a.css")), 1);
        assert_eq!(selector.select(Path::new("src/../lib/a.css")), 0);
        assert_eq!(
            selector.select(&root.join("lib").join("..").join("src").join("a.css")),
            1
        );
    }

    #[test]
    fn double_star_matches_any_depth() {
        let root = current_dir();
        let selector = selector_for(&root, &["legacy/**"]);
        let deep = root.join("legacy").join("x").join("y").join("z.css");
        assert_eq!(selector.select(&deep), 1);
    }

    #[test]
    fn anchored_globs_are_rooted_at_the_config_directory() {
        let cwd = current_dir();
        let root = cwd.join("config-root");
        let selector = OverrideSelector::new(
            cwd.clone(),
            vec![compile(&root, &globs(&["src/**"])).unwrap()],
        );
        let inside = root.join("src").join("a.css");
        let outside = cwd.join("other").join("src").join("a.css");
        assert_eq!(selector.select(&inside), 1);
        assert_eq!(selector.select(&outside), 0);
        // Relative paths are resolved against the working directory, not the glob root.
        assert_eq!(selector.select(&Path::new("src").join("a.css")), 0);
    }

    #[test]
    fn later_negation_excludes_an_earlier_match() {
        let root = current_dir();
        let selector = selector_for(&root, &["*.css", "!*.min.css"]);
        assert_eq!(selector.select(&root.join("a.css")), 1);
        assert_eq!(selector.select(&root.join("a.min.css")), 0);
    }

    #[test]
    fn negation_only_patterns_never_match() {
        // This is why `raw.rs` rejects `files` lists without a non-negated glob.
        let root = current_dir();
        let selector = selector_for(&root, &["!*.min.css"]);
        assert_eq!(selector.select(&root.join("a.css")), 0);
        assert_eq!(selector.select(&root.join("a.min.css")), 0);
    }

    #[test]
    fn all_sixty_four_bits_are_usable() {
        let root = current_dir();
        let matchers = std::iter::repeat_with(|| compile(&root, &globs(&["*.css"])).unwrap())
            .take(MAX_OVERRIDES)
            .collect();
        let selector = OverrideSelector::new(root.clone(), matchers);
        assert_eq!(selector.select(&root.join("a.css")), u64::MAX);
        assert_eq!(selector.select(&root.join("a.txt")), 0);
    }

    #[test]
    #[should_panic(expected = "overrides are supported")]
    fn more_than_sixty_four_matchers_are_rejected() {
        let root = current_dir();
        let matchers = std::iter::repeat_with(|| compile(&root, &globs(&["*.css"])).unwrap())
            .take(MAX_OVERRIDES + 1)
            .collect();
        let _ = OverrideSelector::new(root, matchers);
    }

    #[test]
    fn invalid_glob_is_reported() {
        assert!(compile(&current_dir(), &globs(&["["])).is_err());
    }

    #[test]
    fn empty_selector_selects_nothing() {
        let selector = OverrideSelector::new(current_dir(), Vec::new());
        assert!(selector.is_empty());
        assert_eq!(selector.select(Path::new("a.css")), 0);
    }
}
