//! Which paths belong to Git itself, not to the files it tracks.

use std::path::Path;

/// Variables that point `git` at a repository. `git commit` sets some of them
/// for its editor, which may be Ruvi.
pub(crate) const REPOSITORY_ENV: [&str; 8] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_DIR",
    "GIT_INDEX_FILE",
    "GIT_NAMESPACE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
];

/// Characters HFS+ ignores in file names, as Git lists them.
const HFS_IGNORED: &[char] = &[
    '\u{200c}', '\u{200d}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}',
    '\u{202e}', '\u{206a}', '\u{206b}', '\u{206c}', '\u{206d}', '\u{206e}', '\u{206f}', '\u{feff}',
];
/// How the Windows short names of a `.git` begin, before a number.
const SHORT_NAME: &str = "git~";

/// Whether `path` is a `.git`, or inside a Git directory, whatever that is
/// called. A worktree kept inside a Git directory doesn't count.
///
/// Follows no links: resolve them first.
#[must_use]
pub fn is_git_internal(path: &Path) -> bool {
    for dir in path.ancestors() {
        let named = dir
            .file_name()
            .is_some_and(|name| is_dot_git(&name.to_string_lossy()));
        if named || is_git_dir(dir) {
            return true;
        }
        if dir.join(".git").symlink_metadata().is_ok() {
            return false;
        }
    }
    false
}

/// Whether some file system opens `.git` when asked for `name`. The answer
/// is the same everywhere, since a disk of any system can be mounted.
fn is_dot_git(name: &str) -> bool {
    let name: String = name.chars().filter(|c| !HFS_IGNORED.contains(c)).collect();
    // Windows drops dots and spaces at the end, and reads what follows a
    // colon as a stream of the file.
    let name = name.split(':').next().unwrap_or_default();
    let name = name.trim_end_matches(['.', ' ']).to_ascii_lowercase();
    name == ".git"
        || name
            .strip_prefix(SHORT_NAME)
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether Git would take `dir` itself for a repository, or for the data of
/// a worktree.
fn is_git_dir(dir: &Path) -> bool {
    let has = |name: &str| dir.join(name).symlink_metadata().is_ok();
    has("HEAD") && (has("commondir") || (has("objects") && has("refs")))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::*;

    /// Creates `dir` with what makes Git take it for a repository.
    fn git_dir(dir: &Path) {
        for folder in ["objects", "refs", "hooks"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        fs::write(dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    }

    #[test]
    fn every_spelling_of_dot_git_counts() {
        let dir = tempdir().unwrap();
        for name in [
            ".git",
            ".GIT",
            ".Git",
            // Windows drops these endings, and reads streams after a colon.
            ".git.",
            ".git ",
            ".git. .",
            ".git::$INDEX_ALLOCATION",
            // Windows short names.
            "git~1",
            "GIT~2",
            // macOS ignores these characters.
            ".g\u{200c}it",
            "\u{feff}.git",
        ] {
            for path in [
                name.to_owned(),
                format!("{name}/config"),
                format!("a/{name}/hooks/x"),
            ] {
                assert!(is_git_internal(&dir.path().join(&path)), "{path:?}");
            }
        }
    }

    #[test]
    fn files_that_only_look_like_it_do_not_count() {
        let dir = tempdir().unwrap();
        for path in [
            ".gitignore",
            ".gitattributes",
            ".gitmodules",
            ".github/workflows/ci.yml",
            ".githooks/pre-commit",
            "git/config",
            "src/git.rs",
            "a.git/config",
            "git~x",
            "git~",
            "HEAD",
        ] {
            assert!(!is_git_internal(&dir.path().join(path)), "{path:?}");
        }
    }

    #[test]
    fn a_git_directory_counts_under_any_name() {
        let dir = tempdir().unwrap();
        let bare = dir.path().join("store");
        git_dir(&bare);
        let linked = dir.path().join("linked");
        fs::create_dir(&linked).unwrap();
        fs::write(linked.join("HEAD"), "ref: refs/heads/x\n").unwrap();
        fs::write(linked.join("commondir"), "../store\n").unwrap();
        for path in [
            "store/config",
            "store/hooks/pre-commit",
            "store/new/x",
            "linked/config",
        ] {
            assert!(is_git_internal(&dir.path().join(path)), "{path:?}");
        }
        assert!(!is_git_internal(&dir.path().join("src/a.rs")));
    }

    /// Some people keep the worktrees of a repository inside it.
    #[test]
    fn a_worktree_inside_a_git_directory_does_not_count() {
        let dir = tempdir().unwrap();
        for store in ["project", ".git"] {
            let store = dir.path().join(store);
            git_dir(&store);
            let worktree = store.join("main");
            fs::create_dir(&worktree).unwrap();
            fs::write(worktree.join(".git"), "gitdir: x\n").unwrap();
            assert!(!is_git_internal(&worktree.join("src/a.rs")));
            assert!(is_git_internal(&worktree.join(".git")));
            assert!(is_git_internal(&store.join("config")));
        }
    }
}
