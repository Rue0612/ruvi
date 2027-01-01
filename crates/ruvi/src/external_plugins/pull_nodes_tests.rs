//! Tests of the map of a pull request: its groups, and what its boxes say.

use super::*;

fn named(paths: &[&str]) -> Vec<(String, usize)> {
    let groups = folders(paths).into_iter();
    groups.map(|(name, files)| (name, files.len())).collect()
}

#[test]
fn files_are_grouped_by_the_folder_that_tells_them_apart() {
    let groups = named(&["src/a.rs", "tests/b.rs", "docs/c.md", "README.md"]);
    let one = |name: &str| (name.to_owned(), 1);
    assert_eq!(groups, [one(""), one("docs"), one("src"), one("tests")]);

    // One folder says nothing: its parts do.
    let groups = named(&["crates/core/a.rs", "crates/tui/b.rs", "crates/app/c.rs"]);
    assert_eq!(
        groups,
        [one("crates/app"), one("crates/core"), one("crates/tui")]
    );
}

#[test]
fn files_of_one_folder_are_one_group() {
    assert_eq!(named(&["src/a.rs", "src/b.rs"]), [("src".to_owned(), 2)]);
    assert_eq!(named(&["a.rs"]), [(String::new(), 1)]);
    assert_eq!(named(&[]), [] as [(std::string::String, usize); 0]);
}

#[test]
fn a_large_folder_is_split_only_while_the_groups_stay_few() {
    let many: Vec<String> = (0..60).map(|n| format!("src/{n}/f.rs")).collect();
    let paths: Vec<&str> = many.iter().map(String::as_str).collect();
    assert_eq!(named(&paths), [("src".to_owned(), 60)]);
}

/// A name shown on the map can't hide what it is.
#[test]
fn long_and_invisible_names_are_shown_as_they_are() {
    assert_eq!(end_of("src/very/long.rs", 8), "…long.rs");
    assert_eq!(start_of("a subject", 5), "a su…");
    assert!(!end_of("a\u{202e}b", 40).contains('\u{202e}'));
    assert!(!start_of("a\u{200b}b", 40).contains('\u{200b}'));
}
