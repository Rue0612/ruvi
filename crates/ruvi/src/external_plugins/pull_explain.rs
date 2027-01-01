//! The explanations in the text of a pull request (decision 0093): a fenced
//! `ruvi-review` block of JSON that its author's agent wrote. A stranger
//! wrote it, so nothing in it is believed: it has limits, names no code that
//! Ruvi doesn't look up, and its words are cut and shown as they are.

use std::collections::{BTreeMap, BTreeSet};

use ruvi_core::review::DiffSide;
use ruvi_core::visible_text::visible_text;
use serde::Deserialize;

/// The language of the block.
const LANGUAGE: &str = "ruvi-review";
const FENCE: char = '`';
/// The fewest marks that open a block.
const MIN_FENCE: usize = 3;
/// The version of the block that this reads.
const VERSION: u32 = 1;

/// Most steps, places in the code of all of them, and links from one step.
const MAX_STEPS: usize = 64;
const MAX_PLACES: usize = 256;
const MAX_LINKS: usize = 8;
/// Most paths, and groups of steps that are on none.
const MAX_PATHS: usize = 16;
/// Characters of a title, which stays on one line of the map.
const TITLE_CHARS: usize = 40;
const TEXT_CHARS: usize = 400;
/// Characters of the word between two steps, and of a condition.
const WORD_CHARS: usize = 24;
/// The longest name that is looked up in the code.
const NAME_CHARS: usize = 80;
/// Characters of an author's introduction that the first box shows.
const INTRO_CHARS: usize = 140;

const MOVED: &str = "Moved, does the same";
const TESTS: &str = "Tests and help";
/// Steps that the block has and puts nowhere.
const NOWHERE: &str = "On no path";

const BAD_LINES: &str = "a place in the code ends before it starts";

/// What the block says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Explanations {
    pub(super) steps: Vec<Step>,
    /// In reading order. Each step is in one, once.
    pub(super) paths: Vec<Path>,
    /// How many times it names a step that it doesn't have.
    pub(super) lost: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Path {
    pub(super) title: String,
    /// Whether its steps are in the order that the code runs.
    pub(super) has_order: bool,
    /// Indices of [`Explanations::steps`].
    pub(super) steps: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Step {
    pub(super) title: String,
    pub(super) text: String,
    pub(super) places: Vec<Place>,
    /// The main way first.
    pub(super) next: Vec<Link>,
}

/// Where a step is in the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) path: String,
    /// The text its lines count in, and the first and the last one, from 0.
    /// `None` for the whole file.
    pub(super) lines: Option<(DiffSide, usize, usize)>,
}

/// What leads from a step to another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Link {
    pub(super) to: usize,
    /// `calls`, `sends`.
    pub(super) how: String,
    /// A name that the code of both has.
    pub(super) name: String,
    /// When it is taken, for one that is not always.
    pub(super) when: Option<String>,
}

#[derive(Deserialize)]
struct Version {
    version: u32,
}

#[derive(Deserialize)]
struct RawBlock {
    commit: String,
    #[serde(default)]
    paths: Vec<RawPath>,
    #[serde(default)]
    moved: Vec<String>,
    #[serde(default)]
    other: Vec<RawGroup>,
    #[serde(default)]
    tests: Vec<String>,
    steps: Vec<RawStep>,
}

#[derive(Deserialize)]
struct RawPath {
    start: String,
    steps: Vec<String>,
}

#[derive(Deserialize)]
struct RawGroup {
    title: String,
    steps: Vec<String>,
}

#[derive(Deserialize)]
struct RawStep {
    id: String,
    title: String,
    #[serde(default)]
    text: String,
    code: Vec<RawPlace>,
    #[serde(default)]
    next: Vec<RawLink>,
}

#[derive(Deserialize)]
struct RawPlace {
    path: String,
    /// First and last line in the new text, from 1.
    lines: Option<(usize, usize)>,
    /// The same in the text before, for lines that go.
    old: Option<(usize, usize)>,
}

#[derive(Deserialize)]
struct RawLink {
    to: String,
    #[serde(default)]
    how: String,
    #[serde(default)]
    name: String,
    #[serde(rename = "if")]
    when: Option<String>,
}

