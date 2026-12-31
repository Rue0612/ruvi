use ruvi_core::editor::{EditorState, MemoryClipboard, TabId, WindowOptions};
use ruvi_core::layout::Rect;
use ruvi_modal::KeymapRegistry;
use ruvi_protocols::plugin::{
    self as wire, ChatAppendParams, ChatBlock, ChatPlaceParams, TabFocusParams, TabRef, methods,
};
use ruvi_tui::ui::{CellGrid, UiTheme};

use super::super::super::chat_actions::{MAP, OPEN_MAP};
use super::super::super::host_ui::PluginUi;
use super::super::super::map_actions::TOGGLE_OVERVIEW;
use super::super::super::map_minimap::MinimapOptions;

const WIDTH: u16 = 80;
const HEIGHT: u16 = 24;

struct Rig {
    ui: PluginUi,
    editor: EditorState,
    tab: TabId,
}

impl Rig {
    /// A chat with two messages, whose keys are Ruvi's own.
    fn new() -> Self {
        let mut editor =
            EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
        let mut ui = PluginUi::default();
        let tab = editor.new_tab();
        ui.chats.open(&mut editor, tab, "harness", Some("demo-1"));
        let _ = editor.compute_tab_layout(WIDTH, HEIGHT);
        let block = |id, text: &str| ChatBlock {
            subject: None,
            id,
            kind: wire::ChatBlockKind::Agent,
            text: text.to_owned(),
            task: None,
        };
        let blocks = vec![block(1, "one"), block(2, "two")];
        let params = ChatAppendParams {
            tab: TabRef(tab.0),
            blocks,
        };
        ui.chats
            .append(&mut editor, "harness", params, &[])
            .unwrap();
        ui.chats.place_keys = vec![
            ("-".to_owned(), "map".to_owned()),
            ("<C-n>".to_owned(), "next pending".to_owned()),
        ];
        Self { ui, editor, tab }
    }

    fn place(&mut self, plugin: &str, trail: &[&str]) -> bool {
        let params = ChatPlaceParams {
            tab: TabRef(self.tab.0),
            trail: trail.iter().map(|&step| step.to_owned()).collect(),
            name: String::new(),
            map: None,
        };
        self.ui.chats.set_place(plugin, params).is_ok()
    }

    fn rows(&self) -> Vec<String> {
        let mut grid = CellGrid::new(WIDTH, HEIGHT);
        let theme = UiTheme::default();
        self.ui.chats.render(&self.editor, &mut grid, &theme, false);
        (0..HEIGHT).map(|row| grid.row_text(row)).collect()
    }
}

#[test]
fn the_line_says_where_the_chat_is_and_its_keys() {
    let mut rig = Rig::new();
    let before = rig.rows();
    assert!(rig.place("harness", &["project", "team", "task"]));
    let after = rig.rows();
    let line = &after[0];
    assert!(line.starts_with(" project › team › task "), "{line}");
    assert!(
        line.trim_end().ends_with("- map   <C-n> next pending"),
        "{line}"
    );
    assert_eq!(after[1..5], before[..4], "the chat starts under it");

    // The last step and the keys stay.
    assert!(rig.place(
        "harness",
        &["a project with quite a long name for it", "team", "task"]
    ));
    let line = rig.rows().swap_remove(0);
    assert!(line.starts_with(" team › task "), "{line}");

    assert!(rig.place("harness", &[]));
    assert_eq!(rig.rows(), before);
}

/// The map a harness sends: a project, two teams, and the chat's agent.
fn map(active: &str) -> serde_json::Value {
    serde_json::json!({
        "title": "ruvi",
        "nodes": [
            { "id": "p", "title": "ruvi" },
            { "id": "g1", "title": "More languages", "group": "Servers" },
            { "id": "a1", "title": "c-5", "group": "Servers" },
            { "id": "g2", "title": "Themes", "group": "Screen" },
        ],
        "edges": [{ "from": "p", "to": "g1" }, { "from": "g1", "to": "a1" }],
        "active": active,
    })
}

