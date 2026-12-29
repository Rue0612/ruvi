//! Tests of the options whose text is in a file.

use std::os::unix::fs::symlink;

use super::*;

/// What `config` becomes, with `home` as the home folder and `home/plugin` as
/// a folder that plugins may change.
fn read_in(home: &Path, config: &str) -> Result<Table, String> {
    let mut config = toml::from_str(config).unwrap();
    let writable = home.join("plugin");
    read_files(&mut config, Some(home), &[&writable]).map_err(|err| err.to_string())?;
    Ok(config)
}

fn home() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    std::fs::create_dir(home.join("plugin")).unwrap();
    std::fs::write(home.join("rules.md"), "Olá.\n\"Test\" it.\n").unwrap();
    (dir, home)
}

#[test]
fn an_option_gets_the_text_of_its_file() {
    let (_dir, home) = home();
    let text = Value::from("Olá.\n\"Test\" it.\n");
    let read = read_in(&home, "rules = { file = \"~/rules.md\" }\nsize = 1").unwrap();
    assert_eq!(read["rules"], text);
    assert_eq!(read["size"], Value::from(1));

    let full = format!("rules = {{ file = \"{}/rules.md\" }}", home.display());
    assert_eq!(read_in(&home, &full).unwrap()["rules"], text);

    // The user's own link, such as one to their dotfiles.
    symlink(home.join("rules.md"), home.join("link.md")).unwrap();
    let read = read_in(&home, "rules = { file = \"~/link.md\" }").unwrap();
    assert_eq!(read["rules"], text);
}

/// Why: a plugin's own option can have a key `file` too.
#[test]
fn other_options_stay_as_they_are() {
    let (_dir, home) = home();
    let config = "path = \"~/rules.md\"\nempty = {}\nnumber = { file = 1 }\n\
                  more = { file = \"~/rules.md\", line = 1 }\n\
                  deep = { inner = { file = \"~/rules.md\" } }";
    let same: Table = toml::from_str(config).unwrap();
    assert_eq!(read_in(&home, config).unwrap(), same);
}

#[test]
fn a_file_that_cannot_be_read_is_named_with_its_option() {
    let (_dir, home) = home();
    let most = usize::try_from(MAX_BYTES).unwrap();
    std::fs::write(home.join("longest"), "a".repeat(most)).unwrap();
    std::fs::write(home.join("long"), "a".repeat(most + 1)).unwrap();
    std::fs::write(home.join("bytes"), [0xff]).unwrap();
    symlink(home.join("rules.md"), home.join("plugin/link")).unwrap();
    symlink("loop", home.join("loop")).unwrap();
    assert!(read_in(&home, "rules = { file = \"~/longest\" }").is_ok());

    for (file, says) in [
        ("~/missing", "there is no such file"),
        ("~/long", "larger than 32 KiB"),
        ("~/bytes", "not UTF-8"),
        ("~/plugin", "not a file"),
        ("~/plugin/link", "a link that a plugin can change"),
        ("~/loop", "a link that a plugin can change"),
        ("rules.md", "write a full path"),
        ("", "write a full path"),
    ] {
        let refused = read_in(&home, &format!("rules = {{ file = \"{file}\" }}")).unwrap_err();
        assert!(refused.contains("option `rules`"), "{refused}");
        assert!(refused.contains(says), "{file}: {refused}");
    }
}
