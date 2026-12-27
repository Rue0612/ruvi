use std::path::PathBuf;

use ruvi_core::editor::FloatId;
use ruvi_modal::keymap_spec::{BindEnv, Binding, bind};
use ruvi_modal::{CommandId, InsertPos, OperatorKind, OperatorTarget, VisualKind};
use ruvi_tui::ui::KeyModifiers as UiKeyModifiers;

use super::*;
use crate::keymaps::{Features, register_feature_defaults};

fn lsp_menu_for_read() -> EditorMenu {
    let mut editor = EditorState::new();
    let mut modal = ModalEngine::new();
    register_feature_defaults(
        modal.registry_mut(),
        Features {
            file_tree: None,
            terminal: false,
        },
    );
    let (groups, actions) = build_text_menu(&editor, modal.registry(), Mode::Normal, true);
    let mut menu = EditorMenu::default();
    assert!(menu.open(groups, actions, (0, 0), (80, 24)));
    let _ = &mut editor;
    menu
}

fn typed(menu: &mut EditorMenu, key: char) -> Option<MenuInput> {
    menu.read(KeyPress::new(
        ModalKeyCode::Char(key),
        ModalKeyModifiers::NONE,
    ))
}

#[test]
fn a_long_key_waits_for_its_end_before_it_takes_an_item() {
    let mut menu = lsp_menu_for_read();
    assert_eq!(typed(&mut menu, 'g'), None);
    assert_eq!(typed(&mut menu, 'r'), None);
    assert_eq!(
        typed(&mut menu, 'n'),
        Some(MenuInput::Key("grn".to_owned()))
    );
}

#[test]
fn j_and_k_move_and_capital_k_is_an_item() {
    let mut menu = lsp_menu_for_read();
    assert_eq!(typed(&mut menu, 'j'), Some(MenuInput::Down));
    assert_eq!(typed(&mut menu, 'k'), Some(MenuInput::Up));
    assert_eq!(typed(&mut menu, 'K'), Some(MenuInput::Key("K".to_owned())));
}

#[test]
fn small_viewport_refuses_focus_and_resize_auto_closes() {
    let mut editor = EditorState::new();
    let mut modal = ModalEngine::new();
    let mut menu = EditorMenu::default();

    // 5x10 is below the minimum menu width: refuses focus and sets notice.
    assert!(!open_for_window(
        &mut menu,
        (0, 2),
        false,
        &mut editor,
        &mut modal,
        (5, 10),
        false,
    ));
    assert!(!menu.has_focus());
    assert!(modal.status_message().is_some());

    // 30x6 fits and opens.
    modal.set_status_message(None);
    assert!(open_for_window(
        &mut menu,
        (1, 2),
        false,
        &mut editor,
        &mut modal,
        (30, 6),
        false,
    ));
    assert!(menu.has_focus());

    // Shrinking below the minimum width auto-closes without leaving a focus trap.
    assert!(menu.clamp_to_viewport(5, 10));
    assert!(!menu.has_focus());
}

#[test]
fn insert_mode_opens_insert_safe_menu_and_pastes_semantically() {
    let mut editor = EditorState::new();
    editor.yank_to_register(
        None,
        RegisterEntry {
            text: "hello".to_owned(),
            kind: RegisterKind::Charwise,
            block_width: None,
        },
    );
    let mut modal = ModalEngine::new();
    let _ = modal.execute_action(Action::EnterInsert(InsertPos::Before), &mut editor);
    assert_eq!(modal.mode(), Mode::Insert);

    let mut menu = EditorMenu::default();
    open_at(&mut menu, (1, 1), &mut editor, &mut modal, (80, 24), false);
    assert!(menu.has_focus());
    let items: Vec<&str> = menu
        .menu()
        .expect("insert menu opened")
        .items
        .iter()
        .map(|i| i.label.as_str())
        .collect();
    assert_eq!(items, vec!["Paste", "Normal mode"]);

    let mut requests = Vec::new();
    let mut host = crate::plugin::PluginHost::default();
    host.register(plugin_spec());
    host.load(PLUGIN_NAME);
    if let Some(plugin) = host.get_mut::<EditorMenu>() {
        open_at(plugin, (1, 1), &mut editor, &mut modal, (80, 24), false);
    }
    let reqs = host
        .handle_key(
            KeyPress::new(ModalKeyCode::Enter, ModalKeyModifiers::NONE),
            &editor,
            modal.registry(),
            (80, 24),
        )
        .expect("menu handles Enter");
    requests.extend(reqs);
    assert_eq!(requests.len(), 0);
    let chosen = host
        .get_mut::<EditorMenu>()
        .and_then(|p| p.pending_action.take());
    assert_eq!(chosen, Some(EditorMenuAction::InsertPaste));
}

