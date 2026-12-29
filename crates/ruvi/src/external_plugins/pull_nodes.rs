//! The map of a pull request that has no explanations (decision 0090): its
//! files, grouped by folder. Ruvi makes it, with nothing the author wrote but
//! the names.

use std::collections::BTreeMap;

use ruvi_core::flow::{
    FlowBorder, FlowCardState, FlowFilterState, FlowLayout, FlowNodeKind, FlowNodeState,
    FlowOpenSpec, FlowSpan, FlowStyle, FlowTarget, FlowViewMode, HOST_NODE_PREFIX,
    MAX_FLOW_TITLE_CHARS, MAX_GROUP_CHARS, MAX_NODE_BODY_CHARS, MAX_NODE_TITLE_CHARS,
};
use ruvi_core::pull_request::CodeChange;
use ruvi_core::review::{HunkDecision, ReviewFile, ReviewSession};
use ruvi_core::visible_text::visible_text;

use super::pull_note::{From, in_body};
use super::pull_paths::{CHECKED, THEY_SAY, found_in_all};
use super::pull_read::PullReading;

/// Characters of what the first commit says that fit on the first box, and
/// above the map beside its filters.
const SUBJECT_CHARS: usize = 44;
const EXPLAINED_SUBJECT_CHARS: usize = 30;
/// The first box, which is about the whole pull request.
const ROOT: &str = "pull-request";
/// Group of the files that are in no folder.
const NO_FOLDER: &str = "(root)";
/// Fewer groups than this say little.
const FEW_GROUPS: usize = 3;
const MOST_GROUPS: usize = 8;
/// A folder with more files than this is split when there is room.
const MANY_FILES: usize = 20;

const ADDED: &str = "added";
const CHANGED: &str = "changed";
const REMOVED: &str = "removed";
pub(super) const RISKS: &str = "risks";

const NO_EXPLANATIONS: &str = "This pull request has no explanations. Grouped by folder.";
/// Without the text, nobody knows whether it has any.
const NO_TEXT: &str = "Its text comes only with the list. Grouped by folder.";
const CUT_TEXT: &str =
    "Its text is too long to get whole, so any explanations are missing. Grouped by folder.";
const ONLY_READING: &str = "Reading only: nothing here changes your files or merges.";
const OTHER_BASE: &str = "Compared with a branch that is not the usual one.";

pub(super) const LOOKS_GOOD: &str = "✓ looks good";
pub(super) const NEEDS_CHANGE: &str = "✗ needs a change";

/// The user's answer about a file: a "no" to any of its changes, a "yes" to
/// all of them, or none yet.
pub(super) fn answer_of(file: &ReviewFile) -> HunkDecision {
    match file.hunk_counts() {
        (_, rejected, _) if rejected > 0 => HunkDecision::Rejected,
        (_, _, 0) => HunkDecision::Accepted,
        _ => HunkDecision::Pending,
    }
}

/// `text` with its invisible characters as codes, in at most `max`
/// characters. The end of a path says more than its start.
pub(super) fn end_of(text: &str, max: usize) -> String {
    let text = visible_text(text);
    let chars = text.chars().count();
    if chars <= max {
        return text.into_owned();
    }
    let end = text.chars().skip(chars + 1 - max);
    std::iter::once('…').chain(end).collect()
}

fn start_of(text: &str, max: usize) -> String {
    let text = visible_text(text);
    if text.chars().count() <= max {
        return text.into_owned();
    }
    text.chars().take(max - 1).chain(['…']).collect()
}

pub(super) fn span(text: impl Into<String>, style: FlowStyle) -> FlowSpan {
    FlowSpan {
        text: text.into(),
        style,
        ..FlowSpan::default()
    }
}

/// The folder of `path` that has `depth` parts, or fewer when it is not that
/// deep. The root is empty.
fn folder(path: &str, depth: usize) -> &str {
    let slashes = path.match_indices('/').map(|(at, _)| at);
    let end = slashes.take(depth).last().unwrap_or(0);
    &path[..end]
}

fn depth(folder: &str) -> usize {
    folder.split('/').filter(|part| !part.is_empty()).count()
}

