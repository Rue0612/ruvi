use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

use ruvi_core::coords::ByteIdx;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

use ruvi_tui::ui::{KeyModifiers, MouseKind, UiTheme};

use super::*;

const AREA: Rect = Rect {
    row: 1,
    col: 1,
    width: 40,
    height: 6,
};

struct Rig {
    dir: tempfile::TempDir,
    root: PathBuf,
    editor: EditorState,
    preview: FilePreview,
    now: Instant,
    wakes: Arc<AtomicUsize>,
}

fn wake_into(wakes: &Arc<AtomicUsize>) -> Arc<dyn Fn() + Send + Sync> {
    let count = Arc::clone(wakes);
    Arc::new(move || {
        count.fetch_add(1, Ordering::Relaxed);
    })
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir(&root).unwrap();
        let wakes = Arc::new(AtomicUsize::new(0));
        let wake = wake_into(&wakes);
        Self {
            root,
            dir,
            editor: EditorState::new(),
            preview: FilePreview::new(wake),
            now: Instant::now(),
            wakes,
        }
    }

    /// From here on nothing is read until [`LatestJob::let_go`](crate::latest_job::LatestJob::let_go).
    fn hold_reads(&mut self) {
        self.preview.reader = reader(wake_into(&self.wakes)).held();
    }

    fn write(&self, name: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.root.join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn show(&mut self, path: &Path, row: Option<usize>) -> bool {
        let path = path.to_path_buf();
        let subject = Some(Subject::File { path, row });
        self.show_subject(subject)
    }

    fn show_subject(&mut self, subject: Option<Subject>) -> bool {
        let now = self.now;
        self.preview.show(&self.root, subject, &self.editor, now)
    }

    /// Shows the file and waits for its text.
    fn read(&mut self, path: &Path, row: Option<usize>) -> Vec<String> {
        self.show(path, row);
        self.preview.wait_read();
        self.show(path, row);
        self.drawn()
    }

    fn drawn(&self) -> Vec<String> {
        let mut grid = CellGrid::new(42, 8);
        self.preview.draw(&mut grid, AREA, &UiTheme::default());
        let rows = (0..8).map(|row| grid.row_text(row).trim().to_owned());
        rows.filter(|row| !row.is_empty()).collect()
    }

    fn wheel(&self, row: u16, lines: isize) -> bool {
        let mouse = MouseEvent {
            kind: MouseKind::ScrollDown,
            column: 5,
            row,
            modifiers: KeyModifiers::NONE,
        };
        self.preview.wheel(mouse, lines)
    }
}

#[test]
fn shows_the_text_once_it_is_read() {
    let mut rig = Rig::new();
    let file = rig.write("a.rs", "one\ntwo\n");
    rig.hold_reads();
    assert!(rig.show(&file, None));
    assert_eq!(rig.drawn(), [""; 0]);
    rig.preview.reader.let_go();
    rig.preview.wait_read();
    assert_eq!(rig.wakes.load(Ordering::Relaxed), 1);
    assert!(rig.show(&file, None));
    assert_eq!(rig.drawn(), ["1  one", "2  two"]);
    assert!(!rig.show(&file, None));
    assert_eq!(rig.preview.wait(rig.now), None);
}

