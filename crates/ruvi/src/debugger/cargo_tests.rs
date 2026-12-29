use std::time::{Duration, Instant};

use super::*;

/// Cargo is always there: it runs these tests.
const PATIENCE: Duration = Duration::from_secs(60);

/// `name` is of one test: with `CARGO_TARGET_DIR` set they share a folder.
fn project(name: &str, main: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let manifest = format!("[package]\nname = \"{name}\"\nedition = \"2021\"\n[workspace]\n");
    for (path, text) in [
        (MANIFEST, manifest.as_str()),
        ("src/main.rs", main),
        ("src/lib.rs", "pub fn one() -> i32 { 1 }\n"),
        ("examples/parse.rs", "fn main() {}\n"),
        ("tests/whole.rs", "#[test]\nfn works() {}\n"),
    ] {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

/// Every news of `job`, the last one ends it.
fn finish(job: &Job) -> (Vec<String>, JobNews) {
    let end = Instant::now() + PATIENCE;
    let mut lines = Vec::new();
    while Instant::now() < end {
        match job.try_news() {
            Some(JobNews::Line(line)) => lines.push(line),
            Some(news) => return (lines, news),
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    panic!("Cargo did not end: {lines:?}");
}

fn look(dir: &Path) -> Project {
    let (lines, news) = finish(&Job::look(dir, None, None, Arc::new(|| {})).unwrap());
    match news {
        JobNews::Found(project) => project,
        other => panic!("{other:?} {lines:?}"),
    }
}

#[test]
fn lists_what_can_run_with_the_open_file_first() {
    let dir = project("demo", "fn main() {}\n");
    let mut found = look(dir.path());
    let names = |project: &Project| -> Vec<(String, Kind)> {
        let targets = project.targets.iter();
        targets.map(|t| (t.name.clone(), t.kind)).collect()
    };
    let named = |name: &str, kind| (name.to_owned(), kind);
    let mut all = names(&found);
    assert_eq!(all[0], named("demo", Kind::Program));
    all.sort();
    let mut expected = [
        named("demo", Kind::Program),
        named("demo program tests", Kind::Tests),
        named("demo tests", Kind::Tests),
        named("examples/parse", Kind::Example),
        named("tests/whole", Kind::Tests),
    ];
    expected.sort();
    assert_eq!(all, expected);

    let real = std::fs::canonicalize(dir.path()).unwrap();
    found.near(&real.join("examples/parse.rs"));
    assert_eq!(names(&found)[0], named("examples/parse", Kind::Example));
}

#[test]
fn builds_the_chosen_target_and_says_where_it_is() {
    let dir = project("demo", "fn main() {}\n");
    let found = look(dir.path());
    for (name, start) in [("demo", "demo"), ("tests/whole", "whole-")] {
        let target = found.targets.iter().find(|t| t.name == name).unwrap();
        let job = Job::build(&found.root, target, Arc::new(|| {})).unwrap();
        let (lines, news) = finish(&job);
        let JobNews::Built(program) = news else {
            panic!("{news:?} {lines:?}");
        };
        assert!(program.is_file());
        let file = program.file_name().unwrap().to_string_lossy();
        assert!(file.starts_with(start), "{program:?}");
    }
}

#[test]
fn a_broken_program_says_why() {
    let dir = project("broken", "fn main() { oops }\n");
    let found = look(dir.path());
    let job = Job::build(&found.root, &found.targets[0], Arc::new(|| {})).unwrap();
    let (lines, news) = finish(&job);
    assert_eq!(news, JobNews::Failed("Cargo failed".to_owned()));
    let text = lines.join("\n");
    assert!(text.contains("cannot find value `oops`"), "{text}");
}

#[test]
fn the_nearest_package_holds_a_file() {
    let dir = project("demo", "fn main() {}\n");
    let main = dir.path().join("src/main.rs");
    assert_eq!(package_dir(&main), Some(dir.path()));
    assert_eq!(package_dir(Path::new("/")), None);
}

#[test]
fn the_test_at_the_cursor_comes_first_and_runs_alone() {
    let dir = project("at_cursor", "fn main() {}\n");
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let code = "#[test]\nfn works() {}\n";
    let find = |file: &str| {
        let file = root.join(file);
        let test = TestAt::find(file.clone(), code, 1);
        assert!(test.is_some());
        let job = Job::look(dir.path(), Some(file), test, Arc::new(|| {}));
        let (_, JobNews::Found(project)) = finish(&job.unwrap()) else {
            panic!("no project");
        };
        project.targets[0].clone()
    };
    let found = find("tests/whole.rs");
    assert_eq!((found.name.as_str(), found.label()), ("works", "this test"));
    assert_eq!(found.choice, ["--test", "whole"]);
    let arguments = ["works", "--exact", "--include-ignored"];
    assert_eq!(found.arguments()[..3], arguments);
    std::fs::write(root.join("src/apart.rs"), code).unwrap();
    assert_eq!(find("src/apart.rs").test, None, "no target has it");
}
