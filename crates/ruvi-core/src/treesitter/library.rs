//! The compiled parser of a grammar package: building it from `src/`, opening
//! it, and dropping the source once it is built.

use std::env::consts::DLL_EXTENSION;
use std::fs;
use std::io;
use std::path::Path;

use tree_sitter_loader::{CompileConfig, Loader};

/// Where the source of a package goes while it is deleted.
const DROPPED_DIR: &str = ".src-dropped";

/// Opens the parser `symbol` of the package `name` in `package_dir`.
///
/// A package that still has its C source is compiled when the cached library
/// is missing or older than the source. One whose source was dropped by
/// [`drop_source`] only opens the library.
pub(super) fn open_parser(
    package_dir: &Path,
    symbol: &str,
    name: &str,
) -> Result<tree_sitter::Language, String> {
    let src = package_dir.join("src");
    let lib = package_dir.join("lib");
    let library = lib.join(symbol).with_extension(DLL_EXTENSION);
    if src.join("parser.c").is_file() {
        let loader = Loader::with_parser_lib_path(lib);
        let mut config = CompileConfig::new(&src, None, None);
        symbol.clone_into(&mut config.name);
        match loader.load_language_at_path_with_name(config) {
            Ok(language) => return Ok(language),
            // The package sync, or another Ruvi, dropped the source while the
            // loader was reading it. The library stays.
            Err(_) if !src.exists() && library.is_file() => {}
            Err(e) => return Err(format!("{e:#}")),
        }
    }
    Loader::load_language(&library, &format!("tree_sitter_{symbol}"))
        .map_err(|e| format!("{e} (reinstall it with `ruvi --install-grammar {name}`)"))
}

/// Removes the C source of a package whose parser is already compiled. The
/// generated `parser.c` is most of a package's size, and only a rebuild reads
/// it. A package without a compiled library keeps its source.
///
/// The source goes away in one step, so [`open_parser`] never sees half of it.
///
/// # Errors
/// Fails when the source exists and cannot be removed.
pub fn drop_source(package_dir: &Path) -> io::Result<()> {
    let is_library = |path: &Path| path.extension().is_some_and(|x| x == DLL_EXTENSION);
    let built = fs::read_dir(package_dir.join("lib"))
        .is_ok_and(|mut files| files.any(|f| f.is_ok_and(|f| is_library(&f.path()))));
    if !built {
        return Ok(());
    }
    let (src, dropped) = (package_dir.join("src"), package_dir.join(DROPPED_DIR));
    // Also what an interrupted run left behind.
    let delete_dropped = || match fs::remove_dir_all(&dropped) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    };
    delete_dropped()?;
    if src.is_dir() {
        fs::rename(&src, &dropped)?;
        delete_dropped()?;
    }
    Ok(())
}
