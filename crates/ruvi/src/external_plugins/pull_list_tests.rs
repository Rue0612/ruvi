//! Tests of the list of pull requests: how it gets there, what it shows and
//! what its keys do.

use std::time::Duration;

use ruvi_modal::KeymapRegistry;
use ruvi_modal::keymap_spec::{BindEnv, register_defaults};
use ruvi_tui::ui::{CellGrid, UiTheme};
use serde_json::{Value, json};

use super::super::PluginUi;
use super::super::pull_explain::tests::body;
use super::super::pull_list_actions::{
    CLOSE, KEYS, LAST, NEXT, NEXT_FILTER, PREV_FILTER, PullListCommand, REFRESH, REVIEW,
};
use super::super::pull_read::tests::code;
use super::*;

const PLUGIN: &str = "ruvi-github";
const REPOSITORY: &str = "o/r";
const COLS: u16 = 80;
const ROWS: u16 = 24;

fn pull(number: u32, title: &str) -> PullRequestInfo {
    PullRequestInfo {
        number,
        title: title.to_owned(),
        body: String::new(),
        body_cut: false,
        author: "ann".to_owned(),
        bot: false,
        base: "main".to_owned(),
        commit: "0123456789abcdef".to_owned(),
        draft: false,
        updated_at: 1_000,
    }
}

/// Two ready ones, a draft and one of a bot.
fn answer() -> PullRequestListResult {
    let draft = PullRequestInfo {
        draft: true,
        ..pull(3, "Not yet")
    };
    let bot = PullRequestInfo {
        bot: true,
        draft: true,
        ..pull(4, "Bump it")
    };
    PullRequestListResult {
        pulls: vec![pull(426, "Do it"), draft, bot, pull(7, "More")],
        signed_in: false,
        more: false,
    }
}

struct Rig {
    ui: PluginUi,
    editor: EditorState,
}

impl Rig {
    /// A list that waits for the name of the project.
    fn asked() -> Self {
        let mut editor = EditorState::new();
        editor.open_text("mine\n", None);
        editor.set_viewport(COLS, ROWS);
        let mut rig = Self {
            ui: PluginUi::default(),
            editor,
        };
        rig.browse();
        rig
    }

    fn listed() -> Self {
        let mut rig = Self::asked();
        rig.find();
        rig.answer(Ok(answer()));
        rig
    }

    fn browse(&mut self) {
        self.ui.pulls.browse(PLUGIN, &mut self.editor);
    }

    /// The project is found. Returns whom to ask for what.
    fn find(&mut self) -> Option<(String, PullRequestListParams)> {
        assert!(self.ui.pulls.wants_project());
        let project = Project {
            repository: REPOSITORY.to_owned(),
            base: "main".to_owned(),
        };
        self.ui.pulls.found(Ok(project))
    }

    fn answer(&mut self, result: Result<PullRequestListResult, String>) {
        self.ui.pulls.listed(PLUGIN, REPOSITORY, result, at(1_060));
    }

    fn command(&mut self, id: &str) -> PullListCommand {
        self.ui.pull_list_command(id, &mut self.editor)
    }

    fn view(&self) -> PullListView<'_> {
        let list = self.ui.pulls.here(&self.editor).expect("the list is here");
        list.view(&self.ui.reviews, 3, at(1_120))
    }

    fn numbers(&self) -> Vec<u32> {
        self.view().cards.iter().map(|card| card.number).collect()
    }

    fn selected(&self) -> u32 {
        let view = self.view();
        view.cards[view.selected].number
    }
}

fn at(secs: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
}

#[test]
fn a_plugin_shows_the_list_and_is_told_only_the_repository() {
    let mut rig = Rig::asked();
    let buffer = rig.editor.active_buffer_id();
    assert_eq!(rig.editor.unsaved_name(buffer), Some("Pull requests"));
    assert_eq!(rig.editor.active_buffer().filetype(), Some(PULLS_FILETYPE));
    assert!(rig.view().words.is_some());

    let (plugin, params) = rig.find().unwrap();
    assert_eq!(plugin, PLUGIN);
    assert_eq!(params.repository, REPOSITORY);
    rig.answer(Ok(answer()));
    let view = rig.view();
    assert_eq!(view.heading, "Plugin ruvi-github: o/r");
    let filters: Vec<_> = view.filters.iter().map(|(name, _)| &**name).collect();
    assert_eq!(filters, ["Ready 2", "Drafts 1", "Bots 1", "All 4"]);
    assert_eq!(
        view.note,
        "Read from GitHub 1 minute ago, without a sign-in."
    );
    assert_eq!(view.cards[0].age, "2 minutes ago");
    assert_eq!(rig.numbers(), [426, 7]);
}

