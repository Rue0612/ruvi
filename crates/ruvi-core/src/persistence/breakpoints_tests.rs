use std::fs;

use super::*;

fn placed<'a>(path: &'a Path, row: usize, breakpoint: &'a Breakpoint) -> PlacedBreakpoint<'a> {
    PlacedBreakpoint {
        path,
        row,
        breakpoint,
    }
}

fn condition(text: &str) -> Breakpoint {
    Breakpoint {
        condition: Some(text.to_owned()),
        ..Breakpoint::default()
    }
}

struct Rig {
    dir: tempfile::TempDir,
    paths: PersistencePaths,
    project: PathBuf,
    file: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().canonicalize().unwrap().join("project");
        fs::create_dir(&project).unwrap();
        Self {
            paths: PersistencePaths::from_data_dir(&dir.path().join("data")),
            file: project.join("a.rs"),
            project,
            dir,
        }
    }

    fn back(&self) -> Breakpoints {
        let mut files = load_breakpoints(&self.paths, &self.project).unwrap();
        files.remove(&self.file).unwrap_or_default()
    }

    fn save(&self, points: &[(usize, &Breakpoint)]) {
        let points = points.iter().map(|(row, p)| placed(&self.file, *row, p));
        let points: Vec<_> = points.collect();
        save_breakpoints(&self.paths, &self.project, &points).unwrap();
    }
}

#[test]
fn those_that_run_code_come_back_waiting() {
    let rig = Rig::new();
    let hits = Breakpoint {
        hits: Some(">= 5".to_owned()),
        ..Breakpoint::default()
    };
    let log = Breakpoint {
        message: Some("i={i}".to_owned()),
        ..Breakpoint::default()
    };
    let when = condition("b == 3");
    rig.save(&[
        (0, &Breakpoint::default()),
        (1, &hits),
        (2, &when),
        (3, &log),
    ]);
    let back = rig.back();
    let waiting: Vec<_> = back.iter().map(|(row, p)| (row, p.waiting)).collect();
    assert_eq!(waiting, [(0, false), (1, false), (2, true), (3, true)]);
    assert_eq!(back.get(2).unwrap().condition.as_deref(), Some("b == 3"));
    // Still waiting the next time, however often it was saved.
    rig.save(&[(2, back.get(2).unwrap())]);
    assert!(rig.back().get(2).unwrap().waiting);
}

#[test]
fn what_the_form_could_not_have_made_is_dropped() {
    let rig = Rig::new();
    let bad_hits = Breakpoint {
        hits: Some("evil()".to_owned()),
        ..Breakpoint::default()
    };
    let hidden = condition("a\u{202e}b");
    let lines = condition("a\nb");
    rig.save(&[
        (0, &bad_hits),
        (1, &hidden),
        (2, &lines),
        (3, &condition(" ")),
    ]);
    assert!(rig.back().is_empty());
}

#[test]
fn each_project_has_its_own_and_none_leaves_no_file() {
    let rig = Rig::new();
    rig.save(&[(0, &Breakpoint::default())]);
    let other = load_breakpoints(&rig.paths, rig.dir.path()).unwrap();
    assert!(other.is_empty());
    rig.save(&[]);
    assert_eq!(fs::read_dir(&rig.paths.breakpoints_dir).unwrap().count(), 0);
}

#[test]
fn a_damaged_file_is_an_error() {
    let rig = Rig::new();
    rig.save(&[(0, &Breakpoint::default())]);
    fs::write(file_of(&rig.paths, &rig.project), "nonsense").unwrap();
    assert!(load_breakpoints(&rig.paths, &rig.project).is_err());
}
