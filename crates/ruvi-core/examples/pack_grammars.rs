//! Compiles every grammar of Ruvi's catalog for this platform and packs each
//! one for `ruvi-grammars` (decision 0083).
//!
//! Run it through `scripts/pack-grammars.sh`, which makes the compiler give
//! the same bytes every time.
//!
//! Writes `<out>/<grammar>-<platform>.tar.gz` and `<out>/prebuilt.toml`, the
//! list with their hashes that Ruvi keeps in `src/packages/`. `<url>` is where
//! the archives will be published.

use std::error::Error;
use std::path::Path;

use ruvi_core::packages::lock::{LockedGrammar, Lockfile};
use ruvi_core::packages::servers::{current_platform, sha256_file};
use ruvi_core::packages::{Catalog, install_grammar_pinned, prebuilt};
use ruvi_core::treesitter::{GrammarDownload, read_manifest};

const HEADER: &str = "\
# The compiled packages of the grammars in `catalog.toml`, in the format of
# `packages.lock` (decision 0083).
#
# Written by the `pack_grammars` example of `ruvi-core`; never edit it by hand.
# A grammar whose commit isn't here is compiled on the user's machine.
";

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, url] = args.as_slice() else {
        return Err("usage: pack_grammars <out> <url>".into());
    };
    let out = Path::new(out);
    std::fs::create_dir_all(out)?;
    let catalog = Catalog::builtin().with_prebuilt(Vec::new());
    let packages = tempfile::tempdir()?;
    let platform = current_platform();
    let mut list = Lockfile::default();
    for name in catalog.grammar_names() {
        let package = packages.path().join(name);
        // Already there when another grammar needed it.
        if !package.exists() {
            install_grammar_pinned(&catalog, packages.path(), name, None)?;
        }
        let file = format!("{name}-{platform}.tar.gz");
        let manifest = read_manifest(&package)?;
        let mut repositories: Vec<&str> = manifest.url.as_deref().into_iter().collect();
        if manifest.queries_rev.is_some() {
            repositories.extend(catalog.query_source().map(|q| q.git.url.as_str()));
        }
        prebuilt::pack(&package, &repositories, &out.join(&file))?;
        let sha256 = sha256_file(&out.join(&file))?;
        let url = format!("{url}/{file}");
        list.grammars.push(LockedGrammar {
            name: name.to_owned(),
            url: manifest.url.ok_or("no repository recorded")?,
            rev: manifest.rev.ok_or("no commit recorded")?,
            queries_rev: manifest.queries_rev,
            download: [(platform.clone(), GrammarDownload { url, sha256 })].into(),
        });
    }
    let text = format!("{HEADER}\n{}", toml::to_string(&list)?);
    std::fs::write(out.join("prebuilt.toml"), text)?;
    Ok(())
}
