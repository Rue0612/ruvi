use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for (rel, body) in [
        ("src/main.rs", ""),
        ("src/lib.rs", ""),
        ("src/deep/mod.rs", ""),
        ("README.md", ""),
        (".hidden", ""),
        (".git/config", ""),
        ("target/out.o", ""),
        (".gitignore", "target/\n"),
    ] {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }
    dir
}

fn names(index: &FileIndex, hits: &[usize]) -> Vec<String> {
    hits.iter()
        .map(|&i| index.file(i).unwrap().to_owned())
        .collect()
}

#[test]
fn scan_honors_gitignore_and_hides_dotfiles() {
    let dir = project();
    let index = FileIndex::scan(dir.path(), false);
    let all = names(&index, &(0..index.len()).collect::<Vec<_>>());
    assert_eq!(
        all,
        ["README.md", "src/deep/mod.rs", "src/lib.rs", "src/main.rs"]
    );
    assert!(!index.is_truncated());
}

#[test]
fn scan_can_show_hidden_but_never_git_dir() {
    let dir = project();
    let index = FileIndex::scan(dir.path(), true);
    let all = names(&index, &(0..index.len()).collect::<Vec<_>>());
    assert!(all.contains(&".hidden".to_owned()));
    assert!(all.contains(&".gitignore".to_owned()));
    assert!(!all.iter().any(|f| f.starts_with(".git/")));
    assert!(!all.iter().any(|f| f.starts_with("target/")));
}

#[test]
fn scan_cancellable_stops_when_cancelled() {
    let dir = project();
    let cancelled = AtomicBool::new(true);
    let result =
        FileIndex::scan_cancellable(dir.path(), false, || cancelled.load(Ordering::Relaxed));
    assert!(result.is_none());

    cancelled.store(false, Ordering::Relaxed);
    let result =
        FileIndex::scan_cancellable(dir.path(), false, || cancelled.load(Ordering::Relaxed));
    assert_eq!(result.unwrap().len(), 4);
}

#[test]
fn empty_query_keeps_path_order_and_query_ranks_best_first() {
    let dir = project();
    let index = FileIndex::scan(dir.path(), false);
    let mut ranker = Ranker::new();
    assert_eq!(ranker.rank(&index, "").len(), 4);
    let hits = names(&index, &ranker.rank(&index, "main"));
    assert_eq!(hits.first().map(String::as_str), Some("src/main.rs"));
    let hits = names(&index, &ranker.rank(&index, "mod"));
    assert_eq!(hits, ["src/deep/mod.rs"]);
    assert_eq!(ranker.rank(&index, "zzzz"), [] as [usize; 0]);
}

#[test]
fn smart_case_and_match_positions() {
    let dir = project();
    let index = FileIndex::scan(dir.path(), false);
    let mut ranker = Ranker::new();
    assert_eq!(names(&index, &ranker.rank(&index, "readme")), ["README.md"]);
    assert_eq!(ranker.rank(&index, "Main"), [] as [usize; 0]);
    assert_eq!(ranker.match_positions("src/main.rs", "main"), [4, 5, 6, 7]);
    assert_eq!(ranker.match_positions("src/main.rs", "sm"), [0, 4]);
    assert_eq!(
        ranker.match_positions("src/main.rs", "rs main"),
        [4, 5, 6, 7, 9, 10]
    );
    assert_eq!(ranker.match_positions("src/main.rs", ""), [] as [usize; 0]);
}

#[test]
fn name_and_word_starts_beat_scattered_matches() {
    let dir = tempfile::tempdir().unwrap();
    for rel in [
        "src/domain.rs",
        "src/main.rs",
        "mainframe/notes.txt",
        "a/b/my_app_main.rs",
    ] {
        let p = dir.path().join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "").unwrap();
    }
    let index = FileIndex::scan(dir.path(), false);
    let mut ranker = Ranker::new();
    let hits = names(&index, &ranker.rank(&index, "main"));
    assert_eq!(hits[0], "src/main.rs", "{hits:?}");
    assert_eq!(hits.last().map(String::as_str), Some("src/domain.rs"));
    let hits = names(&index, &ranker.rank(&index, "sm"));
    assert_eq!(hits[0], "src/main.rs", "{hits:?}");
}

#[test]
fn unicode_and_every_term_must_match() {
    let dir = tempfile::tempdir().unwrap();
    for rel in ["ação/ÉPICO.md", "ação/notas.md"] {
        let p = dir.path().join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "").unwrap();
    }
    let index = FileIndex::scan(dir.path(), false);
    let mut ranker = Ranker::new();
    assert_eq!(
        names(&index, &ranker.rank(&index, "épico")),
        ["ação/ÉPICO.md"]
    );
    assert_eq!(names(&index, &ranker.rank(&index, "ação md")).len(), 2);
    assert_eq!(ranker.rank(&index, "ação zzz"), [] as [usize; 0]);
}

