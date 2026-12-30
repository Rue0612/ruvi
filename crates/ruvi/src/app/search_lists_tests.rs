use std::path::{Path, PathBuf};

use ruvi_modal::CommandId;

use super::*;
use crate::keymaps::{Features, register_feature_defaults};

fn modal() -> ModalEngine {
    let mut modal = ModalEngine::new();
    register_feature_defaults(
        modal.registry_mut(),
        Features {
            file_tree: None,
            terminal: false,
        },
    );
    modal
}

fn item<'a>(items: &'a [ListItem], name: &str) -> &'a ListItem {
    items.iter().find(|i| i.name == name).expect(name)
}

#[test]
fn a_key_that_runs_a_command_runs_it_and_others_are_only_named() {
    let modal = modal();
    let items = key_items(modal.registry());
    assert_eq!(
        item(&items, "n  <Space>sh").request,
        HostRequest::Run(Action::Custom(CommandId::new("picker.help")))
    );
    let typed = items
        .iter()
        .filter(|i| matches!(&i.request, HostRequest::Message(m) if m.starts_with("Press ")));
    assert!(typed.count() > 0);
    assert!(items[0].name.starts_with("n  "), "normal mode comes first");
}

#[test]
fn a_command_goes_to_the_command_line() {
    let items = command_items(&modal());
    assert_eq!(
        item(&items, ":write").request,
        HostRequest::CommandLine("write ".to_owned())
    );
    assert_eq!(
        item(&items, ":quit").request,
        HostRequest::CommandLine("quit".to_owned())
    );
}

#[test]
fn the_searches_are_listed_with_the_key_in_effect() {
    let modal = modal();
    let items = search_items(modal.registry());
    let files = item(&items, "Files of the project");
    assert_eq!(files.about, "<Space>sf");
    let run = |id: &str| HostRequest::Run(Action::Custom(CommandId::new(id)));
    assert_eq!(files.request, run("picker.files"));

    // A search with no key stays, as this list can still open it.
    let items = search_items(&KeymapRegistry::new());
    assert_eq!(item(&items, "Files of the project").about, "");
}

/// Why: a search added later must not be forgotten here.
#[test]
fn every_search_with_a_key_is_listed() {
    let modal = modal();
    let items = search_items(modal.registry());
    for (_, entry) in modal.registry().all_entries() {
        let Action::Custom(id) = &entry.action else {
            continue;
        };
        if id.as_str().starts_with("picker.") && ![SEARCHES, RESUME].contains(&id.as_str()) {
            let request = HostRequest::Run(entry.action.clone());
            assert!(items.iter().any(|i| i.request == request), "{id:?}");
        }
    }
}

#[test]
fn every_help_tag_is_listed() {
    let items = help_items();
    assert_eq!(items.len(), help::all_tags().len());
    assert_eq!(
        item(&items, "motions").request,
        HostRequest::Help("motions".to_owned())
    );
}

#[test]
fn choosing_a_command_opens_the_command_line_holding_it() {
    let mut editor = EditorState::new();
    let mut modal = modal();
    modal.open_command_line("write ", &mut editor);
    let cmdline = modal.cmdline_snapshot().expect("command line");
    assert_eq!((cmdline.prompt, cmdline.text.as_str()), (':', "write "));
}

#[test]
fn the_word_search_matches_whole_words_until_edited() {
    let needle = crate::grep::Needle::new("foo").unwrap().whole_word();
    assert_eq!(needle.find("foobar a_foo foo()"), Some(13));
    assert_eq!(needle.find("éfoo"), None);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "food\nfoo\n").unwrap();
    let index = crate::file_index::FileIndex::scan(dir.path(), false);
    let hits = crate::grep::search(&index, &needle, None).hits;
    assert_eq!(hits.len(), 1);
}

#[test]
fn the_config_list_shows_the_config_folder_and_closing_goes_back() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.toml"), "").unwrap();
    let mut picker = Picker::new(PathBuf::from("/nowhere"), false, picker::Hooks::default());
    picker.open_in("picker.config", dir.path().to_path_buf());
    picker.wait_for_idle();
    assert_eq!(picker.len(), 1);
    picker.close();
    assert_eq!(picker.root(), Path::new("/nowhere"));
}
