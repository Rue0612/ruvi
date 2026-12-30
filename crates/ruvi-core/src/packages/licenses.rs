//! License texts that go with a grammar package. Publishing a compiled grammar
//! and its queries is redistribution, and their licenses ask for the notice.

use std::io;
use std::path::Path;

/// Directory of the license texts in a package.
pub(super) const LICENSES_DIR: &str = "licenses";
/// How the names of license files start, in lowercase.
const NAMES: [&str; 4] = ["license", "licence", "copying", "notice"];

/// The last part of a repository's address, which names its license files.
fn repository_name(url: &str) -> &str {
    let name = url.trim_end_matches('/').rsplit('/').next().unwrap_or(url);
    name.strip_suffix(".git").unwrap_or(name)
}

/// Copies the license files at the root of `checkout`, a clone of `url`, to
/// `<package>/licenses/<repository>-<file>`. Links are skipped.
pub(super) fn keep(checkout: &Path, url: &str, package: &Path) -> io::Result<()> {
    let dir = package.join(LICENSES_DIR);
    for entry in std::fs::read_dir(checkout)? {
        let entry = entry?;
        let file = entry.file_name();
        let Some(file) = file.to_str() else { continue };
        let lower = file.to_ascii_lowercase();
        if entry.file_type()?.is_file() && NAMES.iter().any(|n| lower.starts_with(n)) {
            std::fs::create_dir_all(&dir)?;
            let name = format!("{}-{file}", repository_name(url));
            std::fs::copy(entry.path(), dir.join(name))?;
        }
    }
    Ok(())
}

/// Whether `package` has a license file of the repository `url`.
pub(super) fn has(package: &Path, url: &str) -> bool {
    let start = format!("{}-", repository_name(url));
    std::fs::read_dir(package.join(LICENSES_DIR)).is_ok_and(|mut files| {
        files.any(|f| f.is_ok_and(|f| f.file_name().to_string_lossy().starts_with(&start)))
    })
}
