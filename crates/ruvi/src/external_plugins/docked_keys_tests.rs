//! Regression tests and keystroke benchmark for scoped docked attachment
//! refreshes, extension pre-filtering, and per-input inspection caching.

use std::fs;
use std::path::Path;
use std::time::Instant;

use ruvi_core::editor::{EditorState, TabId};
use ruvi_core::tab_context::TabContextMap;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
use ruvi_protocols::plugin::{
    InputRef, TabOpenParams, UiInputOpenParams, UiInputRestoreParams, ViewKey,
};

use super::Docked;
use crate::external_plugins::roots::Root;
use crate::external_plugins::tabs::{self, TabOpenScope};
use crate::images::config::ImagesConfig;
use crate::images::info::count_opens;
use crate::images::info::tests::png_bytes;

const PLUGIN: &str = "harness";

struct MultiTabRig {
    editor: EditorState,
    docked: Docked,
    tab_ids: Vec<TabId>,
    input_ids: Vec<InputRef>,
}

fn multi_tab_rig(root: &Path, count: usize) -> MultiTabRig {
    let mut editor = EditorState::new();
    let mut tabs = TabContextMap::default();
    let mut docked = Docked::default();
    let mut tab_ids = Vec::with_capacity(count);
    let mut input_ids = Vec::with_capacity(count);
    for _ in 0..count {
        let scope = TabOpenScope {
            plugin: PLUGIN,
            project_root: &Root::resolve(root),
            plugin_data_dir: &Root::resolve(root),
            can_access_worktrees: false,
        };
        let params = TabOpenParams {
            root: root.to_string_lossy().into_owned(),
            title: None,
            focus: true,
            transcript: true,
            chat: false,
            home: false,
            at_start: false,
        };
        let opened = tabs::open(&mut editor, &mut tabs, scope, &params).unwrap();
        let tab = TabId(opened.tab.0);
        assert!(docked.add_transcript(&mut editor, tab, PLUGIN).is_some());
        let input_params = UiInputOpenParams {
            images: true,
            tab: ruvi_protocols::plugin::TabRef(tab.0),
            prompt: Some("> ".into()),
            placeholder: None,
            keys: vec![ViewKey {
                key: "<Tab>".into(),
                action: "cycle".into(),
                desc: String::new(),
                reads: false,
            }],
        };
        let input = docked.open(PLUGIN, input_params, &tabs).unwrap().input;
        tab_ids.push(tab);
        input_ids.push(input);
    }
    MultiTabRig {
        editor,
        docked,
        tab_ids,
        input_ids,
    }
}

fn plain(code: KeyCode) -> KeyPress {
    KeyPress::new(code, KeyModifiers::default())
}

fn ctrl(ch: char) -> KeyPress {
    KeyPress::new(KeyCode::Char(ch), KeyModifiers::CTRL)
}

fn write_large_png(path: &Path) {
    let mut data = png_bytes(1920, 1080);
    data.resize(256 * 1024, 0);
    fs::write(path, data).unwrap();
}

fn write_large_source(path: &Path) {
    let data = vec![b'a'; 256 * 1024];
    fs::write(path, data).unwrap();
}

/// Regression test: cursor moves, escape, ignored/plugin-bound keys, inactive
/// tabs, and steady-state typing must not re-open cached or non-image files.
#[test]
fn non_editing_keys_inactive_tabs_and_cached_typing_never_reopen_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = multi_tab_rig(dir.path(), 3);

    let inactive_png = dir.path().join("inactive.png");
    let active_png = dir.path().join("active.png");
    let code_file = dir.path().join("lib.rs");
    write_large_png(&inactive_png);
    write_large_png(&active_png);
    write_large_source(&code_file);

    // Put an unrefreshed image path in an inactive tab (tab 0) so any
    // accidental cross-tab refresh would immediately trigger a disk open.
    let inactive_tab = rig.tab_ids[0];
    let active_tab = *rig.tab_ids.last().unwrap();
    rig.docked
        .inputs
        .get_mut(&inactive_tab)
        .unwrap()
        .text
        .insert(&inactive_png.display().to_string());

    // Paste text with one image and one non-image path into the active tab.
    let seed = format!("{}\n{}", active_png.display(), code_file.display());
    let (took, paste_opens) = count_opens(|| rig.docked.paste(&seed, &mut rig.editor));
    assert!(took);
    assert_eq!(
        paste_opens, 1,
        "only active_png should be opened; lib.rs and inactive tab must not open"
    );

    // Non-editing keys: cursor moves, plugin-bound <Tab>, ignored F1, Escape.
    let non_editing = [
        plain(KeyCode::Left),
        plain(KeyCode::Right),
        plain(KeyCode::Home),
        plain(KeyCode::End),
        ctrl('b'),
        ctrl('e'),
        plain(KeyCode::Tab),
        plain(KeyCode::F(1)),
        plain(KeyCode::Esc),
    ];
    let ((), nav_opens) = count_opens(|| {
        for press in non_editing {
            assert!(
                rig.docked
                    .key(press, &mut rig.editor, true, &mut Vec::new())
            );
        }
    });
    assert_eq!(nav_opens, 0);

    // Refocus and type/edit around the already-inspected paths.
    assert!(rig.docked.key(
        plain(KeyCode::Char('i')),
        &mut rig.editor,
        true,
        &mut Vec::new()
    ));
    let ((), typing_opens) = count_opens(|| {
        for ch in " hello world".chars() {
            assert!(rig.docked.key(
                plain(KeyCode::Char(ch)),
                &mut rig.editor,
                true,
                &mut Vec::new()
            ));
        }
        assert!(rig.docked.key(
            plain(KeyCode::Backspace),
            &mut rig.editor,
            true,
            &mut Vec::new()
        ));
    });
    assert_eq!(typing_opens, 0);
    assert_eq!(
        rig.docked.inputs[&active_tab]
            .images
            .as_ref()
            .unwrap()
            .notes()
            .len(),
        1
    );

    // Changing max_bytes via set_image_options clears the cache.
    let updated = ImagesConfig {
        max_bytes: 512 * 1024,
        ..ImagesConfig::default()
    };
    rig.docked.set_image_options(&updated);
    let ((), after_config_opens) = count_opens(|| {
        assert!(rig.docked.key(
            plain(KeyCode::Char('!')),
            &mut rig.editor,
            true,
            &mut Vec::new()
        ));
    });
    assert_eq!(after_config_opens, 1);

    // Submitting re-validates active_png once and does not touch inactive_tab.
    let ((), submit_opens) = count_opens(|| {
        assert!(rig.docked.key(
            plain(KeyCode::Enter),
            &mut rig.editor,
            true,
            &mut Vec::new()
        ));
    });
    assert_eq!(submit_opens, 1);
}

