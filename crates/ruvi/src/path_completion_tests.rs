//! Which text is a path, and what its folder lists.

use std::fs;

use super::*;

/// The folder and the name typed in `line`, with `/base` as the file's folder,
/// or nothing.
fn typed(line: &str) -> (String, String) {
    let env = |name: &str| match name {
        "HOME" => Some(OsString::from("/home/rue")),
        "EMPTY" => Some(OsString::new()),
        _ => None,
    };
    typed_path(line, Path::new("/base"), &env)
        .map(|found| (found.folder.display().to_string(), found.name))
        .unwrap_or_default()
}

fn is(folder: &str, name: &str) -> (String, String) {
    (folder.to_owned(), name.to_owned())
}

#[test]
fn a_path_starts_at_a_quote_or_a_blank() {
    assert_eq!(typed("see ./src/ma"), is("/base/./src/", "ma"));
    assert_eq!(typed("(../"), is("/base/../", ""));
    assert_eq!(typed("cat ~/no"), is("/home/rue/", "no"));
    assert_eq!(typed("cat $HOME/a/b"), is("/home/rue/a/", "b"));
    assert_eq!(typed("cat /etc/ho"), is("/etc/", "ho"));
    assert_eq!(typed("cat /"), is("/", ""));
    assert_eq!(typed("include_str!(\"img/a b/c"), is("/base/img/a b/", "c"));
    assert_eq!(typed("open('a', '/"), is("/", ""));
    assert_eq!(typed("I don't know ./a"), is("/base/./", "a"));
}

#[test]
fn a_slash_that_is_no_path_lists_nothing() {
    for line in [
        "and/or",
        "/",
        "  /",
        "// comment",
        "https://site/",
        "</",
        "10 /",
        "f(x) /",
        "$NOPE/a",
        "$EMPTY/a",
        "word",
        "",
    ] {
        assert_eq!(typed(line), is("", ""), "{line:?}");
    }
}

#[test]
fn a_folder_lists_its_folders_first_and_hides_what_is_hidden() {
    let dir = tempfile::tempdir().unwrap();
    for folder in ["zoo", ".git"] {
        fs::create_dir(dir.path().join(folder)).unwrap();
    }
    for file in ["b.rs", "A.md", ".env", "line\nbreak"] {
        fs::write(dir.path().join(file), "").unwrap();
    }
    std::os::unix::fs::symlink("zoo", dir.path().join("link")).unwrap();
    std::os::unix::fs::symlink("gone", dir.path().join("broken")).unwrap();
    let names = |hidden| -> Vec<String> {
        let found = list(dir.path(), hidden, &|| true).unwrap();
        let shown = found.into_iter().map(|entry| {
            let slash = if entry.is_folder { "/" } else { "" };
            format!("{}{slash}", entry.name)
        });
        shown.collect()
    };
    assert_eq!(names(false), ["link/", "zoo/", "A.md", "b.rs", "broken"]);
    assert_eq!(names(true)[..2], [".git/", "link/"]);
    assert_eq!(
        list(&dir.path().join("none"), false, &|| true),
        Some(vec![])
    );
    assert_eq!(list(dir.path(), false, &|| false), None);
}
