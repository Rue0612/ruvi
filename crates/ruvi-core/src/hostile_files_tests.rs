//! A project can hold a file that never ends, such as a pipe or a link to a
//! device. Ruvi reads some files of a project by itself, and must not wait for
//! one, or fill the memory with it.

use std::path::Path;
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use tempfile::{TempDir, tempdir};

use crate::disk_stamp::DiskStamp;
use crate::git_ignored::is_ignored;
use crate::git_signs::{Base, read_base_within};
use crate::needs::{Need, available};
use crate::project::resolve_editorconfig;
use crate::statusline::read_git_head;

/// Longer than every limit for Git.
const HELD: Duration = Duration::from_secs(20);

/// What `work` gives, when it isn't held.
fn in_time<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, result) = mpsc::channel();
    std::thread::spawn(move || {
        // The test may be over.
        let _ = done.send(work());
    });
    result.recv_timeout(HELD).expect("it is held")
}

fn soon() -> Instant {
    Instant::now() + HELD
}

fn pipe(at: &Path) {
    let made = Command::new("mkfifo").arg(at).status().unwrap();
    assert!(made.success());
}

/// A repository whose config makes Git wait for its own answer.
fn repository_that_holds_git() -> TempDir {
    let dir = tempdir().unwrap();
    let made = Command::new("git")
        .args(["init", "--quiet"])
        .arg(dir.path())
        .status();
    assert!(made.unwrap().success());
    std::fs::write(dir.path().join("a.rs"), "x").unwrap();
    let endless = "[include]\n\tpath = /proc/self/fd/1\n";
    std::fs::write(dir.path().join(".git/config"), endless).unwrap();
    dir
}

#[test]
fn the_branch_is_not_read_from_a_pipe() {
    let dir = tempdir().unwrap();
    pipe(&dir.path().join("HEAD"));
    assert_eq!(in_time(move || read_git_head(dir.path())), None);
}

#[test]
fn an_editorconfig_that_never_ends_counts_as_none() {
    let dir = tempdir().unwrap();
    let inner = dir.path().join("inner");
    std::fs::create_dir(&inner).unwrap();
    std::fs::write(dir.path().join(".editorconfig"), "[*]\nindent_size = 3\n").unwrap();
    pipe(&inner.join(".editorconfig"));
    let file = inner.join("a.rs");
    let options = in_time(move || resolve_editorconfig(&file)).unwrap();
    assert_eq!(options.indent_size, Some(3), "the next one still counts");
}

#[test]
fn a_git_that_never_answers_is_ended() {
    let dir = repository_that_holds_git();
    let file = dir.path().join("a.rs");
    assert_eq!(in_time(move || is_ignored(&file, soon())), None);
}

#[test]
fn a_git_that_never_answers_gives_no_signs() {
    // Ruvi's own limit only makes this wait longer.
    const LIMIT: Duration = Duration::from_secs(1);
    let dir = repository_that_holds_git();
    let file = dir.path().join("a.rs");
    let start = Instant::now();
    let base = in_time(move || read_base_within(&file, LIMIT));
    assert_eq!(base, Base::Nothing);
    assert!(start.elapsed() >= LIMIT, "Git was held until the limit");
}

#[test]
fn no_pattern_of_an_editorconfig_takes_long() {
    let deep = 50_000;
    let nested = format!("[{}b{}]", "{a,".repeat(deep), "}".repeat(deep));
    for sections in [
        nested.clone(),
        // Unicode takes this for a space, and Rust's ASCII functions don't.
        format!("\u{a0}{nested}"),
        format!("[b{}.rs]", "{a,aa}".repeat(40)),
        format!("[b{}]", "**?".repeat(50_000)),
        format!("[{}]", "[\u{1}-\u{10ffff}]".repeat(20_000)),
        "[{1..9}*]\n".repeat(20_000),
    ] {
        let dir = tempdir().unwrap();
        let rules = format!("root = true\n[*]\nindent_size = 3\n{sections}\ntab_width = 7\n");
        std::fs::write(dir.path().join(".editorconfig"), rules).unwrap();
        let file = dir.path().join(format!("{}.rs", "a".repeat(200)));
        let options = in_time(move || resolve_editorconfig(&file)).unwrap();
        assert_eq!(options.indent_size, Some(3), "the other sections count");
    }
}

#[test]
fn an_ordinary_editorconfig_still_counts() {
    let dir = tempdir().unwrap();
    let many = (0..60).map(|n| format!("*.e{n}")).collect::<Vec<_>>();
    let rules = format!(
        "[{{{}}}]\nindent_size = 5\n[{{src,lib}}/**/{{*.{{js,ts}},*.{{css,scss}},a.rs}}]\nindent_size = 3\n",
        many.join(",")
    );
    std::fs::write(dir.path().join(".editorconfig"), rules).unwrap();
    let size = |file: &str| {
        resolve_editorconfig(&dir.path().join(file))
            .unwrap()
            .indent_size
    };
    assert_eq!(size("x.e59"), Some(5));
    assert_eq!(size("src/in/a.ts"), Some(3));
}

#[test]
fn a_huge_file_is_not_read_to_compare_it() {
    if !available(&[Need::LargeFiles]) {
        return;
    }
    let dir = tempdir().unwrap();
    let path = dir.path().join("a.rs");
    std::fs::write(&path, "x").unwrap();
    let held = DiskStamp::read(&path);
    assert!(held.is_at(&path));
    // It takes no place on the disk.
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_len(1 << 40).unwrap();
    let (now, same) = in_time(move || (DiskStamp::read(&path), held.is_at(&path)));
    assert_eq!((now, same), (DiskStamp::Unknown, false));
}

#[test]
fn many_long_editorconfigs_together_take_no_longer() {
    let dir = tempdir().unwrap();
    let mut folder = dir.path().to_path_buf();
    let size = |n: u32| format!("[*]\nindent_size = {n}\n");
    std::fs::write(folder.join(".editorconfig"), size(1)).unwrap();
    // The second line is no setting, so the file is none, and still long.
    let long = format!("x\n{}", "# long\n".repeat(20_000));
    for _ in 0..200 {
        folder.push("d");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join(".editorconfig"), &long).unwrap();
    }
    let near = folder.join("near");
    std::fs::create_dir(&near).unwrap();
    std::fs::write(near.join(".editorconfig"), size(2)).unwrap();
    let options = |file: std::path::PathBuf| in_time(move || resolve_editorconfig(&file)).unwrap();
    assert_eq!(
        options(near.join("a.rs")).indent_size,
        Some(2),
        "the nearest"
    );
    assert_eq!(options(folder.join("a.rs")).indent_size, None, "too much");
}
