//! The test the cursor is in, and its full name in the program of the tests.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ruvi_core::sandbox::read_inside;

use super::rust_code::{self, FileModule};

/// Most files read to find out in which module one is.
const MAX_FILES: usize = 5000;
/// Longest file read for it.
const MAX_FILE_BYTES: u64 = 1024 * 1024;

/// The test at the cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TestAt {
    /// Its file, by its real path.
    file: PathBuf,
    /// The modules of the file it is in, then its name.
    path: Vec<String>,
}

impl TestAt {
    /// The test that `code`, the text of `file`, has at the 0-based `row`.
    pub(super) fn find(file: PathBuf, code: &str, row: usize) -> Option<Self> {
        if file.extension()? != "rs" {
            return None;
        }
        let mut tests = rust_code::read(code).tests.into_iter();
        let test = tests.find(|test| (test.first..=test.last).contains(&row))?;
        Some(Self {
            file,
            path: test.path,
        })
    }

    pub(super) fn name(&self) -> &str {
        self.path.last().map_or("", String::as_str)
    }

    /// Its full name in the tests of the target whose main file is `source`,
    /// if that target has the file. Only files in the project's folder `root`
    /// are read.
    pub(super) fn name_in(&self, root: &Path, source: &Path) -> Option<String> {
        let mut path = modules_of(root, source, &self.file)?;
        path.extend_from_slice(&self.path);
        Some(path.join("::"))
    }
}

/// A file of a target.
struct Known {
    file: PathBuf,
    /// The modules it is in.
    modules: Vec<String>,
    /// The folder of the files of its modules.
    dir: PathBuf,
}

/// The modules from the main file `source` to `file`, as the compiler finds
/// them. `None` when the target doesn't have it.
fn modules_of(root: &Path, source: &Path, file: &Path) -> Option<Vec<String>> {
    let mut left = vec![Known {
        file: source.to_owned(),
        modules: Vec::new(),
        dir: source.parent()?.to_owned(),
    }];
    let mut read = BTreeSet::new();
    while let Some(known) = left.pop() {
        let Ok(real) = known.file.canonicalize() else {
            continue;
        };
        if real == file {
            return Some(known.modules);
        }
        if read.len() == MAX_FILES || !read.insert(real) {
            continue;
        }
        let Ok(code) = read_inside(root, &known.file, MAX_FILE_BYTES, &|| true) else {
            continue;
        };
        let Ok(code) = String::from_utf8(code) else {
            continue;
        };
        for module in rust_code::read(&code).modules {
            left.extend(find_module(&known, module));
        }
    }
    None
}

/// The file of a module that `parent` names.
fn find_module(parent: &Known, module: FileModule) -> Option<Known> {
    let (name, inside) = module.path.split_last()?;
    let mut dir = parent.dir.clone();
    dir.extend(inside);
    let (file, dir) = if let Some(path) = module.file {
        let from = if inside.is_empty() {
            parent.file.parent()?
        } else {
            &dir
        };
        let file = from.join(path);
        let dir = file.parent()?.to_owned();
        (file, dir)
    } else {
        let own = dir.join(name);
        let file = dir.join(format!("{name}.rs"));
        if file.is_file() {
            (file, own)
        } else {
            (own.join("mod.rs"), own)
        }
    };
    let mut modules = parent.modules.clone();
    modules.extend(module.path);
    file.is_file().then_some(Known { file, modules, dir })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST: &str = "#[test]\nfn works() {\n    one();\n}\n";

    #[test]
    fn a_test_has_the_name_of_its_modules() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for (path, code) in [
            (
                "lib.rs",
                "mod a;\nmod b;\nmod gone;\n#[path = \"else/where.rs\"]\nmod c;\n",
            ),
            ("a.rs", "mod inner { mod deep; }\nmod a;"),
            ("a/a.rs", TEST),
            ("a/inner/deep.rs", TEST),
            ("b/mod.rs", "mod d;"),
            ("b/d.rs", TEST),
            ("else/where.rs", "mod near;"),
            ("else/near.rs", TEST),
            ("unused.rs", TEST),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, code).unwrap();
        }
        let name = |file: &str| {
            let test = TestAt::find(root.join(file), TEST, 2).unwrap();
            assert_eq!(test.name(), "works");
            test.name_in(&root, &root.join("lib.rs"))
        };
        assert_eq!(name("a/a.rs").as_deref(), Some("a::a::works"));
        let deep = name("a/inner/deep.rs");
        assert_eq!(deep.as_deref(), Some("a::inner::deep::works"));
        assert_eq!(name("b/d.rs").as_deref(), Some("b::d::works"));
        assert_eq!(name("else/near.rs").as_deref(), Some("c::near::works"));
        assert_eq!(name("lib.rs").as_deref(), Some("works"));
        assert_eq!(name("unused.rs"), None);
    }

    #[test]
    fn files_outside_the_project_and_huge_ones_are_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().canonicalize().unwrap();
        let root = top.join("project");
        std::fs::create_dir(&root).unwrap();
        let huge = " ".repeat(usize::try_from(MAX_FILE_BYTES).unwrap());
        for (path, code) in [
            ("outside.rs", "#[path = \"project/a.rs\"]\nmod a;"),
            ("project/a.rs", TEST),
            ("project/b.rs", TEST),
            (
                "project/huge.rs",
                &format!("#[path = \"b.rs\"]\nmod b;{huge}"),
            ),
            (
                "project/lib.rs",
                "#[path = \"../outside.rs\"]\nmod outside;\nmod huge;",
            ),
        ] {
            std::fs::write(top.join(path), code).unwrap();
        }
        for file in ["a.rs", "b.rs"] {
            let test = TestAt::find(root.join(file), TEST, 2).unwrap();
            assert_eq!(test.name_in(&root, &root.join("lib.rs")), None, "{file}");
        }
    }

    #[test]
    fn there_is_a_test_only_inside_of_one() {
        let code = format!("fn one() {{}}\n{TEST}\n");
        let at = |row| TestAt::find("a.rs".into(), &code, row).is_some();
        assert_eq!([0, 1, 2, 4, 5].map(at), [false, true, true, true, false]);
        assert_eq!(TestAt::find("a.md".into(), TEST, 2), None);
    }
}
