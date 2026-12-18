//! File discovery: path/glob resolution, ignore matching, directory walking.

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Component, Path, PathBuf},
};

use globset::{GlobBuilder, GlobMatcher};
use ignore::{WalkBuilder, gitignore::GitignoreBuilder};

pub(crate) use ignore::gitignore::Gitignore;

use super::file_kind::FileKind;

/// Why file discovery failed.
#[derive(Debug)]
pub(crate) enum WalkError {
    /// A path or glob from the command line is malformed.
    Usage(String),
    /// Nothing matched the inputs and empty input was not allowed.
    NoFilesMatched,
    Io {
        path: PathBuf,
        source: io::Error,
    },
    IoMessage {
        path: Option<PathBuf>,
        message: String,
    },
}

fn is_lintable(path: &Path) -> bool {
    FileKind::from_path(path).is_some()
}

/// `path` made absolute against `cwd`, with `..` resolved lexically.
pub(crate) fn absolute(cwd: &Path, path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in cwd.join(path).components() {
        if component == Component::ParentDir {
            result.pop();
        } else {
            result.push(component.as_os_str());
        }
    }
    result
}

/// Builds a Git-ignore matcher rooted at `base` from ignore files (missing ones are
/// skipped) and extra patterns.
pub(crate) fn ignore_matcher(
    base: &Path,
    files: &[PathBuf],
    patterns: &[String],
) -> Result<Gitignore, String> {
    let mut builder = GitignoreBuilder::new(base);
    for path in files {
        let path = base.join(path);
        if path.try_exists().map_err(|error| error.to_string())?
            && let Some(error) = builder.add(&path)
        {
            return Err(error.to_string());
        }
    }
    for pattern in patterns {
        builder
            .add_line(None, pattern)
            .map_err(|error| error.to_string())?;
    }
    builder.build().map_err(|error| error.to_string())
}

pub(crate) fn ignored_by(ignorer: &Gitignore, path: &Path) -> bool {
    path.strip_prefix(ignorer.path()).is_ok_and(|relative| {
        ignorer
            .matched_path_or_any_parents(relative, false)
            .is_ignore()
    })
}

pub(crate) fn default_ignored(path: &Path) -> bool {
    path.components()
        .any(|part| part.as_os_str() == "node_modules")
}

/// An input path split into the longest glob-free directory prefix and a glob for the rest.
struct FilePattern {
    root: PathBuf,
    matcher: Option<GlobMatcher>,
    max_depth: Option<usize>,
}

impl FilePattern {
    fn new(path: PathBuf) -> Result<Self, WalkError> {
        if path.exists() {
            return Ok(Self {
                root: path,
                matcher: None,
                max_depth: None,
            });
        }
        let mut parts = path.components().peekable();
        let mut root = PathBuf::new();
        while let Some(part) = parts.next_if(|part| {
            !part.as_os_str().to_str().is_some_and(|s| {
                s.contains(['*', '?', '[', '{']) || (!cfg!(windows) && s.contains('\\'))
            })
        }) {
            root.push(part.as_os_str());
        }
        let depth = parts.clone().count();
        let suffix: PathBuf = parts.collect();
        if depth == 0 {
            return Ok(Self {
                root,
                matcher: None,
                max_depth: None,
            });
        }
        let pattern = suffix
            .to_str()
            .ok_or_else(|| WalkError::Usage(format!("Invalid glob: {}", path.display())))?;
        let pattern = if cfg!(windows) {
            pattern.replace('\\', "/")
        } else {
            pattern.to_owned()
        };
        let glob = GlobBuilder::new(&pattern)
            .literal_separator(true)
            .backslash_escape(!cfg!(windows))
            .build()
            .map_err(|error| WalkError::Usage(error.to_string()))?;
        Ok(Self {
            root,
            matcher: Some(glob.compile_matcher()),
            max_depth: (!pattern.contains("**")).then_some(depth),
        })
    }

    fn matches(&self, path: &Path) -> bool {
        path.strip_prefix(&self.root).is_ok_and(|relative| {
            self.matcher
                .as_ref()
                .is_none_or(|matcher| matcher.is_match(relative))
        })
    }
}