#[test]
fn filters_go_around_and_keep_what_is_selected_when_it_is_there() {
    let mut rig = Rig::listed();
    let _ = rig.command(NEXT);
    assert_eq!(rig.selected(), 7);
    let _ = rig.command(PREV_FILTER);
    assert_eq!(rig.numbers(), [426, 3, 4, 7]);
    assert_eq!(rig.selected(), 7);
    let kinds: Vec<_> = rig.view().cards.iter().map(|card| card.kind).collect();
    assert_eq!(kinds, [None, Some("draft"), Some("bot"), None]);
    let _ = rig.command(NEXT_FILTER);
    let _ = rig.command(NEXT_FILTER);
    assert_eq!(rig.numbers(), [3]);
    assert_eq!(rig.selected(), 3);
}

/// The base comes from the plugin; the code is got from the repository that
/// Ruvi found.
#[test]
fn reviewing_takes_the_base_and_the_text_of_the_list() {
    let mut rig = Rig::asked();
    rig.find();
    let mut list = answer();
    list.pulls[0].base = "dev".to_owned();
    list.pulls[0].body = "Why".to_owned();
    rig.answer(Ok(list));
    assert!(!rig.view().cards[0].is_usual_base);
    let PullListCommand::Review(wanted) = rig.command(REVIEW) else {
        panic!("it reviews nothing");
    };
    assert_eq!((wanted.number, wanted.base.as_str()), (426, "dev"));
    assert_eq!(wanted.repository, REPOSITORY);
    assert_eq!(wanted.text, PullRequestText::new("Do it", "Why"));
}

#[test]
fn a_card_says_how_far_the_reading_is() {
    let mut rig = Rig::listed();
    assert_eq!(rig.view().cards[0].reading, PullProgress::NotOpened);
    let list = rig.editor.active_tab_id();
    let _ = rig.ui.read_pull(code(), true, &mut rig.editor);
    let _ = rig.editor.switch_tab(list);
    let opened = |has_new_commits| PullProgress::Opened {
        good: 0,
        bad: 0,
        left: 3,
        has_new_commits,
    };
    assert_eq!(rig.view().cards[0].reading, opened(false));
    // It stays after the reading closed, and says when the code changed.
    let review = rig.ui.reviews.store().sessions()[0].id;
    let _ = rig.ui.quit_reading(review, &mut rig.editor);
    let _ = rig.editor.switch_tab(list);
    assert_eq!(rig.view().cards[0].reading, opened(false));
    let mut newer = answer();
    newer.pulls[0].commit = "fff".to_owned();
    let _ = rig.command(REFRESH);
    rig.find();
    rig.answer(Ok(newer));
    assert_eq!(rig.view().cards[0].reading, opened(true));
}

/// A block that can't be read is no explanation.
#[test]
fn a_card_says_in_how_many_steps_its_author_explains_it() {
    let block = |steps: Value| json!({"version": 1, "commit": "abc", "steps": steps});
    let step = json!({"id": "a", "title": "Ask", "text": "why", "code": []});
    let mut rig = Rig::asked();
    rig.find();
    let mut list = answer();
    list.pulls[0].body = body(&block(json!([step])));
    list.pulls[3].body = body(&block(json!([])));
    rig.answer(Ok(list));
    let steps: Vec<_> = rig.view().cards.iter().map(|card| card.steps).collect();
    assert_eq!(steps, [Some(1), None]);
}

#[test]
fn a_failed_refresh_keeps_the_list() {
    let mut rig = Rig::listed();
    let _ = rig.command(REFRESH);
    assert!(rig.view().note.starts_with("Asking"), "{}", rig.view().note);
    rig.find();
    rig.answer(Err("GitHub is away".to_owned()));
    assert_eq!(rig.numbers(), [426, 7]);
    let note = rig.view().note;
    assert!(note.starts_with("GitHub is away"), "{note}");

    let mut first = Rig::asked();
    first.find();
    first.answer(Err("GitHub is away".to_owned()));
    assert_eq!(first.view().words.as_deref(), Some("GitHub is away"));
}

/// Another project, another plugin or nobody asked: it isn't this list.
#[test]
fn an_answer_nobody_waits_for_changes_nothing() {
    let mut rig = Rig::asked();
    let now = at(2_000);
    rig.ui.pulls.listed(PLUGIN, REPOSITORY, Ok(answer()), now);
    assert!(rig.view().cards.is_empty(), "the project isn't known yet");
    rig.find();
    rig.ui.pulls.listed("other", REPOSITORY, Ok(answer()), now);
    rig.ui.pulls.listed(PLUGIN, "o/other", Ok(answer()), now);
    assert!(rig.view().cards.is_empty());
    rig.answer(Ok(answer()));
    rig.answer(Ok(PullRequestListResult::default()));
    assert_eq!(rig.numbers(), [426, 7]);
}

