//! The map of an explained pull request (decision 0093): its paths, their
//! steps with what leads from one to the next, and the note over the code of
//! each. What the author says and what Ruvi checked are always apart.

use std::collections::BTreeSet;

use ruvi_core::flow::map::text_width;
use ruvi_core::flow::{
    FlowJoint, FlowLines, FlowNodeKind, FlowNodeState, FlowPath, FlowPaths, FlowSpan, FlowStep,
    FlowStyle, FlowTarget, HOST_NODE_PREFIX,
};
use ruvi_core::review::ReviewSession;
use ruvi_core::visible_text::visible_text;

use super::pull_nodes::{RISKS, change_tag, end_of, span};
use super::pull_note::{From, in_body};
use super::pull_read::{FileFacts, PullReading};
use super::pull_steps::{Explained, Link, Part, PathOfSteps, Step};

/// What comes before anything the author wrote, and before what Ruvi found.
pub(super) const THEY_SAY: &str = "In the author's words:";
pub(super) const CHECKED: &str = "Checked by Ruvi:";

/// Group of what no step is about. Ruvi makes it.
const LEFT: &str = "Not explained";
/// After the name of a base that is not the default branch.
const NOT_USUAL: &str = ", not the default branch";
const LEFT_BODY: &str = "Nobody explained these changes.";
/// Columns that the path of a file takes at most, as a title.
const FILE_COLS: usize = 40;
/// Columns that the words on a line between two steps take at most.
pub(super) const LINE_COLS: usize = 56;
/// Links of one step that the note over its code names, each way.
const SHOWN_LINKS: usize = 4;

