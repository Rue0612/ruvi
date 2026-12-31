use ruvi_core::sandbox::real_path;

use super::*;
use crate::images::info::tests::png_bytes;

fn no_viewer() -> ImagesConfig {
    ImagesConfig {
        open: Vec::new(),
        ..ImagesConfig::default()
    }
}

#[test]
fn a_card_says_what_the_image_is_and_only_real_images_open() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("shot.png");
    let fake = dir.path().join("fake.png");
    std::fs::write(&real, png_bytes(1280, 720)).unwrap();
    std::fs::write(&fake, "#!/bin/sh").unwrap();
    let root = Root::resolve(dir.path());
    let roots = [root.clone()];
    let options = no_viewer();

    let (text, found) = card(&real.display().to_string(), &roots, &options);
    assert_eq!(text, format!("shot.png · PNG · 1280×720 · 1 KB\n{HINT}"));
    let (stored_path, stored_root) = found.unwrap();
    assert_eq!(stored_path, real_path(&real));
    assert_eq!(stored_root, root);

    assert_eq!(card(&fake.display().to_string(), &roots, &options).1, None);
    assert_eq!(card("relative.png", &roots, &options).1, None);
    assert!(open(&fake, &roots, &options).unwrap().contains("not a PNG"));
    assert!(
        open(&stored_path, &roots, &options)
            .unwrap()
            .contains("could not start")
    );
}

#[test]
fn card_rejects_outside_paths_without_leaking_existence() {
    let project = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let existing = outside.path().join("canary.png");
    let missing = outside.path().join("missing.png");
    std::fs::write(&existing, png_bytes(1280, 720)).unwrap();
    let roots = [Root::resolve(project.path())];
    let options = no_viewer();

    let (existing_text, existing_found) = card(&existing.display().to_string(), &roots, &options);
    let (missing_text, missing_found) = card(&missing.display().to_string(), &roots, &options);

    assert_eq!(existing_found, None);
    assert_eq!(missing_found, None);
    assert_eq!(existing_text, format!("canary.png\n{OUTSIDE}"));
    assert_eq!(
        existing_text.replace("canary.png", "missing.png"),
        missing_text
    );
    assert!(!existing_text.contains("1280×720"));
    assert!(open(&existing, &roots, &options).unwrap().contains(OUTSIDE));

    // In an allowed folder, a file that is no image is still called that.
    let fake = project.path().join("fake.png");
    std::fs::write(&fake, "#!/bin/sh").unwrap();
    let (fake_text, _) = card(&fake.display().to_string(), &roots, &options);
    assert_eq!(fake_text, format!("fake.png\n{NOT_AN_IMAGE}"));
}

#[cfg(unix)]
#[test]
fn card_and_open_reject_symlinks_escaping_allowed_roots() {
    use std::os::unix::fs::symlink;

    let project = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("canary.png");
    std::fs::write(&secret, png_bytes(1280, 720)).unwrap();

    let file_link = project.path().join("escape_link.png");
    symlink(&secret, &file_link).unwrap();

    let dir_link = project.path().join("escape_dir");
    symlink(outside.path(), &dir_link).unwrap();

    let roots = [Root::resolve(project.path())];
    let options = no_viewer();

    let (link_text, link_found) = card(&file_link.display().to_string(), &roots, &options);
    assert_eq!(link_found, None);
    assert_eq!(link_text, format!("escape_link.png\n{OUTSIDE}"));
    assert!(!link_text.contains("canary.png"));
    assert!(!link_text.contains("1280×720"));

    let via_dir = dir_link.join("canary.png");
    let (dir_text, dir_found) = card(&via_dir.display().to_string(), &roots, &options);
    assert_eq!(dir_found, None);
    assert_eq!(dir_text, format!("canary.png\n{OUTSIDE}"));

    // A legitimate in-root PNG replaced by an escaping symlink before open.
    let swapped = project.path().join("swapped.png");
    std::fs::write(&swapped, png_bytes(640, 480)).unwrap();
    let (_, found) = card(&swapped.display().to_string(), &roots, &options);
    let (stored_path, stored_root) = found.unwrap();
    std::fs::remove_file(&swapped).unwrap();
    symlink(&secret, &swapped).unwrap();

    let err = open(&stored_path, &[stored_root], &options).unwrap();
    assert!(err.contains(OUTSIDE), "unexpected error: {err}");
}

