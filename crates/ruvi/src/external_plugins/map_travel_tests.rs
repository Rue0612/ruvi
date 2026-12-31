use std::time::Instant;

use ruvi_core::editor::EditorState;
use ruvi_core::flow::map::MapDirection;
use ruvi_protocols::plugin::UiFlowOpenParams;
use serde_json::json;

use super::super::map_tab::{layout_here, sizes};
use super::*;
use crate::config::RuviConfig;
use crate::external_plugins::PluginUi;

const GLIDE_MS: u64 = 80;
const TRAVEL_MS: u64 = 320;

struct Screen {
    ui: PluginUi,
    editor: EditorState,
    now: Instant,
}

/// Two teams with a task each, on a 100x24 screen.
fn screen(smooth: bool) -> Screen {
    let mut editor = EditorState::new();
    editor.open_text("mine\n", None);
    let _ = editor.compute_tab_layout(100, 24);
    let mut ui = PluginUi::default();
    let team = |id: &str, column: i8| {
        json!({ "id": id, "title": id,
            "card": { "place": { "column": column, "row": 0 }, "opens": id } })
    };
    let task = |id: &str, team: &str, group: &str| {
        json!({ "id": id, "title": id, "group": group, "card": {
            "map": team, "place": { "column": 1, "row": 0 }, "stage": group } })
    };
    let hub = |id: &str| {
        json!({ "id": format!("{id}.hub"), "title": id,
            "card": { "map": id, "place": { "column": 0, "row": 0 } } })
    };
    let columns = json!([{ "label": "Free" }, { "label": "Working" }]);
    let params = json!({ "title": "Plan", "layout": "around", "columns": columns,
        "stages": columns, "nodes": [
            { "id": "ruvi", "title": "ruvi", "card": { "place": { "column": 0, "row": 0 } } },
            team("search", -1), team("screens", 1), hub("search"), hub("screens"),
            task("accents", "search", "Working"), task("keys", "screens", "Free")] });
    let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
    let _ = ui.flows.handle_open("harness", params).unwrap();
    let _ = ui.sync_maps(&mut editor);
    ui.maps.set_motion_options(&RuviConfig {
        map_smooth_scroll: smooth,
        map_smooth_scroll_duration: GLIDE_MS,
        map_transition_duration: TRAVEL_MS,
        ..RuviConfig::default()
    });
    let mut screen = Screen {
        ui,
        editor,
        now: Instant::now(),
    };
    let _ = screen.after(0);
    screen
}

impl Screen {
    /// Draws the frame `ms` later. Returns whether something moved.
    fn after(&mut self, ms: u64) -> bool {
        self.now += Duration::from_millis(ms);
        let (flows, editor) = (&self.ui.flows, &self.editor);
        self.ui.maps.animate(flows, editor, self.now)
    }

    fn show(&mut self, layout: FlowLayout) {
        let maps = &mut self.ui.maps;
        assert!(maps.show_as(layout, &mut self.ui.flows, &self.editor));
        let _ = self.after(0);
    }

    /// The cards on their way: their id, where they are and whether they
    /// show as selected.
    fn moving(&self) -> Vec<(String, (isize, isize), bool)> {
        let moving = self.ui.maps.motion.moving().unwrap_or_default();
        let cards = moving.iter();
        cards
            .map(|m| (m.card.id.clone(), m.at, m.card.selected))
            .collect()
    }

    fn select(&mut self, id: &str) {
        let here = layout_here(&mut self.ui.maps, &mut self.ui.flows, &self.editor);
        let (view, session, _) = here.unwrap();
        let _ = view.select(session, id);
        let _ = self.after(1000);
    }

    /// Where card `id` stands once nothing moves.
    fn place(&mut self, id: &str) -> (isize, isize) {
        let here = layout_here(&mut self.ui.maps, &mut self.ui.flows, &self.editor);
        let (_, _, map) = here.unwrap();
        let at = map.find(id).unwrap();
        (at.x.cast_signed(), at.y.cast_signed())
    }
}