/// The minimap of `:help map-minimap`, over a chat: the same corner, the
/// same line on top, the same key and options.
#[test]
fn a_chat_has_the_minimap_of_the_map_tab() {
    let mut rig = Rig::new();
    rig.editor.set_last_layout_area(Rect {
        row: 0,
        col: 0,
        width: WIDTH,
        height: HEIGHT,
    });
    let send = |rig: &mut Rig, active: &str| {
        let params = serde_json::json!({
            "tab": rig.tab.0, "trail": ["ruvi", "c-5"], "map": map(active),
        });
        let params = serde_json::from_value(params).unwrap();
        rig.ui.chats.set_place("harness", params).is_ok()
    };
    let rows = |rig: &Rig| {
        let mut grid = CellGrid::new(WIDTH, HEIGHT);
        let theme = UiTheme::default();
        if let Some(map) = rig.ui.chats.map_here(&rig.editor) {
            let maps = &rig.ui.maps;
            maps.render_over_chat(map, &rig.editor, &mut grid, &theme);
        }
        (0..HEIGHT)
            .map(|row| grid.row_text(row))
            .collect::<Vec<_>>()
    };
    let shows = |rig: &Rig, text: &str| rows(rig).iter().position(|row| row.contains(text));
    assert!(send(&mut rig, "a1"));
    let header = shows(&rig, "3/4 Servers").expect("the team's own map");
    assert!(header > usize::from(HEIGHT / 2));
    assert!(shows(&rig, "c-5") > Some(header));
    assert_eq!(shows(&rig, "Themes"), None);

    let mut long = CellGrid::new(WIDTH, HEIGHT);
    let theme = UiTheme::default();
    let block = ChatBlock {
        subject: None,
        id: 3,
        kind: wire::ChatBlockKind::Agent,
        text: "word ".repeat(400),
        task: None,
    };
    let params = ChatAppendParams {
        tab: TabRef(rig.tab.0),
        blocks: vec![block],
    };
    let chats = &mut rig.ui.chats;
    chats
        .append(&mut rig.editor, "harness", params, &[])
        .unwrap();
    chats.render(&rig.editor, &mut long, &theme, false);
    let before = long.snapshot_text();
    let shown = chats.map_here(&rig.editor).unwrap();
    let maps = &rig.ui.maps;
    maps.render_over_chat(shown, &rig.editor, &mut long, &theme);
    assert_eq!(long.snapshot_text(), before, "it hides no text");

    let _ = rig.ui.map_command(TOGGLE_OVERVIEW, &mut rig.editor);
    assert!(shows(&rig, "3/4 ruvi").is_some(), "the whole map");

    rig.ui.maps.set_minimap_options(MinimapOptions {
        max: 0,
        ..MinimapOptions::default()
    });
    assert_eq!(shows(&rig, "3/4"), None);

    assert!(!send(&mut rig, "nobody"));
    assert!(rig.place("harness", &["ruvi"]));
    assert!(rig.ui.chats.map_here(&rig.editor).is_none());
}

#[test]
fn only_its_plugin_places_a_chat() {
    let mut rig = Rig::new();
    assert!(!rig.place("other", &["project"]));
    assert!(!rig.place("harness", &["two\nlines"]));
    assert!(!rig.place("harness", &["step"; 9]));
}

#[test]
fn a_click_on_the_line_selects_nothing_and_one_under_it_does() {
    let mut rig = Rig::new();
    assert!(rig.place("harness", &["project"]));
    let selected = |rig: &mut Rig| rig.ui.chats.selected_text(&mut rig.editor);
    assert_eq!(selected(&mut rig).as_deref(), Some("two"));
    let row = |rig: &Rig, text: &str| rig.rows().iter().position(|r| r.contains(text));
    rig.ui.chats.click(&mut rig.editor, 0);
    assert_eq!(selected(&mut rig).as_deref(), Some("two"));
    let at = u16::try_from(row(&rig, "one").unwrap()).unwrap();
    rig.ui.chats.click(&mut rig.editor, at);
    assert_eq!(selected(&mut rig).as_deref(), Some("one"));
}

#[test]
fn the_map_key_asks_the_plugin_only_for_a_chat_with_a_card() {
    let mut rig = Rig::new();
    let told = rig.ui.chat_command(MAP, &mut rig.editor);
    assert!(told.is_some());
    assert!(rig.ui.chats.take_outgoing().is_empty());
    assert!(rig.place("harness", &["project"]));
    assert_eq!(rig.ui.chat_command(MAP, &mut rig.editor), None);
    let notices = rig.ui.chats.take_outgoing();
    assert_eq!(notices[0].method, methods::CHAT_MAP);
    assert_eq!(notices[0].params["tab"], rig.tab.0);
}

#[test]
fn a_key_the_user_took_away_is_not_named() {
    let mut rig = Rig::new();
    let registry = KeymapRegistry::new();
    rig.ui.chats.sync_place_keys(&rig.editor, &registry);
    assert_eq!(rig.ui.chats.place_keys, []);
}

#[test]
fn a_plugin_goes_to_a_block_of_its_chat() {
    let mut rig = Rig::new();
    let focus = TabFocusParams {
        tab: TabRef(rig.tab.0),
        block: Some(1),
    };
    assert!(rig.ui.chats.select(&mut rig.editor, rig.tab, 1));
    let selected = rig.ui.chats.selected_text(&mut rig.editor);
    assert_eq!(selected.as_deref(), Some("one"));
    assert!(rig.ui.chats.take_outgoing().is_empty(), "nothing is opened");
    let refused = rig.ui.focus_tab(&mut rig.editor, "other", focus);
    assert!(refused.is_err());
}

#[test]
fn m_asks_for_the_map_also_from_a_chat_with_no_place() {
    let mut rig = Rig::new();
    assert_eq!(rig.ui.chat_command(OPEN_MAP, &mut rig.editor), None);
    let asked = rig.ui.chats.take_outgoing();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].method, methods::CHAT_MAP);
}