#[test]
fn chat_append_confines_image_blocks_and_mirror_buffer() {
    use ruvi_core::editor::{EditorState, MemoryClipboard, WindowOptions};
    use ruvi_protocols::plugin::{ChatBlock, ChatBlockKind, TabRef};

    let project = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let inside_png = project.path().join("inside.png");
    let outside_png = outside.path().join("canary.png");
    std::fs::write(&inside_png, png_bytes(640, 480)).unwrap();
    std::fs::write(&outside_png, png_bytes(1280, 720)).unwrap();

    let image_block = |id, path: &Path| ChatBlock {
        subject: None,
        id,
        kind: ChatBlockKind::Image,
        text: path.display().to_string(),
        task: None,
    };
    let mut blocks = vec![image_block(1, &inside_png), image_block(2, &outside_png)];
    #[cfg(unix)]
    {
        let link = project.path().join("escape_link.png");
        std::os::unix::fs::symlink(&outside_png, &link).unwrap();
        blocks.push(image_block(3, &link));
    }

    let mut chats = ChatTabs::default();
    let mut editor =
        EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
    let tab = editor.new_tab();
    chats.open(&mut editor, tab, "harness", None);
    let roots = [Root::resolve(project.path())];
    chats
        .append(
            &mut editor,
            "harness",
            ChatAppendParams {
                tab: TabRef(tab.0),
                blocks,
            },
            &roots,
        )
        .unwrap();

    let mirror = editor.active_buffer().rope().to_string();
    assert!(mirror.contains("inside.png · PNG · 640×480"), "{mirror}");
    assert!(
        mirror.contains("canary.png\nCannot show this file"),
        "{mirror}"
    );
    assert!(!mirror.contains("1280×720"), "{mirror}");
    #[cfg(unix)]
    assert!(
        mirror.contains("escape_link.png\nCannot show this file"),
        "{mirror}"
    );
}

#[test]
fn user_submitted_image_can_be_echoed_only_by_receiving_plugin() {
    use ruvi_core::editor::{EditorState, MemoryClipboard, WindowOptions};
    use ruvi_protocols::plugin::{ChatBlock, ChatBlockKind, TabRef, UiInputOpenParams};

    let project = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let attached = outside.path().join("pasted-1.png");
    std::fs::write(&attached, png_bytes(800, 600)).unwrap();

    let mut ui = PluginUi::default();
    let mut editor =
        EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
    let tab = editor.new_tab();
    ui.chats.open(&mut editor, tab, "harness", None);
    ui.tabs.insert(
        tab,
        ruvi_core::tab_context::TabContext {
            root: project.path().to_path_buf(),
            title: None,
            owner_plugin: Some("harness".into()),
        },
    );
    ui.docked
        .open(
            "harness",
            UiInputOpenParams {
                tab: TabRef(tab.0),
                prompt: None,
                placeholder: None,
                keys: Vec::new(),
                images: true,
            },
            &ui.tabs,
        )
        .unwrap();
    let input = ui.docked.inputs.get_mut(&tab).unwrap();
    let mark = input.images.as_mut().unwrap().add_pasted(attached.clone());
    input.text.insert(&mark);
    input.images.as_mut().unwrap().refresh(
        input.text.text(),
        None,
        ui.docked.image_options.max_bytes,
    );
    ui.docked.submit(tab, &mut Vec::new());

    let scope = CallScope {
        project_root: Root::resolve(project.path()),
        data_dir: Root::resolve(data.path()),
        reads_project: false,
    };
    let echo = ChatAppendParams {
        tab: TabRef(tab.0),
        blocks: vec![ChatBlock {
            subject: None,
            id: 1,
            kind: ChatBlockKind::Image,
            text: attached.display().to_string(),
            task: None,
        }],
    };
    ui.append_chat(&mut editor, "harness", echo, &scope)
        .unwrap();
    let harness_mirror = editor.active_buffer().rope().to_string();
    assert!(
        harness_mirror.contains("pasted-1.png · PNG · 800×600"),
        "{harness_mirror}"
    );

    // Another plugin never received the image and cannot echo it.
    let other_tab = editor.new_tab();
    ui.chats.open(&mut editor, other_tab, "other", None);
    let probe = ChatAppendParams {
        tab: TabRef(other_tab.0),
        blocks: vec![ChatBlock {
            subject: None,
            id: 1,
            kind: ChatBlockKind::Image,
            text: attached.display().to_string(),
            task: None,
        }],
    };
    ui.append_chat(&mut editor, "other", probe, &scope).unwrap();
    let other_mirror = editor.active_buffer().rope().to_string();
    assert!(
        other_mirror.contains("pasted-1.png\nCannot show this file"),
        "{other_mirror}"
    );
    assert!(!other_mirror.contains("800×600"), "{other_mirror}");
}