#[test]
fn tasks_come_out_of_their_team_and_go_back_into_it() {
    let mut screen = screen(true);
    screen.select("search");
    screen.show(FlowLayout::Columns);
    let first = screen.moving();
    // Both tasks, the selected one on top, near the team each came from.
    let ids: Vec<_> = first.iter().map(|c| (c.0.as_str(), c.2)).collect();
    assert_eq!(ids, [("keys", false), ("accents", true)]);
    assert!(first[0].1.0 > first[1].1.0, "{first:?}");
    let _ = screen.after(TRAVEL_MS);
    assert_eq!(screen.moving(), []);
    screen.show(FlowLayout::Around);
    let back = screen.moving();
    // While the task goes in, only it shows as selected.
    let on: Vec<_> = back.iter().filter(|c| c.2).map(|c| &c.0).collect();
    assert_eq!(on, ["accents"]);
    assert_eq!(back.len(), 5);
}

#[test]
fn a_card_on_both_views_goes_from_one_place_to_the_other() {
    let mut screen = screen(true);
    screen.show(FlowLayout::Columns);
    let _ = screen.after(1000);
    screen.select("accents");
    let from = screen.place("accents");
    screen.show(FlowLayout::Stages);
    let to = screen.place("accents");
    assert_ne!(from, to);
    let mut seen = vec![from.0];
    while screen.ui.maps.motion_wait().is_some() {
        let cards = screen.moving();
        seen.push(cards.iter().find(|c| c.0 == "accents").unwrap().1.0);
        assert!(screen.after(16));
    }
    seen.push(to.0);
    assert!(seen.is_sorted(), "{seen:?}");
    // Twice as long as a glide.
    assert!((18..=21).contains(&seen.len()), "{}", seen.len());
    assert!(!screen.after(16));
}

#[test]
fn a_key_on_the_way_ends_it() {
    let mut screen = screen(true);
    screen.show(FlowLayout::Columns);
    assert!(screen.ui.maps.motion.moving().is_some());
    let here = layout_here(&mut screen.ui.maps, &mut screen.ui.flows, &screen.editor);
    let (view, session, _) = here.unwrap();
    let sizes = sizes(&screen.editor);
    assert!(view.select_toward(session, sizes, MapDirection::Right));
    assert!(screen.after(16));
    assert!(screen.ui.maps.motion.moving().is_none());
}

#[test]
fn without_smooth_scroll_the_cards_are_there_at_once() {
    let mut screen = screen(false);
    screen.show(FlowLayout::Columns);
    assert_eq!(screen.moving(), []);
    assert_eq!(screen.ui.maps.motion_wait(), None);
}

#[test]
fn the_cards_take_their_own_time_and_none_with_zero() {
    let mut screen = screen(true);
    screen.show(FlowLayout::Columns);
    assert!(screen.after(2 * GLIDE_MS));
    assert_ne!(screen.moving(), []);
    screen.ui.maps.set_motion_options(&RuviConfig {
        map_transition_duration: 0,
        ..RuviConfig::default()
    });
    let _ = screen.after(0);
    screen.show(FlowLayout::Stages);
    assert_eq!(screen.moving(), []);
}

#[test]
fn the_way_is_slow_at_both_ends_and_whole_at_the_end() {
    let at = |ms| eased(Duration::from_millis(ms), Duration::from_millis(300));
    assert_eq!((at(0), at(150), at(300), at(900)), (0, 500, 1000, 1000));
    assert!(at(30) < 100 && at(270) > 900);
    assert_eq!((part(-7, 500), part(7, 500), part(7, 0)), (-4, 4, 0));
}

/// Two versions with a task each, on the timeline of a 100x24 screen.
fn versions() -> Screen {
    let mut screen = screen(true);
    let version =
        |id: &str| json!({ "id": id, "title": id, "card": { "label": id, "border": "folder" } });
    let task = |id: &str, folder: &str| json!({ "id": id, "title": id, "card": { "stage": "Now", "folder": folder } });
    let params = json!({ "title": "Versions", "layout": "stages",
        "stages": [{ "label": "Now" }], "folders": ["v1", "v2"],
        "nodes": [version("v1"), version("v2"), task("sort", "v1"), task("history", "v2")] });
    let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
    let _ = screen.ui.flows.handle_open("harness", params).unwrap();
    let _ = screen.ui.sync_maps(&mut screen.editor);
    let _ = screen.after(0);
    let _ = screen.after(TRAVEL_MS);
    screen
}