/// The folders to group `paths` by, each with the indices of its files. The
/// largest ones are split until there are enough.
fn folders(paths: &[&str]) -> BTreeMap<String, Vec<usize>> {
    let split = |files: &[usize], depth: usize| {
        let mut parts: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for &file in files {
            let part = folder(paths[file], depth).to_owned();
            parts.entry(part).or_default().push(file);
        }
        parts
    };
    let all: Vec<usize> = (0..paths.len()).collect();
    let mut groups = split(&all, 1);
    loop {
        let mut splits = groups.iter().filter_map(|(name, files)| {
            if name.is_empty() || (groups.len() >= FEW_GROUPS && files.len() <= MANY_FILES) {
                return None;
            }
            let parts = split(files, depth(name) + 1);
            let is_same = parts.len() == 1 && parts.contains_key(name);
            let fits = groups.len() - 1 + parts.len() <= MOST_GROUPS;
            (!is_same && fits).then(|| (files.len(), name.clone(), parts))
        });
        let first = splits.next();
        let largest = splits.fold(first, |most, next| match most {
            Some(most) if most.0 >= next.0 => Some(most),
            _ => Some(next),
        });
        let Some((_, name, parts)) = largest else {
            return groups;
        };
        groups.remove(&name);
        groups.extend(parts);
    }
}

/// The nodes of the files of `session`, one each, folder by folder.
pub(super) fn file_nodes(session: &ReviewSession, reading: &PullReading) -> Vec<FlowNodeState> {
    let paths: Vec<&str> = reading.files.iter().map(|file| &*file.path).collect();
    let groups = folders(&paths);
    // The files of the root come last.
    let (root, named): (Vec<_>, Vec<_>) = groups.iter().partition(|(name, _)| name.is_empty());
    let mut nodes = Vec::with_capacity(paths.len());
    for (name, files) in named.into_iter().chain(root) {
        let deepest = (depth(name)..=depth(paths[files[0]])).find(|depth| {
            let first = folder(paths[files[0]], depth + 1);
            first == folder(paths[files[0]], *depth)
                || files.iter().any(|f| folder(paths[*f], depth + 1) != first)
        });
        let shared = folder(paths[files[0]], deepest.unwrap_or_default());
        let group = if name.is_empty() { NO_FOLDER } else { name };
        for &index in files {
            let title = paths[index][shared.len()..].trim_start_matches('/');
            let node = file_node((session, index), reading, (group, title));
            nodes.push(node);
        }
    }
    nodes
}

/// The filter that shows files with `change`, and its color.
pub(super) const fn change_tag(change: CodeChange) -> (&'static str, FlowStyle) {
    match change {
        CodeChange::Added => (ADDED, FlowStyle::Ok),
        CodeChange::Changed => (CHANGED, FlowStyle::Warn),
        CodeChange::Removed => (REMOVED, FlowStyle::Risk),
    }
}

fn file_node(
    (session, index): (&ReviewSession, usize),
    reading: &PullReading,
    (group, title): (&str, &str),
) -> FlowNodeState {
    let (file, facts) = (&session.files[index], &reading.files[index]);
    let (tag, style) = change_tag(facts.change);
    let mut line = vec![span(what_changes(file, facts.change), style)];
    if let Some(when) = facts.runs {
        line.push(span(format!(" · {when}"), FlowStyle::Risk));
    }
    let answer = match answer_of(file) {
        HunkDecision::Accepted => Some(span(LOOKS_GOOD, FlowStyle::Ok)),
        HunkDecision::Rejected => Some(span(NEEDS_CHANGE, FlowStyle::Risk)),
        HunkDecision::Pending => None,
    };
    let runs = facts
        .runs
        .map(|when| format!("Nobody has to start it: {when}."));
    let body: Vec<&str> = runs
        .iter()
        .chain(&facts.notes)
        .map(String::as_str)
        .collect();
    let risk = facts.runs.map(|_| RISKS.to_owned());
    FlowNodeState {
        id: format!("{HOST_NODE_PREFIX}{index}"),
        title: end_of(title, MAX_NODE_TITLE_CHARS),
        body: start_of(&body.join(" "), MAX_NODE_BODY_CHARS),
        kind: if risk.is_some() {
            FlowNodeKind::Risk
        } else {
            FlowNodeKind::Explain
        },
        target: FlowTarget::Review {
            review: session.id,
            file: Some(file.path.clone()),
            hunk: None,
            lines: None,
            layout: None,
        },
        actions: Vec::new(),
        group: Some(end_of(group, MAX_GROUP_CHARS)),
        tags: std::iter::once(tag.to_owned()).chain(risk).collect(),
        card: Some(FlowCardState {
            lines: std::iter::once(line)
                .chain(answer.map(|answer| vec![answer]))
                .collect(),
            border: FlowBorder::None,
            style,
            ..FlowCardState::default()
        }),
    }
}

/// How many lines `file` gets and loses.
fn line_counts(file: &ReviewFile) -> (usize, usize) {
    let hunks = file.hunks.iter().map(|hunk| hunk.diff);
    hunks.fold((0, 0), |(added, removed), diff| {
        (added + diff.new_count, removed + diff.old_count)
    })
}