#[test]
fn a_hostile_list_is_cut_and_shown_with_its_hidden_characters() {
    let mut rig = Rig::asked();
    rig.find();
    let mut list = answer();
    list.pulls = vec![pull(0, "None"), pull(5, "a\u{202e}b\nc"), pull(5, "Twice")];
    list.pulls[1].base = "main\u{200b}".to_owned();
    list.pulls[1].author = "x".repeat(10_000);
    rig.answer(Ok(list));
    assert_eq!(rig.numbers(), [5]);
    let view = rig.view();
    let card = &view.cards[0];
    assert!(card.title.contains("U+202E"), "{}", card.title);
    assert!(!card.title.contains('\n'));
    assert!(card.base.contains("U+200B") && !card.is_usual_base);
    assert!(card.author.chars().count() <= MAX_NAME_CHARS + 1);
}

/// A branch may have exactly the name that is left after a cut, and the code
/// would be compared with that one.
#[test]
fn a_cut_base_is_no_name_of_a_branch() {
    let mut rig = Rig::asked();
    rig.find();
    let mut list = answer();
    list.pulls[0].base = "x".repeat(MAX_NAME_CHARS);
    list.pulls[3].base = "x".repeat(MAX_NAME_CHARS + 1);
    rig.answer(Ok(list));
    let view = rig.view();
    assert_eq!(view.cards[0].base, "x".repeat(MAX_NAME_CHARS));
    assert!(view.cards[1].base.ends_with('…'));
}

#[test]
fn showing_it_again_goes_to_the_same_tab_and_asks_again() {
    let mut rig = Rig::listed();
    let list = rig.editor.active_tab_id();
    let mine = rig.editor.tab_order()[0];
    let _ = rig.editor.switch_tab(mine);
    rig.browse();
    assert_eq!(rig.editor.active_tab_id(), list);
    assert_eq!(rig.numbers(), [426, 7], "the old list stays meanwhile");
    assert!(rig.find().is_some());

    let _ = rig.command(CLOSE);
    assert_eq!(rig.editor.active_tab_id(), mine);
    assert_eq!(rig.editor.tab_order(), [mine]);
    let PullListCommand::Done(Some(told)) = rig.command(NEXT) else {
        panic!("it says nothing");
    };
    assert_eq!(told, "No list of pull requests in this tab");
}

/// Closing the tab in another way forgets the list too.
#[test]
fn a_closed_tab_takes_its_list_along() {
    let mut rig = Rig::listed();
    let tab = rig.editor.active_tab_id();
    let _ = rig.editor.close_tab_by_id(tab);
    rig.ui.pulls.forget_closed(&mut rig.editor);
    assert!(rig.ui.pulls.list.is_none());
    rig.browse();
    assert!(rig.ui.pulls.here(&rig.editor).is_some());
}

#[test]
fn without_a_project_it_says_so() {
    let mut rig = Rig::asked();
    assert!(rig.ui.pulls.wants_project());
    assert_eq!(rig.ui.pulls.found(Err("no project".to_owned())), None);
    assert_eq!(rig.view().words.as_deref(), Some("no project"));
}

#[test]
fn the_selected_card_stays_on_the_screen() {
    let mut rig = Rig::asked();
    rig.find();
    let pulls = (1..=20).map(|n| pull(n, "T")).collect();
    let list = PullRequestListResult {
        pulls,
        ..PullRequestListResult::default()
    };
    rig.answer(Ok(list));
    let shows = |rig: &Rig| {
        let view = rig.view();
        (view.first..view.first + 3).contains(&view.selected)
    };
    let _ = rig.command(LAST);
    assert_eq!(rig.selected(), 20);
    assert!(shows(&rig));
    for _ in 0..25 {
        rig.ui
            .select_pull(&rig.editor, |at, _| at.saturating_sub(1));
        assert!(shows(&rig));
    }
    assert_eq!(rig.selected(), 1);
}

#[test]
fn the_bar_names_the_keys_the_user_has() {
    let mut rig = Rig::listed();
    let mut registry = KeymapRegistry::default();
    let env = BindEnv {
        popup: &|_| None,
        is_command: None,
    };
    register_defaults(&mut registry, KEYS, &env);
    rig.ui.sync_pull_hints(&rig.editor, &registry);
    let hints: Vec<_> = rig.ui.pulls.hints.iter().map(|(k, _)| &**k).collect();
    assert_eq!(hints, ["<CR>", "o", "r", "<Tab>", "q"]);
}

/// The list has a selected card; a cursor on its first word means nothing.
#[test]
fn the_list_shows_no_cursor() {
    let rig = Rig::listed();
    let mut grid = CellGrid::new(COLS, ROWS);
    grid.set_cursor(Some((0, 1)), grid.cursor_shape());
    let theme = UiTheme::default();
    rig.ui.render_pull_list(&rig.editor, &mut grid, &theme);
    assert_eq!(grid.cursor_pos(), None);
}