#[test]
fn path_resolves_against_root() {
    let dir = project();
    let index = FileIndex::scan(dir.path(), false);
    let idx = (0..index.len())
        .find(|&i| index.file(i) == Some("src/lib.rs"))
        .unwrap();
    assert_eq!(index.path(idx), Some(dir.path().join("src/lib.rs")));
}

/// Why: a project can hold rules that never end, such as a pipe or a link to
/// a device. The scan would wait for ever, or fill the memory.
#[cfg(target_os = "linux")]
#[test]
fn rules_that_never_end_do_not_hold_the_scan() {
    for (rules, listed) in [
        (".gitignore", &["a.rs", "sub/b.rs"][..]),
        (".ignore", &["a.rs", "sub/b.rs"]),
        (".git/info/exclude", &["a.rs", "sub/b.rs"]),
        ("sub/.gitignore", &["a.rs"]),
    ] {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["sub", ".git/info"] {
            fs::create_dir_all(dir.path().join(folder)).unwrap();
        }
        for file in ["a.rs", "sub/b.rs"] {
            fs::write(dir.path().join(file), "x").unwrap();
        }
        let made = std::process::Command::new("mkfifo")
            .arg(dir.path().join(rules))
            .status();
        assert!(made.unwrap().success());
        let (done, result) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for root in [dir.path().to_path_buf(), dir.path().join("sub")] {
                // The test may be over.
                let _ = done.send(FileIndex::scan(&root, false).files);
            }
        });
        let next = || {
            let limit = std::time::Duration::from_secs(10);
            result
                .recv_timeout(limit)
                .unwrap_or_else(|_| panic!("held by {rules}"))
        };
        assert_eq!(next(), listed, "{rules}");
        assert_eq!(next(), ["b.rs"], "{rules}, from the folder inside");
    }
}

/// Why: some people turn rules off with a link to `/dev/null`, and a folder
/// can have any name.
#[cfg(unix)]
#[test]
fn rules_that_say_nothing_hide_nothing() {
    let dir = project();
    let root = dir.path();
    std::os::unix::fs::symlink("/dev/null", root.join("src/.gitignore")).unwrap();
    fs::create_dir(root.join("src/deep/.ignore")).unwrap();
    fs::create_dir(root.join(".ignore")).unwrap();
    let listed = ["README.md", "src/deep/mod.rs", "src/lib.rs", "src/main.rs"];
    assert_eq!(FileIndex::scan(root, false).files, listed);
}

#[test]
fn oversized_gitignore_hides_subdirectory_and_empty_gitignore_is_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for (rel, body) in [
        ("a.rs", ""),
        ("empty/.gitignore", ""),
        ("empty/keep.rs", ""),
        ("huge/skip.rs", ""),
    ] {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }
    let oversized = vec![b'#'; 1024 * 1024 + 1];
    fs::write(root.join("huge/.gitignore"), oversized).unwrap();

    assert_eq!(
        FileIndex::scan(root, false).files,
        ["a.rs", "empty/keep.rs"]
    );
}

#[cfg(target_os = "linux")]
#[test]
fn worktree_commondir_exclude_fifo_does_not_hold_scan() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let common_git = root.join("common-git");
    let wt_git = common_git.join("worktrees/wt");
    let wt_dir = root.join("sub");
    fs::create_dir_all(common_git.join("info")).unwrap();
    fs::create_dir_all(&wt_git).unwrap();
    fs::create_dir_all(&wt_dir).unwrap();
    fs::write(root.join("a.rs"), "x").unwrap();
    fs::write(wt_dir.join("b.rs"), "x").unwrap();
    fs::write(
        wt_dir.join(".git"),
        format!("gitdir: {}\n", wt_git.display()),
    )
    .unwrap();
    fs::write(wt_git.join("commondir"), "../..\n").unwrap();

    let made = std::process::Command::new("mkfifo")
        .arg(common_git.join("info/exclude"))
        .status();
    assert!(made.unwrap().success());

    let (done, result) = std::sync::mpsc::channel();
    let scan_root = root.to_path_buf();
    std::thread::spawn(move || {
        let _ = done.send(FileIndex::scan(&scan_root, false).files);
    });
    let listed = result
        .recv_timeout(std::time::Duration::from_secs(10))
        .unwrap_or_else(|_| panic!("held by worktree info/exclude fifo"));
    assert!(listed.contains(&"a.rs".to_owned()));
    assert!(!listed.contains(&"sub/b.rs".to_owned()));
}

#[cfg(unix)]
#[test]
fn dot_git_symlink_to_dev_null_hides_nothing() {
    let dir = project();
    let root = dir.path();
    std::os::unix::fs::symlink("/dev/null", root.join("src/.git")).unwrap();
    std::os::unix::fs::symlink("/dev/null", root.join("src/deep/.git")).unwrap();
    let listed = ["README.md", "src/deep/mod.rs", "src/lib.rs", "src/main.rs"];
    assert_eq!(FileIndex::scan(root, false).files, listed);
}
