//! Regression tests and benchmarks for batched Git plumbing in pull request sends.

use std::collections::BTreeMap;

use super::git::stage::{pack_chunks, quote_index_path};
use super::project::{check_ignored, ignore_lists};
use super::*;

#[test]
fn hidden_ignores_uses_one_pass_when_none_and_rejects_when_some() {
    let world = World::new();
    let list = world.path("hidden-list");
    fs::write(&list, "secret.txt\n").unwrap();
    let theirs = world.path("project-excludes");
    fs::write(&theirs, "").unwrap();
    world.git("project", &["config", "core.excludesFile", &theirs]);

    let root = world.dir.path().join("project");
    let end = Instant::now() + READ_LIMIT;

    let without_hidden = Settings::default();
    assert_eq!(ignore_lists(&without_hidden), vec![None]);
    assert_eq!(
        check_ignored(&root, &["a.txt", "secret.txt"], &without_hidden, end),
        Ok(None)
    );

    let with_hidden = Settings {
        hidden_ignores: Some(list),
        ..Settings::default()
    };
    assert_eq!(ignore_lists(&with_hidden).len(), 2);
    assert_eq!(
        check_ignored(&root, &["a.txt", "secret.txt"], &with_hidden, end),
        Ok(Some("secret.txt".to_owned()))
    );
}

#[test]
fn index_quoting_and_special_paths_work_end_to_end() {
    assert_eq!(quote_index_path("plain/path.txt"), "plain/path.txt");
    assert_eq!(
        quote_index_path("dir with spaces/a.txt"),
        "dir with spaces/a.txt"
    );
    assert_eq!(
        quote_index_path("a\"b\\c\td.txt"),
        "\"a\\\"b\\\\c\\td.txt\""
    );
    assert_eq!(quote_index_path("caf\u{00e9}.txt"), "\"caf\\303\\251.txt\"");

    let world = World::new();
    let to = world.to();
    let changes = [
        world.change("dir with spaces/caf\u{00e9}.txt", "", Some("coffee\n")),
        world.change("quoted/file\"name.txt", "", Some("quoted\n")),
    ];
    let sent = to.send("Special paths", &changes, None).unwrap();
    assert_eq!(
        world.on(&sent.branch, "dir with spaces/caf\u{00e9}.txt"),
        "coffee\n"
    );
    assert_eq!(world.on(&sent.branch, "quoted/file\"name.txt"), "quoted\n");
}

#[test]
fn batch_chunking_respects_cap_without_splitting_single_blobs() {
    let sizes = BTreeMap::from([
        ("a".to_owned(), 6),
        ("b".to_owned(), 4),
        ("c".to_owned(), 5),
        ("d".to_owned(), 10),
    ]);
    let chunks = pack_chunks(&["a", "b", "c", "d"], &sizes, 10);
    assert_eq!(
        chunks,
        vec![(vec!["a", "b"], 10), (vec!["c"], 5), (vec!["d"], 10),]
    );
}

fn bench_n(n: usize) {
    let world = World::new();
    for i in 0..n {
        world.write(
            &format!("f_{i:03}.txt"),
            &format!("line 1 of {i}\nline 2\n"),
        );
    }
    world.git("project", &["add", "."]);
    world.commit_and_push("seed");
    let to = world.to();
    let changes: Vec<_> = (0..n)
        .map(|i| {
            world.change(
                &format!("f_{i:03}.txt"),
                &format!("line 1 of {i}\nline 2\n"),
                Some(&format!("line 1 of {i}\nline 2 edited\n")),
            )
        })
        .collect();

    let stage_start = Instant::now();
    let (settings, paths) = to.read_project(&changes).unwrap();
    let path_refs: Vec<_> = paths.iter().map(String::as_str).collect();
    let read_ms = stage_start.elapsed().as_secs_f64() * 1000.0;

    let deadline = Instant::now() + SEND_LIMIT;
    let scratch = Scratch::new(&to.address, &settings, false, deadline).unwrap();
    let newest = scratch.fetch(&format!("refs/heads/{}", to.base)).unwrap();
    scratch.start_from(&newest).unwrap();
    let there = scratch.entries(&newest, &path_refs).unwrap();
    let add_start = Instant::now();
    scratch.add_all(&there, &path_refs, &changes).unwrap();
    let add_ms = add_start.elapsed().as_secs_f64() * 1000.0;

    let send_start = Instant::now();
    let sent = to.send("Bench", &changes, None).unwrap();
    let send_ms = send_start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(sent.branch, "ruvi/bench");
    eprintln!(
        "BENCH files={n} read_project_ms={read_ms:.2} add_all_ms={add_ms:.2} local_stage_ms={:.2} total_send_ms={send_ms:.2}",
        read_ms + add_ms
    );
}

#[test]
#[ignore = "manual benchmark for before/after comparison"]
fn bench_send_multi_file() {
    let counts: Vec<usize> = std::env::var("BENCH_FILES")
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or_else(|| vec![10, 50, 100], |n| vec![n]);
    for n in counts {
        bench_n(n);
    }
}
