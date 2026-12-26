use std::path::PathBuf;

use super::*;

fn source() -> OpenSource {
    let entry = |id, path: Option<&str>, unsaved| OpenEntry {
        id: BufferId(id),
        path: path.map(PathBuf::from),
        unsaved,
    };
    let entries = vec![
        entry(2, Some("/work/app/src/main.rs"), false),
        entry(1, Some("/etc/hosts"), true),
        entry(3, None, false),
    ];
    let mut source = OpenSource::new(entries, std::path::Path::new("/work/app"), false);
    source.filter("");
    source
}

fn shown(source: &OpenSource, query: &str) -> Vec<String> {
    source
        .rows(0..source.len(), query)
        .iter()
        .map(|row| row.spans.iter().map(|s| s.text.as_ref()).collect())
        .collect()
}

#[test]
fn files_keep_their_order_and_mark_unsaved_changes() {
    assert_eq!(
        shown(&source(), ""),
        ["src/main.rs", "/etc/hosts +", "[No Name]"]
    );
}

#[test]
fn a_query_filters_and_the_keys_act_on_the_match() {
    let mut source = source();
    source.filter("hosts");
    assert_eq!(source.accept(0), Some(HostRequest::GoToFile(BufferId(1))));
    assert_eq!(
        source.close_item(0),
        Some(HostRequest::CloseFile(BufferId(1)))
    );
    source.filter("nothing like this");
    assert_eq!(source.close_item(0), None);
}
