use std::path::PathBuf;

use super::*;
use crate::plugin::HostRequest;

fn source() -> RecentSource {
    let files = ["/work/app/src/main.rs", "/etc/hosts", "/work/app/README.md"];
    let mut source = RecentSource::new(
        files.iter().map(PathBuf::from).collect(),
        std::path::Path::new("/work/app"),
        false,
    );
    source.filter("");
    source
}

fn shown(source: &RecentSource, query: &str) -> Vec<String> {
    source
        .rows(0..source.len(), query)
        .iter()
        .map(|row| row.spans.iter().map(|s| s.text.as_ref()).collect())
        .collect()
}

#[test]
fn files_keep_their_order_and_read_from_the_root() {
    let source = source();
    assert_eq!(
        shown(&source, ""),
        ["src/main.rs", "/etc/hosts", "README.md"]
    );
}

#[test]
fn a_query_filters_and_enter_opens_the_full_path() {
    let mut source = source();
    source.filter("main");
    assert_eq!(shown(&source, "main"), ["src/main.rs"]);
    assert_eq!(
        source.accept(0),
        Some(HostRequest::OpenFile(PathBuf::from(
            "/work/app/src/main.rs"
        )))
    );
}