#[test]
fn custom_keymaps_update_hints_and_dispatch_semantic_actions() {
    let mut editor = EditorState::new();
    let _ = editor.open_file(&PathBuf::from("demo.rs"));
    let mut modal = ModalEngine::new();
    register_feature_defaults(
        modal.registry_mut(),
        Features {
            file_tree: Some(FloatId(1)),
            terminal: false,
        },
    );
    let popup = |_: &str| None;
    let env = BindEnv {
        popup: &popup,
        is_command: None,
    };
    // Remap grn -> <leader>r, unbind gd & grd, and unbind y in visual mode.
    bind(modal.registry_mut(), "normal", "grn", Binding::Unmap, &env).unwrap();
    bind(
        modal.registry_mut(),
        "normal",
        "<leader>r",
        Binding::To {
            action: "lsp.rename",
            desc: None,
        },
        &env,
    )
    .unwrap();
    bind(modal.registry_mut(), "normal", "gd", Binding::Unmap, &env).unwrap();
    bind(modal.registry_mut(), "normal", "grd", Binding::Unmap, &env).unwrap();
    bind(modal.registry_mut(), "visual", "y", Binding::Unmap, &env).unwrap();

    let (groups, actions) = build_text_menu(&editor, modal.registry(), Mode::Normal, true);
    let normal_menu = ContextMenu::new(groups, (0, 0));
    let def_idx = normal_menu
        .items
        .iter()
        .position(|i| i.label == "Go to definition")
        .unwrap();
    let rename_idx = normal_menu
        .items
        .iter()
        .position(|i| i.label == "Rename")
        .unwrap();
    assert_eq!(normal_menu.items[def_idx].key, "");
    assert_eq!(normal_menu.items[rename_idx].key, "<Space>r");
    assert_eq!(
        actions[def_idx],
        EditorMenuAction::Modal(Action::Custom(CommandId::new("lsp.definition")))
    );
    assert_eq!(
        actions[rename_idx],
        EditorMenuAction::Modal(Action::Custom(CommandId::new("lsp.rename")))
    );

    let (vgroups, vactions) = build_text_menu(
        &editor,
        modal.registry(),
        Mode::Visual(VisualKind::Char),
        false,
    );
    let visual_menu = ContextMenu::new(vgroups, (0, 0));
    assert_eq!(visual_menu.items[0].label, "Copy");
    assert_eq!(visual_menu.items[0].key, "");
    assert_eq!(
        vactions[0],
        EditorMenuAction::Modal(Action::ApplyOperator {
            op: OperatorKind::Yank,
            register: None,
            count: 1,
            target: OperatorTarget::VisualSelection,
        })
    );
}

#[test]
fn keyboard_open_anchors_at_cursor_and_pointer_click_still_works() {
    let mut editor = EditorState::new();
    let mut modal = ModalEngine::new();
    let mut grid = CellGrid::new(80, 24);
    let mut host = crate::plugin::PluginHost::default();
    host.register(plugin_spec());
    host.load(PLUGIN_NAME);
    let at = cursor_anchor(&mut editor, &grid);
    if let Some(plugin) = host.get_mut::<EditorMenu>() {
        assert!(open_for_window(
            plugin,
            at,
            false,
            &mut editor,
            &mut modal,
            (80, 24),
            false
        ));
        assert_eq!(plugin.menu().unwrap().at, at);
    }
    let click = MouseEvent {
        kind: MouseKind::Down(MouseButton::Left),
        column: 79,
        row: 23,
        modifiers: UiKeyModifiers::NONE,
    };
    let _ = host.handle_mouse(click, &editor, modal.registry(), (80, 24));
    assert!(!host.has_focus());
    let _ = &mut grid;
}

#[test]
fn ex_menu_command_dispatches_context_menu_open() {
    let mut editor = EditorState::new();
    let mut modal = ModalEngine::new();
    let ctx = ruvi_modal::ScopeContext::new(editor.active_buffer_id());
    for ch in [':', 'm', 'e', 'n', 'u'] {
        let actions = modal.handle_key(
            KeyPress::new(ModalKeyCode::Char(ch), ModalKeyModifiers::NONE),
            &ctx,
        );
        for action in actions {
            let _ = modal.execute_action(action, &mut editor);
        }
    }
    let actions = modal.handle_key(
        KeyPress::new(ModalKeyCode::Enter, ModalKeyModifiers::NONE),
        &ctx,
    );
    let outcomes: Vec<_> = actions
        .into_iter()
        .map(|action| modal.execute_action(action, &mut editor).unwrap())
        .collect();
    assert!(
        outcomes.contains(&ruvi_modal::DispatchOutcome::Custom(CommandId::new(
            "context_menu.open"
        )))
    );
}

#[test]
fn keyboard_anchor_counts_gutter_scroll_and_wide_characters() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.txt");
    std::fs::write(&path, format!("{}x\n", "漢".repeat(30))).unwrap();
    let mut editor = EditorState::new();
    editor.open_file(&path).unwrap();
    let grid = CellGrid::new(40, 10);
    let line_start = cursor_anchor(&mut editor, &grid);
    assert!(line_start.1 > 0, "the gutter comes before the text");

    editor.set_cursor(CharIdx(3));
    let after_wide = cursor_anchor(&mut editor, &grid);
    assert_eq!(after_wide.1, line_start.1 + 6);

    if editor.active_window().options.wrap {
        editor.toggle_wrap();
    }
    editor.set_cursor(CharIdx(30));
    sync_viewport(&mut editor, 40, 10);
    let scrolled = cursor_anchor(&mut editor, &grid);
    assert!(editor.active_window().left_col.0 > 0);
    assert!(scrolled.1 < 40 && scrolled.1 >= line_start.1);
    let cell = editor.active_window().left_col.0;
    assert_eq!(
        usize::from(scrolled.1),
        usize::from(line_start.1) + 60 - cell
    );
}