pub(super) fn counted(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// The titles of the paths, each once: they are how the map tells paths
/// apart, and none can pass for a group of Ruvi's.
fn labels(explained: &Explained) -> Vec<String> {
    let mut taken = BTreeSet::from([LEFT.to_owned()]);
    let labels = explained.paths.iter().map(|path| {
        let title = if path.title.is_empty() {
            "…"
        } else {
            &path.title
        };
        let mut label = title.to_owned();
        let mut count = 1;
        while !taken.insert(label.clone()) {
            count += 1;
            label = format!("{title} ({count})");
        }
        label
    });
    labels.collect()
}

fn node_id(step: usize, part: usize) -> String {
    format!("{HOST_NODE_PREFIX}step {step}.{part}")
}

fn left_id(file: usize) -> String {
    format!("{HOST_NODE_PREFIX}{file}")
}

/// `2 What to ask about`.
pub(super) fn name(step: &Step) -> String {
    format!("{} {}", step.number, step.title)
}

/// Its title on the map, with all the titles under each other.
fn row_title(step: &Step) -> String {
    format!("{:<2} {}", step.number, step.title)
}

/// How `link` leads to its step: `calls sync`.
fn way(link: &Link) -> String {
    let name = visible_text(&link.name);
    let words = [link.how.as_str(), &name];
    let words = words.into_iter().filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

/// The nodes of the steps and of what they leave out, in reading order, and
/// the paths that they are on.
pub(super) fn path_nodes(
    explained: &Explained,
    session: &ReviewSession,
    reading: &PullReading,
) -> (Vec<FlowNodeState>, FlowPaths) {
    let labels = labels(explained);
    let map = Map {
        explained,
        session,
        reading,
        labels: &labels,
    };
    let mut nodes = Vec::new();
    let mut paths = Vec::new();
    for (path, label) in explained.paths.iter().zip(&labels) {
        for step in path.steps.clone() {
            let parts = 0..explained.steps[step].parts.len();
            nodes.extend(parts.map(|part| map.node((step, part), label)));
        }
        paths.push(map.path(path, label));
    }
    if !explained.left.is_empty() {
        nodes.extend(map.left_nodes());
        paths.push(map.left_path());
    }
    let over = over(reading);
    (nodes, FlowPaths { paths, over })
}

pub(super) struct Map<'a> {
    pub(super) explained: &'a Explained,
    session: &'a ReviewSession,
    reading: &'a PullReading,
    pub(super) labels: &'a [String],
}

impl Map<'_> {
    fn facts(&self, part: &Part) -> &FileFacts {
        &self.reading.files[part.file]
    }

    fn path(&self, path: &PathOfSteps, label: &str) -> FlowPath {
        let steps = path.steps.clone().map(|step| self.step(step, path));
        FlowPath {
            label: label.to_owned(),
            is_start: path.has_order,
            style: FlowStyle::Default,
            steps: steps.collect(),
            end: self.end(path),
        }
    }

    /// The box of step `at` of `path`.
    fn step(&self, at: usize, path: &PathOfSteps) -> FlowStep {
        let step = &self.explained.steps[at];
        let runs = step.parts.iter().find_map(|part| self.facts(part).runs);
        let mut text = said(&step.text, "\n");
        if let Some(when) = runs {
            // First, so that all after the author's line is the author's.
            text = format!("{CHECKED}\n{}\n{text}", on_its_own(when));
        }
        FlowStep {
            title: row_title(step),
            note: Vec::new(),
            text,
            kind: kind(runs.is_some()),
            nodes: (0..step.parts.len())
                .map(|part| node_id(at, part))
                .collect(),
            is_side: step.is_side,
            before: self.before(at, path),
        }
    }

    /// The node of the changes of one part of a step.
    fn node(&self, (at, part_at): (usize, usize), label: &str) -> FlowNodeState {
        let step = &self.explained.steps[at];
        let part = &step.parts[part_at];
        let facts = self.facts(part);
        let lines = part
            .lines
            .map(|(side, first, last)| FlowLines { first, last, side });
        FlowNodeState {
            id: node_id(at, part_at),
            title: name(step),
            body: self.note(at, part_at),
            kind: kind(facts.runs.is_some()),
            target: self.target(part.file, lines),
            actions: Vec::new(),
            group: Some(label.to_owned()),
            tags: tags(facts),
            card: None,
        }
    }

    fn target(&self, file: usize, lines: Option<FlowLines>) -> FlowTarget {
        FlowTarget::Review {
            review: self.session.id,
            file: Some(self.session.files[file].path.clone()),
            hunk: None,
            lines,
            layout: None,
        }
    }

    /// What is over the code of a part: where the step comes from, what the
    /// author says, where it goes on, and what Ruvi found.
    fn note(&self, at: usize, part_at: usize) -> String {
        let steps = &self.explained.steps;
        let step = &steps[at];
        let part = &step.parts[part_at];
        let mut lines = Vec::new();
        if step.parts.len() > 1 {
            let places = format!("{} of {} places", part_at + 1, step.parts.len());
            lines.push((From::Ruvi, places));
        }
        let into = steps.iter().flat_map(|from| {
            let links = from.next.iter().filter(|link| link.to == at);
            links.map(move |link| (from, link))
        });
        let into: Vec<_> = into.collect();
        let line = |words: &str, other: &Step, link: &Link| {
            let when = link.when.as_ref().map(|when| format!(", if {when}"));
            let way = way(link);
            let way = if way.is_empty() {
                way
            } else {
                format!(" ({way})")
            };
            let when = when.unwrap_or_default();
            (From::Links, format!("{words} {}{way}{when}", name(other)))
        };
        let shown = into.iter().take(SHOWN_LINKS);
        lines.extend(shown.map(|(from, link)| line("◂ Comes from", from, link)));
        lines.push((From::Author, said(&step.text, " ")));
        let onward = step.next.iter().take(SHOWN_LINKS);
        lines.extend(onward.map(|link| line("▸ Goes on with", &steps[link.to], link)));
        let links = into.iter().map(|(_, link)| *link).chain(&step.next);
        let checked = self.checked(part, &links.collect::<Vec<_>>());
        if !checked.is_empty() {
            lines.push((From::Ruvi, String::new()));
            let checked = format!("{CHECKED} {}", checked.join(" "));
            lines.push((From::Ruvi, checked));
        }
        in_body(&lines)
    }

    /// What Ruvi found about a part and the links of its step.
    fn checked(&self, part: &Part, links: &[&Link]) -> Vec<String> {
        let facts = self.facts(part);
        let runs = facts.runs.map(on_its_own);
        let mut checked: Vec<String> = runs.into_iter().chain(facts.notes.clone()).collect();
        let missing = links.iter().filter(|link| !link.is_found);
        let missing: BTreeSet<&str> = missing.map(|link| link.name.as_str()).collect();
        let mut names = missing.iter().filter(|name| !name.is_empty());
        if let Some(name) = names.next() {
            let more = match names.count() {
                0 => " is".to_owned(),
                more => format!(" and {} are", counted(more, "other name")),
            };
            let name = visible_text(name);
            checked.push(format!("`{name}`{more} not in the code of both steps."));
        }
        if missing.contains("") {
            checked.push("A link has no name to look up.".to_owned());
        }
        if missing.is_empty() && !links.is_empty() {
            checked.push("Each name is in the code of both steps.".to_owned());
        }
        match part.changed_since {
            Some(true) => {
                checked.push("This file changed after the explanation was written.".to_owned());
            }
            None => checked.push("The explanation was written for another commit.".to_owned()),
            Some(false) => {}
        }
        checked
    }

    fn left_nodes(&self) -> impl Iterator<Item = FlowNodeState> {
        self.explained.left.iter().map(|left| {
            let facts = &self.reading.files[left.file];
            let runs = facts.runs.map(on_its_own);
            let mut body = vec![LEFT_BODY.to_owned()];
            body.extend(runs.into_iter().chain(facts.notes.clone()));
            FlowNodeState {
                id: left_id(left.file),
                title: end_of(&facts.path, FILE_COLS),
                body: in_body(&[(From::Ruvi, body.join(" "))]),
                kind: kind(facts.runs.is_some()),
                target: self.target(left.file, None),
                actions: Vec::new(),
                group: Some(LEFT.to_owned()),
                tags: tags(facts),
                card: None,
            }
        })
    }

    fn left_path(&self) -> FlowPath {
        let steps = self.explained.left.iter().enumerate().map(|(at, left)| {
            let facts = &self.reading.files[left.file];
            let runs = facts.runs.map(on_its_own);
            let found = runs.iter().chain(&facts.notes).map(String::as_str);
            FlowStep {
                title: end_of(&facts.path, FILE_COLS),
                note: Vec::new(),
                text: std::iter::once(LEFT_BODY)
                    .chain(found)
                    .collect::<Vec<_>>()
                    .join(" "),
                kind: kind(facts.runs.is_some()),
                nodes: vec![left_id(left.file)],
                is_side: false,
                before: (at > 0).then(FlowJoint::default).into_iter().collect(),
            }
        });
        FlowPath {
            label: LEFT.to_owned(),
            is_start: false,
            style: FlowStyle::Warn,
            steps: steps.collect(),
            end: Vec::new(),
        }
    }
}