fn what_changes(file: &ReviewFile, change: CodeChange) -> String {
    let (added, removed) = line_counts(file);
    match (change, added, removed) {
        (CodeChange::Added, ..) => format!("+ new file, {added}"),
        (CodeChange::Removed, ..) => "− removed file".to_owned(),
        (CodeChange::Changed, added, 0) => format!("~ {added} added"),
        (CodeChange::Changed, 0, removed) => format!("~ {removed} removed"),
        (CodeChange::Changed, ..) => format!("~ {added} added, {removed} removed"),
    }
}

/// What the author says about all of it and what Ruvi found, always apart.
fn about(reading: &PullReading) -> Vec<(From, String)> {
    let mut lines = Vec::new();
    let mut found = |line: &str| lines.push((From::Ruvi, line.to_owned()));
    match (&reading.explained, &reading.unreadable) {
        (Some(explained), _) => {
            found(CHECKED);
            for line in found_in_all(explained, reading) {
                found(&line);
            }
            found("");
        }
        _ if reading.text.as_ref().is_some_and(|text| text.is_cut) => found(CUT_TEXT),
        (None, Some(why)) => found(&format!(
            "Its explanations can't be read: {why}. Grouped by folder."
        )),
        (None, None) if reading.text.is_none() => found(NO_TEXT),
        (None, None) => found(NO_EXPLANATIONS),
    }
    if let Some(introduction) = &reading.introduction {
        let says = format!("\n{THEY_SAY}\n{introduction}");
        lines.splice(0..0, [(From::Author, says), (From::Ruvi, String::new())]);
    }
    lines
}

/// The map of `session`, on which [`file_nodes`] go.
pub(super) fn map_of(session: &ReviewSession, reading: &PullReading) -> FlowOpenSpec {
    let sums = session.files.iter().map(line_counts);
    let (added, removed) = sums.fold((0, 0), |sum, file| (sum.0 + file.0, sum.1 + file.1));
    let (files, base) = (session.files.len(), &reading.base);
    let lines = format!(
        "{files} file{} · +{added} -{removed}",
        if files == 1 { "" } else { "s" }
    );
    let into = format!("into {base}");
    let (counts, into) = match &reading.explained {
        // The columns beside it need the room.
        Some(explained) => {
            let steps = explained.steps.len();
            let s = if steps == 1 { "" } else { "s" };
            (format!("{steps} step{s} · {files} files"), Some(into))
        }
        None => (format!("{lines} · {into}"), None),
    };
    let base = (!reading.is_usual_base).then_some(OTHER_BASE);
    let most = if into.is_some() {
        EXPLAINED_SUBJECT_CHARS
    } else {
        SUBJECT_CHARS
    };
    let subject = start_of(&reading.subject, most);
    let whole = start_of(&reading.subject, MAX_FLOW_TITLE_CHARS);
    // All of it, when the title had no room.
    let rest = (whole != subject).then_some(&*whole);
    let rest = rest.map(|rest| (From::Author, rest.to_owned()));
    let into = into.map(|into| (From::Ruvi, into));
    let ours = base.into_iter().chain([ONLY_READING]);
    let ours = ours.map(|line| (From::Ruvi, line.to_owned()));
    let body = into.into_iter().chain(rest).chain(about(reading));
    let body: Vec<_> = body.chain(ours).collect();
    let title = start_of(&reading.subject, SUBJECT_CHARS);
    let title = format!("GitHub #{}: {title}", reading.number);
    let filter = |id: &str, label: &str, style| FlowFilterState {
        id: id.to_owned(),
        label: label.to_owned(),
        style,
    };
    FlowOpenSpec {
        title: Some(title),
        nodes: vec![FlowNodeState {
            id: ROOT.to_owned(),
            title: subject.clone(),
            body: in_body(&body),
            kind: FlowNodeKind::Explain,
            target: FlowTarget::Review {
                review: session.id,
                file: None,
                hunk: None,
                lines: None,
                layout: None,
            },
            actions: Vec::new(),
            group: None,
            tags: Vec::new(),
            card: Some(FlowCardState {
                lines: vec![vec![span(
                    counts,
                    if reading.is_usual_base {
                        FlowStyle::Muted
                    } else {
                        FlowStyle::Warn
                    },
                )]],
                ..FlowCardState::default()
            }),
        }],
        edges: Vec::new(),
        active: None,
        mode: FlowViewMode::Map,
        filters: vec![
            filter(ADDED, "Added", FlowStyle::Ok),
            filter(CHANGED, "Changed", FlowStyle::Warn),
            filter(REMOVED, "Removed", FlowStyle::Risk),
            filter(RISKS, "Risks", FlowStyle::Risk),
        ],
        active_filter: None,
        groups: Vec::new(),
        layout: FlowLayout::Tree,
        summary: Vec::new(),
        back: false,
    }
}

#[cfg(test)]
#[path = "pull_nodes_tests.rs"]
mod tests;
