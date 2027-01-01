//! Batched staging plumbing for [`Scratch`]: chunked `cat-file --batch`,
//! `hash-object --stdin-paths`, and `update-index --index-info`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::super::Change;
use super::super::join::{Outcome, join};
use super::{Entry, FILE_MODES, MAX_BYTES, NEW_FILE, Scratch, explain};

/// Zero object ID used by `git update-index --index-info` with mode `0` to
/// delete an entry from the index.
const ZERO_OBJECT: &str = "0000000000000000000000000000000000000000";
/// Per-object header and newline margin for `git cat-file --batch` output.
const BATCH_HEADER_MARGIN: u64 = 128;
/// Fixed extra margin for `git cat-file --batch` output.
const BATCH_BASE_MARGIN: u64 = 1024;

/// A staged index update waiting for object hashing.
enum Pending<'a> {
    Delete(&'a str),
    Hash {
        path: &'a str,
        mode: &'a str,
        index: usize,
    },
}

impl Scratch {
    /// Joins all `changes` into their base entries `there`, hashes new and
    /// modified payloads in one `hash-object` call, and updates the index in
    /// one `update-index --index-info` call. Returns the paths that were
    /// joined with other code, in the order of `changes`.
    pub(in crate::pull_request) fn add_all(
        &self,
        there: &BTreeMap<String, Entry>,
        paths: &[&str],
        changes: &[Change],
    ) -> Result<Vec<String>, String> {
        if changes.is_empty() {
            return Ok(Vec::new());
        }
        let blobs = self.read_base_blobs(there, paths)?;
        let mut joined = Vec::new();
        let mut to_hash = Vec::new();
        let mut pending = Vec::new();
        for (change, &path) in changes.iter().zip(paths) {
            let text = match there.get(path) {
                Some(entry) => {
                    let raw = blobs
                        .get(&entry.object)
                        .ok_or_else(|| format!("{path} can't be read there"))?;
                    let text = std::str::from_utf8(raw)
                        .map_err(|_| format!("{path} is not text there"))?;
                    Some(text)
                }
                None => None,
            };
            let mode = there.get(path).map_or(NEW_FILE, |entry| &entry.mode);
            let outcome = join(text, change, |a, b, c| self.merge(a, b, c))
                .map_err(|why| format!("{path} {why}"))?;
            match outcome {
                Outcome::Same => {}
                Outcome::Delete => pending.push(Pending::Delete(path)),
                Outcome::Text(text) => {
                    let index = to_hash.len();
                    to_hash.push(text);
                    pending.push(Pending::Hash { path, mode, index });
                }
                Outcome::Joined(text) => {
                    joined.push(path.to_owned());
                    let index = to_hash.len();
                    to_hash.push(text);
                    pending.push(Pending::Hash { path, mode, index });
                }
            }
        }
        let hashed = self.hash_texts(&to_hash)?;
        let updates: Vec<_> = pending
            .iter()
            .map(|item| match *item {
                Pending::Delete(path) => (path, None),
                Pending::Hash { path, mode, index } => (path, Some((mode, hashed[index].as_str()))),
            })
            .collect();
        self.put_all(&updates)?;
        Ok(joined)
    }

    #[cfg(test)]
    pub(in crate::pull_request) fn add(
        &self,
        there: Option<&Entry>,
        path: &str,
        change: &Change,
    ) -> Result<bool, String> {
        let mut map = BTreeMap::new();
        if let Some(entry) = there {
            map.insert(
                path.to_owned(),
                Entry {
                    mode: entry.mode.clone(),
                    kind: entry.kind.clone(),
                    object: entry.object.clone(),
                },
            );
        }
        let joined = self.add_all(&map, &[path], std::slice::from_ref(change))?;
        Ok(!joined.is_empty())
    }

