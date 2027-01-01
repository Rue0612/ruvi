//! Several open folders on one map, on a 100x24 screen (decision 0145).

use std::time::{Duration, Instant};

use ruvi_core::editor::EditorState;
use ruvi_core::flow::map::{FoldersPlace, MapBoxKind, MapFoldersLayout, MapLayout};
use ruvi_core::layout::Rect;
use ruvi_protocols::plugin::UiFlowOpenParams;
use ruvi_tui::ui::flow::cards_canvas;
use serde_json::{Value, json};

use super::{layout_here, map_area};
use crate::config::RuviConfig;
use crate::external_plugins::PluginUi;

const TRAVEL_MS: u64 = 320;

struct Screen {
    ui: PluginUi,
    editor: EditorState,
    now: Instant,
}

fn project(id: &str, map: Option<&str>) -> Vec<Value> {
    let agent = |at: usize| {
        json!({ "id": format!("{id}.{at}"), "title": format!("{id} {at}"),
            "card": { "map": map, "lines": [[{ "text": "working" }]] } })
    };
    let card = json!({ "border": "open-folder", "map": map, "label": "PROJECT" });
    vec![
        json!({ "id": id, "title": id, "card": card }),
        agent(1),
        agent(2),
    ]
}

fn config(folders: MapFoldersLayout) -> RuviConfig {
    RuviConfig {
        map_transition_duration: TRAVEL_MS,
        map_folders_layout: folders,
        ..RuviConfig::default()
    }
}

/// Three projects, and a team in the second one.
fn screen(folders: MapFoldersLayout) -> Screen {
    let mut editor = EditorState::new();
    editor.open_text("mine\n", None);
    editor.set_last_layout_area(Rect {
        width: 100,
        height: 24,
        ..Rect::default()
    });
    let mut ui = PluginUi::default();
    ui.maps.set_options(&config(folders));
    let mut nodes = project("ruvi", None);
    nodes.extend(project("harness", Some("harness")));
    nodes.extend(project("mcp", Some("mcp")));
    nodes.extend([
        json!({ "id": "team", "title": "Team",
            "card": { "border": "folder", "map": "harness", "opens": "team" } }),
        json!({ "id": "team.open", "title": "Team",
            "card": { "border": "open-folder", "map": "team" } }),
        json!({ "id": "deep", "title": "deep", "card": { "map": "team" } }),
    ]);
    let params = json!({ "title": "Project", "layout": "around", "mode": "map", "nodes": nodes,
        "active": "ruvi.1", "mapFolders": ["ruvi", "harness", "mcp"] });
    let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
    let _ = ui.flows.handle_open("harness", params).unwrap();
    let _ = ui.sync_maps(&mut editor);
    let now = Instant::now();
    let mut screen = Screen { ui, editor, now };
    let _ = screen.after(0);
    screen
}

impl Screen {
    fn after(&mut self, ms: u64) -> bool {
        self.now += Duration::from_millis(ms);
        let (flows, editor) = (&self.ui.flows, &self.editor);
        self.ui.maps.animate(flows, editor, self.now)
    }

    fn press(&mut self, command: &str) {
        let _ = self.ui.map_command(command, &mut self.editor);
        let _ = self.after(0);
    }

    fn map(&mut self) -> std::sync::Arc<MapLayout> {
        let here = layout_here(&mut self.ui.maps, &mut self.ui.flows, &self.editor);
        here.unwrap().2
    }

    /// The cards on their way: their id, column, row, width and height.
    fn moving(&self) -> Vec<(String, isize, isize, usize, usize)> {
        let moving = self.ui.maps.motion.moving().unwrap_or_default();
        let cards = moving.iter().map(|m| {
            let (x, y) = m.at;
            (m.card.id.clone(), x, y, m.card.width, m.card.height)
        });
        cards.collect()
    }

    fn ids(&self) -> Vec<String> {
        self.moving().into_iter().map(|m| m.0).collect()
    }
}

/// Where the folder `id` stands around the open one.
fn around(map: &MapLayout, id: &str) -> (isize, isize) {
    let b = map.folders.boxes.iter().find(|b| b.id == id).unwrap();
    (b.x.cast_signed(), b.y.cast_signed())
}

#[test]
fn the_option_moves_the_folders_at_once() {
    let mut screen = screen(MapFoldersLayout::Side);
    assert_eq!(screen.map().folders.place, FoldersPlace::Side);
    let maps = &mut screen.ui.maps;
    maps.set_options(&config(MapFoldersLayout::Tabs));
    assert_eq!(screen.map().folders.place, FoldersPlace::Tabs);
}