/// The author's words about a step, `gap` after whose they are.
fn said(text: &str, gap: &str) -> String {
    if text.is_empty() {
        "The author says nothing about it.".to_owned()
    } else {
        format!("{THEY_SAY}{gap}{text}")
    }
}

/// What Ruvi says about a file that runs `when` nobody starts it.
fn on_its_own(when: &str) -> String {
    format!("Nobody has to start it: it {when}.")
}

/// Where the pull request goes, and whether anything in it runs by itself.
fn over(reading: &PullReading) -> (FlowSpan, FlowSpan) {
    let into = format!("It goes into {}", visible_text(&reading.base));
    let into = if reading.is_usual_base {
        span(into, FlowStyle::Muted)
    } else {
        span(format!("{into}{NOT_USUAL}"), FlowStyle::Warn)
    };
    let runs = running(reading);
    let style = if runs == 0 {
        FlowStyle::Muted
    } else {
        FlowStyle::Warn
    };
    (into, span(running_words(runs), style))
}

/// How many files run by themselves.
fn running(reading: &PullReading) -> usize {
    let files = reading.files.iter();
    files.filter(|file| file.runs.is_some()).count()
}

fn running_words(files: usize) -> String {
    match files {
        0 => "No file in it runs on its own".to_owned(),
        1 => "1 file in it can run on its own".to_owned(),
        n => format!("{n} files in it can run on their own"),
    }
}

const fn kind(runs: bool) -> FlowNodeKind {
    if runs {
        FlowNodeKind::Risk
    } else {
        FlowNodeKind::Explain
    }
}

fn tags(facts: &FileFacts) -> Vec<String> {
    let risk = facts.runs.map(|_| RISKS);
    let tags = [change_tag(facts.change).0].into_iter().chain(risk);
    tags.map(str::to_owned).collect()
}

/// The start of `text` that fits in `cols` columns, with a mark after it.
pub(super) fn start_in(text: &str, cols: usize) -> String {
    let mut width = 0;
    let fits = text.chars().take_while(|ch| {
        width += text_width(ch.encode_utf8(&mut [0; 4]));
        width <= cols
    });
    let fits: String = fits.collect();
    format!("{}…", fits.trim_end())
}

/// What Ruvi found about all of it, for the first box, a sentence each.
pub(super) fn found_in_all(explained: &Explained, reading: &PullReading) -> Vec<String> {
    let mut found = Vec::new();
    found.push(format!("{}.", running_words(running(reading))));
    let (known, all) = explained.found_links();
    if all > 0 {
        let links = counted(all, "link");
        found.push(if known == all {
            format!("Every link between steps is in the code ({links}).")
        } else {
            format!("Ruvi found {known} of the {links} between steps in the code.")
        });
    }
    match explained.left.len() {
        0 => found.push("Every change is explained.".to_owned()),
        n => found.push(format!("Nobody explained {}.", counted(n, "file"))),
    }
    match explained.empty + explained.lost {
        0 => {}
        1 => found.push("1 place it names is not in these changes.".to_owned()),
        n => found.push(format!("{n} places it names are not in these changes.")),
    }
    let parts = explained.steps.iter().flat_map(|step| &step.parts);
    if parts.clone().any(|part| part.changed_since.is_none()) {
        found.push("The explanation was written for another commit.".to_owned());
    } else if parts.clone().any(|part| part.changed_since == Some(true)) {
        found.push("Some files changed after it was written.".to_owned());
    }
    found
}

#[cfg(test)]
#[path = "pull_paths_tests.rs"]
pub(super) mod tests;