    /// Reads all base file blobs referenced by `paths` in `there`, validating
    /// file kinds, modes, and the per-file [`MAX_BYTES`] ceiling, and chunking
    /// `git cat-file --batch` requests to keep subprocess output bounded.
    fn read_base_blobs(
        &self,
        there: &BTreeMap<String, Entry>,
        paths: &[&str],
    ) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let mut unique = Vec::new();
        let mut seen = BTreeSet::new();
        for &path in paths {
            if let Some(entry) = there.get(path)
                && entry.kind == "blob"
                && FILE_MODES.contains(&&*entry.mode)
                && seen.insert(entry.object.as_str())
            {
                unique.push(entry.object.as_str());
            }
        }
        let sizes = self.blob_sizes(&unique)?;
        for &path in paths {
            if let Some(entry) = there.get(path) {
                if entry.kind != "blob" || !FILE_MODES.contains(&&*entry.mode) {
                    return Err(format!("{path} is not a file there"));
                }
                let size = sizes
                    .get(&entry.object)
                    .copied()
                    .ok_or_else(|| format!("{path} can't be read there"))?;
                if size > MAX_BYTES {
                    return Err(format!("{path} is too large"));
                }
            }
        }
        self.read_blobs_chunked(&unique, &sizes)
    }

    /// Queries the byte size of each blob object in `objects` in one
    /// `git cat-file --batch-check` call.
    fn blob_sizes(&self, objects: &[&str]) -> Result<BTreeMap<String, u64>, String> {
        if objects.is_empty() {
            return Ok(BTreeMap::new());
        }
        let input = format!("{}\n", objects.join("\n")).into_bytes();
        let command = self.git(&["cat-file", "--batch-check=%(objectname) %(objectsize)"]);
        let (status, said, errors) = self.output_with_input(command, input, MAX_BYTES)?;
        if status != Some(0) {
            return Err(explain(&errors));
        }
        let said = String::from_utf8_lossy(&said);
        let mut sizes = BTreeMap::new();
        for line in said.lines() {
            let Some((object, size)) = line.split_once(' ') else {
                continue;
            };
            if let Ok(size) = size.parse::<u64>() {
                sizes.insert(object.to_owned(), size);
            }
        }
        Ok(sizes)
    }

    /// Reads `objects` via chunked `git cat-file --batch` calls so no single
    /// subprocess output exceeds [`MAX_BYTES`] plus framing overhead.
    fn read_blobs_chunked(
        &self,
        objects: &[&str],
        sizes: &BTreeMap<String, u64>,
    ) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let mut blobs = BTreeMap::new();
        for (chunk, chunk_bytes) in pack_chunks(objects, sizes, MAX_BYTES) {
            let input = format!("{}\n", chunk.join("\n")).into_bytes();
            let command = self.git(&["cat-file", "--batch=%(objectname) %(objectsize)"]);
            let most = chunk_bytes
                .saturating_add((chunk.len() as u64).saturating_mul(BATCH_HEADER_MARGIN))
                .saturating_add(BATCH_BASE_MARGIN);
            let (status, said, errors) = self.output_with_input(command, input, most)?;
            if status != Some(0) {
                return Err(explain(&errors));
            }
            parse_batch_blobs(&said, &mut blobs)?;
        }
        Ok(blobs)
    }

    /// Writes `texts` to unique files in the scratch directory and hashes them
    /// in one `git hash-object -w --no-filters --stdin-paths` call.
    fn hash_texts(&self, texts: &[String]) -> Result<Vec<String>, String> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let mut stdin_paths = String::new();
        for (index, text) in texts.iter().enumerate() {
            let name = format!("blob-{index}");
            self.write(&name, text)?;
            let _ = writeln!(stdin_paths, "{name}");
        }
        let command = self.git(&["hash-object", "-w", "--no-filters", "--stdin-paths"]);
        let (status, said, errors) =
            self.output_with_input(command, stdin_paths.into_bytes(), MAX_BYTES)?;
        if status != Some(0) {
            return Err(explain(&errors));
        }
        let said = String::from_utf8(said).map_err(|_| "is not text".to_owned())?;
        let objects: Vec<String> = said.lines().map(str::to_owned).collect();
        if objects.len() != texts.len() {
            return Err("git hash-object returned an unexpected count".to_owned());
        }
        Ok(objects)
    }

    /// Applies all index updates in one `git update-index --index-info` call.
    /// `None` deletes the entry at `path`; `Some((mode, object))` adds or
    /// replaces it.
    pub(in crate::pull_request) fn put_all(
        &self,
        updates: &[(&str, Option<(&str, &str)>)],
    ) -> Result<(), String> {
        if updates.is_empty() {
            return Ok(());
        }
        let mut input = String::new();
        for &(path, file) in updates {
            let quoted = quote_index_path(path);
            match file {
                Some((mode, object)) => {
                    let _ = writeln!(input, "{mode} {object}\t{quoted}");
                }
                None => {
                    let _ = writeln!(input, "0 {ZERO_OBJECT}\t{quoted}");
                }
            }
        }
        let command = self.git(&["update-index", "--index-info"]);
        let (status, _, errors) = self.output_with_input(command, input.into_bytes(), MAX_BYTES)?;
        if status != Some(0) {
            return Err(explain(&errors));
        }
        Ok(())
    }
}

/// Packs `objects` into chunks whose total blob bytes each stay within `cap`.
pub(in crate::pull_request) fn pack_chunks<'a>(
    objects: &[&'a str],
    sizes: &BTreeMap<String, u64>,
    cap: u64,
) -> Vec<(Vec<&'a str>, u64)> {
    let mut chunks = Vec::new();
    let mut current = Vec::new();
    let mut current_bytes = 0u64;
    for &object in objects {
        let size = sizes.get(object).copied().unwrap_or(0);
        if !current.is_empty() && current_bytes.saturating_add(size) > cap {
            chunks.push((std::mem::take(&mut current), current_bytes));
            current_bytes = 0;
        }
        current.push(object);
        current_bytes = current_bytes.saturating_add(size);
    }
    if !current.is_empty() {
        chunks.push((current, current_bytes));
    }
    chunks
}

/// Parses `git cat-file --batch=%(objectname) %(objectsize)` output into `out`.
fn parse_batch_blobs(said: &[u8], out: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    let mut left = said;
    while let Some(end) = left.iter().position(|&byte| byte == b'\n') {
        let head = String::from_utf8_lossy(&left[..end]).into_owned();
        left = &left[end + 1..];
        let Some((object, size)) = head.split_once(' ') else {
            return Err("Git ended early".to_owned());
        };
        let Ok(size) = size.parse::<usize>() else {
            return Err("can't be read there".to_owned());
        };
        let text = left.get(..size).ok_or("Git ended early")?;
        out.insert(object.to_owned(), text.to_vec());
        left = left.get(size + 1..).unwrap_or_default();
    }
    Ok(())
}

/// Formats `path` for `git update-index --index-info`, applying Git C-quoting
/// when it contains control characters, non-ASCII bytes, quotes, or backslashes.
pub(in crate::pull_request) fn quote_index_path(path: &str) -> String {
    let needs_quote = path
        .bytes()
        .any(|byte| !(0x20..0x7f).contains(&byte) || byte == b'"' || byte == b'\\');
    if !needs_quote {
        return path.to_owned();
    }
    let mut out = String::with_capacity(path.len() + 2);
    out.push('"');
    for byte in path.bytes() {
        match byte {
            b'\\' => out.push_str("\\\\"),
            b'"' => out.push_str("\\\""),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            0x20..=0x7e => out.push(char::from(byte)),
            _ => {
                let _ = write!(out, "\\{byte:03o}");
            }
        }
    }
    out.push('"');
    out
}