#[test]
fn another_folder_takes_its_cards_out_and_puts_the_others_in() {
    let mut screen = versions();
    let here = layout_here(&mut screen.ui.maps, &mut screen.ui.flows, &screen.editor);
    let (view, session, _) = here.unwrap();
    let _ = view.select(session, "v2");
    let _ = screen.after(0);
    let moving = screen.moving();
    let ids: Vec<_> = moving.iter().map(|(id, ..)| id.as_str()).collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert!(ids.contains(&"sort") && ids.contains(&"history"));
    // `history` starts at the folder it comes out of, over the headings.
    let (_, at, _) = moving.iter().find(|(id, ..)| id == "history").unwrap();
    assert!(at.1 < 4, "{at:?}");
}

#[test]
fn a_team_grows_into_its_folder_and_shrinks_back_into_its_card() {
    let mut screen = screen(true);
    let params = json!({ "title": "Teams", "layout": "around", "nodes": [
        { "id": "core", "title": "Core", "card": { "border": "folder", "opens": "core" } },
        { "id": "tui", "title": "Tui", "card": { "border": "folder" } },
        { "id": "core.open", "title": "Core", "card": { "border": "open-folder", "map": "core" } },
        { "id": "goal", "title": "goal", "card": { "border": "heading", "map": "core" } },
        { "id": "agent", "title": "agent", "card": { "map": "core", "under": "goal" } }] });
    let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
    let _ = screen.ui.flows.handle_open("harness", params).unwrap();
    let _ = screen.ui.sync_maps(&mut screen.editor);
    let _ = screen.after(1000);
    let card = screen.place("core");
    let _ = screen.ui.map_command("map.enter", &mut screen.editor);
    let mut widths = Vec::new();
    let mut moves = screen.after(0);
    while moves {
        let moving = screen.ui.maps.motion.moving().unwrap_or_default();
        if moving.is_empty() {
            break;
        }
        // The folder is over the map it covers, and under what comes out.
        let ids: Vec<_> = moving.iter().map(|m| m.card.id.as_str()).collect();
        assert_eq!(ids[..2].iter().filter(|id| **id == "tui").count(), 1);
        assert_eq!(ids[2..], ["core.open", "goal", "agent"]);
        let folder = &moving[2];
        widths.push(folder.card.width);
        moves = screen.after(16);
    }
    assert!(widths.is_sorted(), "{widths:?}");
    let here = layout_here(&mut screen.ui.maps, &mut screen.ui.flows, &screen.editor);
    let whole = here.unwrap().2.open_folder().unwrap().width;
    assert!(
        widths[0] <= 32 && widths.last() == Some(&whole),
        "{widths:?}"
    );
    // Along a row nothing leaves the folder, and `-` does.
    let _ = screen
        .ui
        .map_command("map.select_right", &mut screen.editor);
    assert!(!screen.after(0));
    let _ = screen.ui.map_command("map.up", &mut screen.editor);
    let _ = screen.after(0);
    let _ = screen.after(TRAVEL_MS - 40);
    let moving = screen.moving();
    let ids: Vec<_> = moving.iter().map(|(id, ..)| id.as_str()).collect();
    assert_eq!(ids[2..], ["core.open", "goal", "agent"]);
    let (_, at, _) = moving[2];
    assert!(at.0.abs_diff(card.0) <= 2, "{at:?} {card:?}");
}

#[test]
fn a_team_grows_over_the_open_folder_of_its_project() {
    let mut screen = screen(true);
    let params = json!({ "title": "Teams", "layout": "around", "active": "core", "nodes": [
        { "id": "ruvi", "title": "ruvi", "card": { "border": "open-folder" } },
        { "id": "core", "title": "Core", "card": { "border": "folder", "opens": "core" } },
        { "id": "tui", "title": "Tui", "card": { "border": "folder" } },
        { "id": "core.open", "title": "Core", "card": { "border": "open-folder", "map": "core" } },
        { "id": "agent", "title": "agent", "card": { "map": "core" } }] });
    let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
    let _ = screen.ui.flows.handle_open("harness", params).unwrap();
    let _ = screen.ui.sync_maps(&mut screen.editor);
    let _ = screen.after(1000);
    // The project stays under the team, with its teams in it, both ways.
    for command in ["map.enter", "map.up"] {
        let _ = screen.ui.map_command(command, &mut screen.editor);
        let _ = screen.after(0);
        let _ = screen.after(TRAVEL_MS / 2);
        let moving = screen.moving();
        let ids: Vec<_> = moving.iter().map(|(id, ..)| id.as_str()).collect();
        assert_eq!(
            ids,
            ["ruvi", "core", "tui", "core.open", "agent"],
            "{command}"
        );
        let _ = screen.after(1000);
    }
}
