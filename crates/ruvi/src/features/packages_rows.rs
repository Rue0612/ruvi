//! The rows of the `:packages` screen: one for each language, with its syntax
//! and its server, then one for each plugin.

use std::collections::HashSet;
use std::fmt::Write as _;

use ruvi_core::packages::manager::{Kind, Wanted};
use ruvi_core::packages::status::{Entry, State};
use ruvi_core::packages::{Catalog, servers::ServerCatalog};

/// A package, by kind and name.
pub(super) type Key = (Kind, String);

pub(super) fn key(entry: &Entry) -> Key {
    (entry.kind, entry.name.clone())
}

/// One language: the grammars and the servers that serve it. A server of
/// several languages (clangd) puts them all on one row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Language {
    pub(super) languages: Vec<String>,
    pub(super) grammars: Vec<Entry>,
    pub(super) servers: Vec<Entry>,
}

/// One line that can be selected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Row {
    Language(Language),
    Plugin(Entry),
}

/// What decides whether a package is listed at all: only what is installed,
/// what `config.toml` asks for, what failed, and what was just removed.
pub(super) struct Listing<'a> {
    pub(super) wanted: &'a Wanted,
    pub(super) failed: &'a dyn Fn(&Key) -> bool,
    pub(super) removed: &'a HashSet<Key>,
}

impl Listing<'_> {
    fn shows(&self, e: &Entry) -> bool {
        let asked = match e.kind {
            Kind::Grammar => self.wanted.grammars.contains(&e.name),
            Kind::Server => self.wanted.servers.contains(&e.name),
            Kind::Plugin => self.wanted.plugins.iter().any(|p| p.name == e.name),
        };
        let key = key(e);
        asked
            || e.is_installed()
            || matches!(e.state, State::InPath(_))
            || (self.failed)(&key)
            || self.removed.contains(&key)
    }
}

impl Row {
    /// Every package of the row, grammars first.
    pub(super) fn parts(&self) -> Vec<&Entry> {
        match self {
            Self::Language(l) => l.grammars.iter().chain(&l.servers).collect(),
            Self::Plugin(e) => vec![e],
        }
    }

    pub(super) fn title(&self) -> String {
        match self {
            Self::Language(l) => join_names(
                &l.languages
                    .iter()
                    .map(|n| display_name(n))
                    .collect::<Vec<_>>(),
            ),
            Self::Plugin(e) => e.name.clone(),
        }
    }

    pub(super) fn is_shown(&self, listing: &Listing<'_>) -> bool {
        self.parts().into_iter().any(|e| listing.shows(e))
    }

    /// Every word of `query` is in the title, a package name, a kind or a state.
    pub(super) fn matches(&self, failed: &dyn Fn(&Key) -> bool, query: &str) -> bool {
        let mut words = self.title().to_lowercase();
        for e in self.parts() {
            let state = if failed(&key(e)) {
                "failed"
            } else {
                e.status_label()
            };
            let _ = write!(words, " {} {} {state}", e.name.to_lowercase(), e.kind);
        }
        query
            .split_whitespace()
            .all(|token| words.contains(&token.to_lowercase()))
    }
}

/// "C and C++", "A, B and C".
pub(super) fn join_names(names: &[String]) -> String {
    match names.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// How a language is written for people.
fn display_name(language: &str) -> String {
    let known = match language {
        "cpp" => "C++",
        "css" => "CSS",
        "html" => "HTML",
        "json" => "JSON",
        "toml" => "TOML",
        "yaml" => "YAML",
        "javascript" => "JavaScript",
        "luadoc" => "LuaDoc",
        "markdown_inline" => "Markdown inline",
        // A server of no known language stands for itself.
        name if name.contains('_') => return name.to_owned(),
        "query" => "Tree-sitter query",
        other => {
            let mut chars = other.chars();
            return chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            });
        }
    };
    known.to_owned()
}

/// The languages a server serves; one the catalog doesn't know stands alone.
fn languages_of(servers: &ServerCatalog, entry: &Entry) -> Vec<String> {
    servers
        .get(&entry.name)
        .map(|s| s.languages.clone())
        .filter(|l| !l.is_empty())
        .unwrap_or_else(|| vec![entry.name.clone()])
}

/// The language whose grammar needs `name`, such as `markdown` for
/// `markdown_inline`.
fn owner_of<'a>(grammars: &Catalog, entries: &'a [Entry], name: &'a str) -> &'a str {
    entries
        .iter()
        .filter(|e| e.kind == Kind::Grammar)
        .find(|e| {
            grammars
                .grammar(&e.name)
                .is_some_and(|g| g.requires.iter().any(|r| r == name))
        })
        .map_or(name, |e| e.name.as_str())
}

/// Puts `server` on the row of its languages, joining rows it links.
fn add_server(rows: &mut Vec<Language>, mut languages: Vec<String>, server: Entry) {
    let mut joined = Language {
        languages: Vec::new(),
        grammars: Vec::new(),
        servers: Vec::new(),
    };
    rows.retain_mut(|row| {
        if !row.languages.iter().any(|l| languages.contains(l)) {
            return true;
        }
        joined.languages.append(&mut row.languages);
        joined.servers.append(&mut row.servers);
        false
    });
    joined.languages.append(&mut languages);
    joined.languages.sort();
    joined.languages.dedup();
    joined.servers.push(server);
    rows.push(joined);
}

/// Groups a snapshot into rows: languages by title, then plugins.
pub(super) fn build(entries: &[Entry], grammars: &Catalog, servers: &ServerCatalog) -> Vec<Row> {
    let mut languages: Vec<Language> = Vec::new();
    for e in entries.iter().filter(|e| e.kind == Kind::Server) {
        add_server(&mut languages, languages_of(servers, e), e.clone());
    }
    for e in entries.iter().filter(|e| e.kind == Kind::Grammar) {
        let language = owner_of(grammars, entries, &e.name);
        let row = languages
            .iter_mut()
            .find(|r| r.languages.iter().any(|l| l == language));
        match row {
            Some(row) => row.grammars.push(e.clone()),
            None => languages.push(Language {
                languages: vec![language.to_owned()],
                grammars: vec![e.clone()],
                servers: Vec::new(),
            }),
        }
    }
    let mut rows: Vec<Row> = languages.into_iter().map(Row::Language).collect();
    rows.sort_by_key(|r| r.title().to_lowercase());
    let plugins = entries.iter().filter(|e| e.kind == Kind::Plugin);
    rows.extend(plugins.cloned().map(Row::Plugin));
    rows
}