/// Expands the command-line inputs (files, directories, globs, `!`-excludes) into the
/// sorted set of files to lint.
///
/// A bare directory is filtered by extension. Explicit files and glob matches are taken
/// as written. Directories named `node_modules` are skipped when `use_default_ignores`
/// is set; `.git` is always skipped.
pub(crate) fn resolve_files(
    paths: &[PathBuf],
    cwd: &Path,
    ignored: &Gitignore,
    use_default_ignores: bool,
    allow_empty_input: bool,
) -> Result<BTreeSet<PathBuf>, WalkError> {
    let mut files = BTreeSet::new();
    let mut excludes = Vec::new();

    for input in paths {
        let path = absolute(cwd, input);
        if let Some(exclude) = input.to_str().and_then(|value| value.strip_prefix('!'))
            && !path.exists()
        {
            excludes.push(FilePattern::new(absolute(cwd, Path::new(exclude)))?);
            continue;
        }
        let pattern = FilePattern::new(path)?;
        if use_default_ignores && default_ignored(&pattern.root) {
            continue;
        }
        let metadata = match fs::metadata(&pattern.root) {
            Ok(metadata) => metadata,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                continue;
            }
            Err(error) => {
                return Err(WalkError::Io {
                    path: pattern.root,
                    source: error,
                });
            }
        };
        if metadata.is_file() {
            if pattern.matcher.is_none() {
                files.insert(pattern.root);
            }
        } else if metadata.is_dir() {
            walk_directory(&pattern, use_default_ignores, &mut files)?;
        }
    }

    files.retain(|path| {
        !ignored_by(ignored, path) && !excludes.iter().any(|exclude| exclude.matches(path))
    });

    if files.is_empty() && !allow_empty_input {
        return Err(WalkError::NoFilesMatched);
    }
    Ok(files)
}

fn walk_directory(
    pattern: &FilePattern,
    use_default_ignores: bool,
    files: &mut BTreeSet<PathBuf>,
) -> Result<(), WalkError> {
    // A bare directory means "every stylesheet below it"; a glob is taken as written.
    let by_extension = pattern.matcher.is_none();
    let walk = WalkBuilder::new(&pattern.root)
        .standard_filters(false)
        .max_depth(pattern.max_depth)
        .filter_entry(move |entry| {
            let name = entry.file_name();
            name != ".git" && !(use_default_ignores && name == "node_modules")
        })
        .build();
    for entry in walk {
        let entry = entry.map_err(|error| WalkError::IoMessage {
            path: None,
            message: error.to_string(),
        })?;
        // The file type comes from the directory listing; only symlinks need a `stat`.
        let is_file = match entry.file_type() {
            Some(kind) if kind.is_symlink() => entry.path().is_file(),
            Some(kind) if !kind.is_dir() => true,
            _ => false,
        };
        if is_file && pattern.matches(entry.path()) && (!by_extension || is_lintable(entry.path()))
        {
            files.insert(entry.into_path());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("oxstyle-walk-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        fn touch(&self, relative: &str) {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }

        /// Resolves `inputs` (relative to the directory) and returns slash-separated
        /// paths relative to it.
        fn resolve(&self, inputs: &[&str]) -> Vec<String> {
            let paths: Vec<PathBuf> = inputs.iter().map(PathBuf::from).collect();
            let files = resolve_files(&paths, &self.0, &Gitignore::empty(), true, true).unwrap();
            files
                .iter()
                .map(|path| {
                    path.strip_prefix(&self.0)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/")
                })
                .collect()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn node_modules_is_detected_as_a_path_component() {
        assert!(default_ignored(Path::new("a/node_modules/b.css")));
        assert!(!default_ignored(Path::new("a/my_node_modules/b.css")));
    }

    #[test]
    fn absolute_resolves_parent_components() {
        let joined = absolute(Path::new("/p/q"), Path::new("../r/a.css"));
        assert!(joined.ends_with(Path::new("p").join("r").join("a.css")));
    }

    #[test]
    fn directories_are_walked_by_extension_including_hidden_ones() {
        let dir = TempDir::new("walk");
        for file in [
            "a.css",
            "b.txt",
            ".hidden/c.scss",
            "node_modules/d.css",
            ".git/e.css",
            "sub/f.less",
        ] {
            dir.touch(file);
        }
        assert_eq!(
            dir.resolve(&["."]),
            [".hidden/c.scss", "a.css", "sub/f.less"]
        );
    }

    #[test]
    fn explicit_files_are_kept_whatever_their_extension() {
        let dir = TempDir::new("explicit");
        dir.touch("notes.txt");
        assert_eq!(dir.resolve(&["notes.txt"]), ["notes.txt"]);
    }

    #[test]
    fn globs_are_not_filtered_by_extension() {
        let dir = TempDir::new("glob");
        for file in ["a.css", "b.txt", "deep/c.txt"] {
            dir.touch(file);
        }
        assert_eq!(dir.resolve(&["*.txt"]), ["b.txt"]);
    }

    #[test]
    fn exclusion_patterns_remove_matches() {
        let dir = TempDir::new("exclude");
        for file in ["a.css", "b.css"] {
            dir.touch(file);
        }
        assert_eq!(dir.resolve(&[".", "!b.css"]), ["a.css"]);
    }

    #[test]
    fn nothing_matched_is_an_error_unless_allowed() {
        let dir = TempDir::new("empty");
        let paths = [PathBuf::from("none")];
        let strict = resolve_files(&paths, &dir.0, &Gitignore::empty(), true, false);
        assert!(matches!(strict, Err(WalkError::NoFilesMatched)));
        let lenient = resolve_files(&paths, &dir.0, &Gitignore::empty(), true, true);
        assert!(lenient.unwrap().is_empty());
    }
}