#[test]
fn says_why_there_is_no_text() {
    let mut rig = Rig::new();
    let most = usize::try_from(crate::grep::MAX_FILE_BYTES).unwrap();
    let cases = [
        (rig.write("nul", b"a\0b"), "Not a text file"),
        (rig.write("latin", b"caf\xe9"), "Not a text file"),
        (rig.write("empty", ""), "Empty file"),
        (
            rig.write("large", vec![b'a'; most + 1]),
            "Larger than 1 MiB",
        ),
        (rig.root.clone(), "Not a plain file"),
        (rig.root.join("gone"), "The file can't be read"),
        (
            rig.dir.path().join("x"),
            "Not shown: it is outside the project",
        ),
    ];
    for (path, why) in cases {
        assert_eq!(rig.read(&path, None), [why], "{}", path.display());
    }
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_project_is_not_followed() {
    let mut rig = Rig::new();
    fs::write(rig.dir.path().join("secret"), "secret").unwrap();
    let link = rig.root.join("link");
    std::os::unix::fs::symlink(rig.dir.path().join("secret"), &link).unwrap();
    let drawn = rig.read(&link, None);
    assert_eq!(drawn, ["Not shown: it is outside the project"]);
}

#[test]
fn an_open_file_shows_what_is_not_saved_also_under_another_name() {
    let mut rig = Rig::new();
    let file = rig.write("a.txt", "saved\n");
    let id = rig.editor.open_file(&file).unwrap();
    let edit = Edit::new(ByteIdx(0), ByteIdx(0), "not ");
    let edits = ChangeSet::from_sorted_edits(vec![edit]).unwrap();
    let tx = Transaction::new(edits, None, None, None, TxOrigin::User);
    rig.editor.commit_buffer(id, tx).unwrap();
    assert_eq!(rig.read(&file, None), ["1  not saved"]);
    #[cfg(unix)]
    {
        let link = rig.root.join("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert_eq!(rig.read(&link, None), ["1  not saved"]);
    }
}

#[test]
fn only_the_last_file_asked_for_is_shown() {
    let mut rig = Rig::new();
    let files: Vec<PathBuf> = (0..50)
        .map(|n| rig.write(&format!("{n}"), format!("text {n}\n")))
        .collect();
    for file in &files {
        rig.show(file, None);
    }
    let last = files.last().unwrap();
    assert_eq!(rig.read(last, None), ["1  text 49"]);
    rig.show(&files[0], None);
    rig.show_subject(None);
    rig.preview.wait_read();
    rig.show_subject(None);
    assert_eq!(rig.drawn(), [""; 0]);
}

#[test]
fn a_file_that_takes_long_leaves_the_area_empty_and_then_says_so() {
    let mut rig = Rig::new();
    let (first, next) = (rig.write("a", "a\n"), rig.write("b", "b\n"));
    rig.read(&first, None);
    rig.hold_reads();
    rig.show(&next, None);
    assert_eq!(rig.drawn(), ["1  a"]);
    assert_eq!(rig.preview.wait(rig.now), Some(KEEP_OLD));
    rig.now += KEEP_OLD;
    assert!(rig.show(&next, None));
    assert_eq!(rig.drawn(), [""; 0]);
    assert_eq!(rig.preview.wait(rig.now), READ_LIMIT.checked_sub(KEEP_OLD));
    rig.now += READ_LIMIT;
    assert!(rig.show(&next, None));
    assert_eq!(rig.drawn(), [LATE]);
    assert_eq!(rig.preview.wait(rig.now), None);
}

#[test]
fn starts_near_the_line_found_and_the_wheel_moves_the_text() {
    let mut rig = Rig::new();
    let text: String = (1..=30).map(|n| format!("line {n}\n")).collect();
    let file = rig.write("a", text);
    let first = |drawn: Vec<String>| drawn[0].clone();
    assert_eq!(first(rig.read(&file, Some(19))), "18  line 18");
    // Another line of the file is there at once.
    assert!(rig.show(&file, Some(9)));
    assert_eq!(first(rig.drawn()), "8  line 8");
    assert!(rig.wheel(AREA.row, 3));
    assert_eq!(first(rig.drawn()), "11  line 11");
    assert!(rig.wheel(AREA.row, 99));
    assert_eq!(first(rig.drawn()), "25  line 25");
    assert!(rig.wheel(AREA.row, -99));
    assert_eq!(first(rig.drawn()), "1  line 1");
    assert!(!rig.wheel(AREA.row + AREA.height, 3));
    rig.preview.not_drawn();
    assert!(!rig.wheel(AREA.row, 3));
}

#[test]
fn a_help_tag_shows_its_topic_at_the_line_that_defines_it() {
    let mut rig = Rig::new();
    let subject = Some(Subject::Help("scrolloff".to_owned()));
    rig.show_subject(subject.clone());
    rig.preview.wait_read();
    rig.show_subject(subject);
    let drawn = rig.drawn();
    assert!(
        drawn.iter().any(|row| row.contains("`scrolloff`")),
        "{drawn:?}"
    );
}