/// `Docked::restore` refreshes only the single restored tab, not inactive tabs.
#[test]
fn restore_refreshes_only_the_restored_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = multi_tab_rig(dir.path(), 2);

    let other_png = dir.path().join("other.png");
    let restored_png = dir.path().join("restored.png");
    write_large_png(&other_png);
    write_large_png(&restored_png);

    // Unrefreshed path in tab 0; restore into tab 1.
    rig.docked
        .inputs
        .get_mut(&rig.tab_ids[0])
        .unwrap()
        .text
        .insert(&other_png.display().to_string());

    let params = UiInputRestoreParams {
        input: rig.input_ids[1],
        text: restored_png.display().to_string(),
    };
    let (res, opens) = count_opens(|| rig.docked.restore(PLUGIN, &params));
    assert!(res.is_ok());
    assert_eq!(opens, 1, "restore must only inspect the restored tab");
}

/// `Docked::paste_image` refreshes only the active tab, not inactive tabs.
#[test]
fn paste_image_refreshes_only_the_active_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = multi_tab_rig(dir.path(), 2);

    let inactive_png = dir.path().join("inactive.png");
    let copied = dir.path().join("copied");
    write_large_png(&inactive_png);
    fs::write(&copied, png_bytes(4, 5)).unwrap();

    // Unrefreshed path in inactive tab 0.
    rig.docked
        .inputs
        .get_mut(&rig.tab_ids[0])
        .unwrap()
        .text
        .insert(&inactive_png.display().to_string());

    rig.docked.image_options.paste = vec!["cat".into(), copied.display().to_string()];
    let (took, opens) = count_opens(|| {
        rig.docked
            .key(ctrl('v'), &mut rig.editor, true, &mut Vec::new())
    });
    assert!(took);
    assert_eq!(opens, 1, "paste_image must inspect only the pasted image");
    assert_eq!(rig.docked.notice, None);
}

/// An image shown as going that is gone by the time of sending is told.
#[test]
fn an_image_lost_before_sending_is_told() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = multi_tab_rig(dir.path(), 1);
    let png = dir.path().join("lost.png");
    write_large_png(&png);
    assert!(
        rig.docked
            .paste(&png.display().to_string(), &mut rig.editor)
    );
    fs::remove_file(&png).unwrap();
    let enter = plain(KeyCode::Enter);
    assert!(
        rig.docked
            .key(enter, &mut rig.editor, true, &mut Vec::new())
    );
    assert_eq!(
        rig.docked.notice.as_deref(),
        Some("WARN lost.png · not sent: no such file")
    );
}

/// Benchmarks 100 keystrokes across 4 tabs populated with pasted images and
/// non-image paths, asserting zero disk opens after initial path entry.
#[test]
fn benchmark_100_keystrokes_across_4_tabs() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = multi_tab_rig(dir.path(), 4);

    let mut png_files = Vec::new();
    let mut code_files = Vec::new();
    for i in 0..4 {
        let png = dir.path().join(format!("shot-{i}.png"));
        let code = dir.path().join(format!("module-{i}.rs"));
        write_large_png(&png);
        write_large_source(&code);
        png_files.push(png);
        code_files.push(code);
    }

    // Seed all 4 tabs with a pasted image and two non-image source paths.
    for (i, &tab) in rig.tab_ids.iter().enumerate() {
        let input = rig.docked.inputs.get_mut(&tab).unwrap();
        let mark = input
            .images
            .as_mut()
            .unwrap()
            .add_pasted(png_files[i].clone());
        let seed = format!(
            "{mark}\n{}\nsee {} ",
            code_files[i].display(),
            code_files[(i + 1) % 4].display()
        );
        input.text.insert(&seed);
        rig.docked.refresh_tab_images(tab);
    }

    // Measure 100 steady-state keystrokes in the active tab (mix of typing
    // and cursor movement).
    let start = Instant::now();
    let ((), opens) = count_opens(|| {
        for i in 0..100 {
            let press = match i % 5 {
                0..=2 => plain(KeyCode::Char('x')),
                3 => plain(KeyCode::Left),
                _ => plain(KeyCode::Right),
            };
            assert!(
                rig.docked
                    .key(press, &mut rig.editor, true, &mut Vec::new())
            );
        }
    });
    let elapsed = start.elapsed();
    eprintln!(
        "BENCH 100 keystrokes (4 tabs): opens={opens}, elapsed={:.3}ms",
        elapsed.as_secs_f64() * 1000.0
    );
    assert_eq!(opens, 0, "steady-state typing must perform zero disk opens");
}
