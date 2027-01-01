//! `~` at the start of a file's name.

/// What `name` stands for when it is `~` or starts with `~/`. `None` for any
/// other name, and when the home folder is unknown or its name isn't text.
pub(crate) fn in_home(name: &str) -> Option<String> {
    let rest = name.strip_prefix('~')?;
    if !rest.is_empty() && !rest.starts_with('/') {
        return None;
    }
    let home = std::env::var("HOME").ok().filter(|home| !home.is_empty())?;
    Some(format!("{}{rest}", home.trim_end_matches('/')))
}

/// The file that the argument `name` of a command stands for.
pub(super) fn file_name(name: &str) -> String {
    in_home(name).unwrap_or_else(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use crate::ExCommand;

    #[test]
    fn every_command_that_takes_a_file_knows_the_home_folder() {
        let Ok(home) = std::env::var("HOME") else {
            return;
        };
        for command in [
            "w",
            "w!",
            "e",
            "e!",
            "sp",
            "vs",
            "tabnew",
            "diffsplit",
            "sav",
            "sav!",
            "r",
            "0r",
            "confirm e",
        ] {
            for (name, full) in [("~/a b.txt", "/a b.txt"), ("~", "")] {
                let short = ExCommand::parse(&format!("{command} {name}")).unwrap();
                let long = ExCommand::parse(&format!("{command} {home}{full}")).unwrap();
                assert_eq!(short, long, ":{command} {name}");
            }
            // A name like any other.
            for name in ["~a", "a~", "a/~/b", "./~"] {
                let parsed = ExCommand::parse(&format!("{command} {name}")).unwrap();
                assert!(
                    format!("{parsed:?}").contains(&format!("{name:?}")),
                    "{parsed:?}"
                );
            }
        }
    }
}