/// `text` on one line, with its invisible characters as codes, in at most
/// `max` characters.
fn clean(text: &str, max: usize) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let text = words.join(" ");
    let text = visible_text(&text);
    if text.chars().count() <= max {
        return text.into_owned();
    }
    text.chars().take(max - 1).chain(['…']).collect()
}

/// How many marks of a fence `line` starts with, and what follows them.
fn fence(line: &str) -> Option<(usize, &str)> {
    let rest = line.trim_start().trim_start_matches(FENCE);
    let marks = line.trim_start().len() - rest.len();
    (marks >= MIN_FENCE).then_some((marks, rest.trim()))
}

/// The parts of `body`: its lines outside of fenced blocks, and what the
/// blocks of [`LANGUAGE`] hold.
fn split(body: &str) -> (Vec<&str>, Vec<String>) {
    let (mut outside, mut blocks) = (Vec::new(), Vec::new());
    // The marks of the open block, and whether it is one of ours.
    let mut open: Option<(usize, bool)> = None;
    for line in body.lines() {
        match (open, fence(line)) {
            (None, Some((marks, language))) => {
                let is_ours = language == LANGUAGE;
                if is_ours {
                    blocks.push(String::new());
                }
                open = Some((marks, is_ours));
            }
            (None, None) => outside.push(line),
            (Some((marks, _)), Some((closing, ""))) if closing >= marks => open = None,
            (Some((_, is_ours)), _) => {
                if let Some(block) = blocks.last_mut().filter(|_| is_ours) {
                    block.push_str(line);
                    block.push('\n');
                }
            }
        }
    }
    (outside, blocks)
}

/// The block of `body` as JSON. `None` when it has none.
fn block(body: &str) -> Option<Result<RawBlock, String>> {
    let (_, blocks) = split(body);
    let text = blocks.first()?;
    if blocks.len() > 1 {
        return Some(Err("there are two of them".to_owned()));
    }
    // What the reader says can quote the block: only where it stopped.
    let unreadable = |err: &serde_json::Error| format!("line {} is not right", err.line());
    let version = match serde_json::from_str::<Version>(text) {
        Ok(found) => found.version,
        Err(err) => return Some(Err(unreadable(&err))),
    };
    if version != VERSION {
        return Some(Err(format!("they are of version {version}, not {VERSION}")));
    }
    Some(serde_json::from_str(text).map_err(|err| unreadable(&err)))
}

/// The commit that the explanations in `body` say they are about.
pub(crate) fn written_for(body: &str) -> Option<String> {
    Some(block(body)?.ok()?.commit)
}

/// How many steps the explanations in `body` have, if any can be read.
pub(super) fn explained_steps(body: &str) -> Option<usize> {
    let explained = explanations(body)?.ok()?;
    Some(explained.steps.len())
}

/// The explanations in `body`, or why they can't be read. `None` when it has
/// none.
pub(super) fn explanations(body: &str) -> Option<Result<Explanations, String>> {
    Some(block(body)?.and_then(|raw| check(&raw)))
}

fn at_most(count: usize, most: usize, what: &str) -> Result<(), String> {
    if count > most {
        return Err(format!("they have {count} {what}, more than {most}"));
    }
    Ok(())
}

fn check(raw: &RawBlock) -> Result<Explanations, String> {
    at_most(raw.steps.len(), MAX_STEPS, "steps")?;
    let places = raw.steps.iter().map(|step| step.code.len()).sum();
    at_most(places, MAX_PLACES, "places in the code")?;
    let mut ids = BTreeMap::new();
    for (at, step) in raw.steps.iter().enumerate() {
        at_most(step.next.len(), MAX_LINKS, "links from one step")?;
        if ids.insert(step.id.clone(), at).is_some() {
            return Err("two steps have the same id".to_owned());
        }
    }
    let paths = paths(raw, &ids)?;
    let steps = raw.steps.iter().map(|step| {
        Ok(Step {
            title: clean(&step.title, TITLE_CHARS),
            text: clean(&step.text, TEXT_CHARS),
            places: step
                .code
                .iter()
                .map(place)
                .collect::<Option<_>>()
                .ok_or(BAD_LINES)?,
            next: step.next.iter().filter_map(|to| link(to, &ids)).collect(),
        })
    });
    let steps: Vec<Step> = steps.collect::<Result<_, String>>()?;
    if steps.is_empty() {
        return Err("they have no step".to_owned());
    }
    let links = raw.steps.iter().flat_map(|step| &step.next);
    let listed = raw.paths.iter().map(|path| &path.steps);
    let listed = listed.chain(raw.other.iter().map(|other| &other.steps));
    let listed = listed.chain([&raw.moved, &raw.tests]).flatten();
    let named = links.map(|link| &link.to).chain(listed);
    let lost = named.filter(|id| !ids.contains_key(*id)).count();
    Ok(Explanations { steps, paths, lost })
}