#[test]
fn a_click_on_a_closed_folder_opens_it() {
    for folders in [MapFoldersLayout::Tabs, MapFoldersLayout::Side] {
        let mut screen = screen(folders);
        let (x, y) = around(&screen.map(), "mcp");
        let area = cards_canvas(map_area(&screen.editor));
        let row = area.row + u16::try_from(y + 1).unwrap();
        let at = (u16::try_from(x + 3).unwrap(), row);
        let ui = &mut screen.ui;
        assert!(ui.maps.click(&mut ui.flows, &screen.editor, at));
        let map = screen.map();
        assert_eq!(map.open_folder().unwrap().id, "mcp");
        assert_eq!(map.boxes[0].id, "mcp.1");
    }
}

#[test]
fn between_tabs_the_cards_go_into_theirs_and_come_out_of_theirs() {
    let mut screen = screen(MapFoldersLayout::Tabs);
    screen.press("map.select_up");
    assert_eq!(screen.ids(), [""; 0]);
    screen.press("map.select_right");
    let map = screen.map();
    let (old, new) = (around(&map, "ruvi"), around(&map, "harness"));
    let start = screen.moving();
    let find = |cards: &[(String, isize, isize, usize, usize)], id: &str| {
        let card = cards.iter().find(|m| m.0 == id).cloned();
        card.map(|m| (m.1, m.2)).unwrap()
    };
    let near = |a: (isize, isize), b: (isize, isize)| a.0.abs_diff(b.0) + a.1.abs_diff(b.1) <= 2;
    assert!(near(find(&start, "harness.1"), new), "{start:?}");
    let cards = start.iter().filter(|m| m.0.contains('.'));
    let tops: Vec<_> = cards.map(|m| m.2).collect();
    assert!(tops.iter().all(|top| *top > new.1), "seen between the tabs");
    // The ground stays, and the tabs are over all that moves.
    let ids: Vec<_> = start.iter().map(|m| m.0.as_str()).collect();
    assert_eq!(ids[0], "harness");
    assert_eq!(ids[ids.len() - 3..], ["ruvi", "harness", "mcp"]);
    let moving = screen.ui.maps.motion.moving().unwrap();
    let mut grounds = moving.iter().filter(|m| m.card.kind == MapBoxKind::Open);
    assert!(grounds.all(|m| !m.card.selected), "only its tab says so");
    // So is the line under them.
    let line = &start[ids.len() - 4];
    assert_eq!((line.0.as_str(), line.2, line.4), ("harness", 2, 2));
    let _ = screen.after(TRAVEL_MS - 40);
    let end = screen.moving();
    assert!(near(find(&end, "ruvi.1"), old), "{end:?}");
    assert_eq!(end[0], start[0]);
    let _ = screen.after(1000);
    assert_eq!(screen.ids(), [""; 0]);
}

#[test]
fn beside_each_other_one_folder_closes_as_the_other_opens() {
    let mut screen = screen(MapFoldersLayout::Side);
    let was = around(&screen.map(), "harness");
    screen.press("map.select_up");
    screen.press("map.select_right");
    let start = screen.moving();
    let folder = |cards: &[(String, isize, isize, usize, usize)], id: &str| {
        cards.iter().find(|m| m.0 == id).cloned().unwrap()
    };
    let (_, x, y, width, _) = folder(&start, "harness");
    assert!(
        x.abs_diff(was.0) <= 2 && y.abs_diff(was.1) <= 1,
        "{start:?}"
    );
    assert!(width <= 28);
    assert_eq!(folder(&start, "ruvi").3, 70);
    // The one that stays closed goes to the other side, under them.
    assert_eq!(start[0].0, "mcp");
    let _ = screen.after(TRAVEL_MS - 40);
    let end = screen.moving();
    let to = around(&screen.map(), "ruvi");
    let (_, x, y, width, _) = folder(&end, "ruvi");
    assert!(x.abs_diff(to.0) <= 2 && y.abs_diff(to.1) <= 1, "{end:?}");
    assert!(width <= 28);
    assert!(folder(&end, "harness").3 >= 68);
}

#[test]
fn a_team_grows_over_the_tabs_and_shrinks_under_them() {
    let mut screen = screen(MapFoldersLayout::Tabs);
    let here = layout_here(&mut screen.ui.maps, &mut screen.ui.flows, &screen.editor);
    let (view, session, _) = here.unwrap();
    assert!(view.select(session, "harness"));
    assert!(view.select(session, "team"));
    let _ = screen.after(0);
    let _ = screen.after(1000);
    screen.press("map.enter");
    let ids = screen.ids();
    let at = |id: &str| ids.iter().rposition(|m| m == id).unwrap();
    assert!(at("mcp") < at("team.open"), "{ids:?}");
    let _ = screen.after(1000);
    screen.press("map.up");
    let ids = screen.ids();
    let at = |id: &str| ids.iter().rposition(|m| m == id).unwrap();
    assert!(at("mcp") > at("team.open"), "{ids:?}");
}