/// The paths and the groups, in reading order. A step stays where it comes
/// first, and one that is nowhere gets a group.
fn paths(raw: &RawBlock, ids: &BTreeMap<String, usize>) -> Result<Vec<Path>, String> {
    let group = |title: &str, steps| (title.to_owned(), false, steps);
    let ways = raw.paths.iter().map(|path| {
        let title = clean(&path.start, TITLE_CHARS);
        (title, true, &path.steps)
    });
    let others = raw.other.iter();
    let others = others.map(|other| group(&clean(&other.title, TITLE_CHARS), &other.steps));
    let all = ways
        .chain([group(MOVED, &raw.moved)])
        .chain(others)
        .chain([group(TESTS, &raw.tests)]);
    let mut placed = BTreeSet::new();
    let mut paths = Vec::new();
    for (title, has_order, steps) in all {
        let steps = steps.iter().filter_map(|id| ids.get(id).copied());
        let steps: Vec<usize> = steps.filter(|step| placed.insert(*step)).collect();
        if !steps.is_empty() {
            paths.push(Path {
                title,
                has_order,
                steps,
            });
        }
    }
    let left: Vec<usize> = (0..raw.steps.len())
        .filter(|step| !placed.contains(step))
        .collect();
    if !left.is_empty() {
        paths.push(Path {
            title: NOWHERE.to_owned(),
            has_order: false,
            steps: left,
        });
    }
    at_most(paths.len(), MAX_PATHS, "paths")?;
    Ok(paths)
}

fn place(raw: &RawPlace) -> Option<Place> {
    let from = |side, (first, last): (usize, usize)| {
        let first = first.checked_sub(1)?;
        (first < last).then(|| (side, first, last - 1))
    };
    let lines = match (raw.lines, raw.old) {
        (Some(lines), _) => Some(from(DiffSide::Proposed, lines)?),
        (None, Some(lines)) => Some(from(DiffSide::Base, lines)?),
        (None, None) => None,
    };
    Some(Place {
        path: raw.path.clone(),
        lines,
    })
}

fn link(raw: &RawLink, ids: &BTreeMap<String, usize>) -> Option<Link> {
    let when = raw.when.as_deref().map(|when| clean(when, WORD_CHARS));
    // Ruvi writes the "If" itself.
    let when = when.map(|when| match when.split_once(' ') {
        Some((first, rest)) if first.eq_ignore_ascii_case("if") => rest.to_owned(),
        _ => when,
    });
    // A cut name would be another one.
    let name = raw.name.trim();
    let is_short = name.chars().count() <= NAME_CHARS && !name.contains(char::is_control);
    Some(Link {
        to: *ids.get(&raw.to)?,
        how: clean(&raw.how, WORD_CHARS),
        name: if is_short { name } else { "" }.to_owned(),
        when: when.filter(|when| !when.is_empty()),
    })
}

/// What the author says first in `body`, without headings, marks of HTML,
/// pictures and lines that are all in italics.
pub(super) fn introduction(body: &str) -> Option<String> {
    let (lines, _) = split(body);
    let is_prose = |line: &str| {
        let is_markup = line.starts_with(['<', '#', '!', '|', '>', '-', '*']);
        let is_aside = line.starts_with('_') && line.ends_with('_');
        !is_markup && !is_aside
    };
    let lines = lines.into_iter().map(str::trim);
    let first = lines.skip_while(|line| line.is_empty() || !is_prose(line));
    let first: Vec<&str> = first.take_while(|line| !line.is_empty()).collect();
    let text = clean(&first.join(" "), INTRO_CHARS);
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
#[path = "pull_explain_tests.rs"]
pub(super) mod tests;
