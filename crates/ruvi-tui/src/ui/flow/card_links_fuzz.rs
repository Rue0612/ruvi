//! THROWAWAY: draws the maps of /tmp/maps.tsv and checks their links.
use super::*;
use crate::ui::flow::cards::{CardsFrame, cards_canvas, render_cards};
use crate::ui::grid::CellGrid;
use ruvi_core::flow::map::{MapSizes, MapView, MapZoom};
use ruvi_core::flow::*;
use ruvi_core::layout::Rect;
use std::collections::HashMap;

fn style(s: &str) -> FlowStyle {
    match s { "accent" => FlowStyle::Accent, "muted" => FlowStyle::Muted, "ok" => FlowStyle::Ok, "info" => FlowStyle::Info, "warn" => FlowStyle::Warn, "risk" => FlowStyle::Risk, _ => FlowStyle::Default }
}
type Map = (String, usize, Vec<FlowNodeState>, Vec<FlowEdgeState>);
pub fn read(path: &str) -> Vec<Map> {
    let mut all: Vec<Map> = Vec::new();
    for line in std::fs::read_to_string(path).unwrap().lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f[0] {
            "M" => all.push((f[1].to_owned(), f[2].parse().unwrap(), vec![], vec![])),
            "N" => {
                let named = |s: &str| (!s.is_empty()).then(|| s.to_owned());
                let span = |t: &str| FlowSpan { text: t.to_owned(), ..FlowSpan::default() };
                let card = FlowCardState {
                    label: f[10].to_owned(),
                    border: match f[5] { "double" => FlowBorder::Double, "rounded" => FlowBorder::Rounded, "dashed" => FlowBorder::Dashed, "square" => FlowBorder::Square, "folder" => FlowBorder::Folder, _ => FlowBorder::None },
                    style: style(f[7]),
                    lines: (0..f[6].parse::<usize>().unwrap()).map(|_| vec![span("some text")]).collect(),
                    map: named(f[2]), opens: named(f[9]),
                    place: Some(FlowPlace { column: f[3].parse().unwrap(), row: f[4].parse().unwrap() }),
                    ..FlowCardState::default()
                };
                all.last_mut().unwrap().2.push(FlowNodeState { id: f[1].to_owned(), title: f[8].to_owned(), body: String::new(), kind: FlowNodeKind::Explain, target: FlowTarget::None, actions: vec![], group: None, tags: vec![], card: Some(card) });
            }
            "E" => all.last_mut().unwrap().3.push(FlowEdgeState { from: f[1].to_owned(), to: f[2].to_owned(), label: None, tags: vec![], style: style(f[3]) }),
            _ => {}
        }
    }
    all
}
#[derive(Default)]
struct Tally(BTreeMap<(String, String), (usize, String)>);
impl Tally {
    fn add(&mut self, group: &str, rule: &str, first: impl Fn() -> String) {
        self.0.entry((group.to_owned(), rule.to_owned())).or_insert_with(|| (0, first())).0 += 1;
    }
}
fn cells(map: &MapLayout, link: &MapLink) -> BTreeSet<(usize, usize)> {
    let mut p = Pipes { cells: BTreeMap::new(), gaps: Gaps::new(map), boxes: &map.boxes, joints: Joints::default() };
    let (a, b) = ends(map, link).unwrap();
    p.link(a, b, Rank::Styled, UiTheme::default().fg);
    p.cells.into_keys().collect()
}
/// Checks one laid out map; `group` names what kind it is.
fn check(map: &MapLayout, group: &str, at: &str, t: &mut Tally) {
    t.add(group, "0 maps", String::new);
    let label = |b: &MapBox| format!("{} {}", b.card.as_ref().unwrap().label, b.title);
    for (i, a) in map.boxes.iter().enumerate() { for b in &map.boxes[i + 1..] {
        if covers(a, (b.x, b.x + b.width - 1), (b.y, b.y + b.height - 1)) { t.add(group, "two cards overlap", || format!("{at}: {} / {}", label(a), label(b))); }
    } }
    let mut bad = BTreeSet::new();
    let mut paths = Vec::new();
    for link in &map.links {
        let (from, to) = ends(map, link).unwrap();
        let c = cells(map, link);
        let heavy = !matches!(link.style, FlowStyle::Default | FlowStyle::Muted);
        let kind = if heavy { "thick" } else { "thin" };
        t.add(group, &format!("0 {kind} links"), String::new);
        let hidden = map.boxes.iter().find(|b| b.id != from.id && b.id != to.id && c.iter().any(|&(x, y)| covers(b, (x, x), (y, y))));
        if let Some(b) = hidden { t.add(group, &format!("a {kind} link behind a card"), || format!("{at}: {} -> {} behind {}", label(from), label(to), label(b))); bad.insert("behind"); }
        let open: BTreeSet<_> = c.into_iter().filter(|&(x, y)| map.boxes.iter().all(|b| !covers(b, (x, x), (y, y)))).collect();
        if open.is_empty() { t.add(group, &format!("a {kind} link that shows nowhere"), || format!("{at}: {} -> {}", label(from), label(to))); }
        paths.push((link, heavy, open));
    }
    for (i, (a, ha, ca)) in paths.iter().enumerate() { for (b, hb, cb) in &paths[i + 1..] {
        let shared = ca.intersection(cb).count();
        let one_end = [a.from, a.to].iter().any(|e| [b.from, b.to].contains(e));
        if shared < 2 { if shared == 1 && !one_end { t.add(group, "two links cross", || format!("{at}")); } continue; }
        let names = || { let n = |l: &MapLink| { let (x, y) = ends(map, l).unwrap(); format!("{} -> {}", label(x), label(y)) }; format!("{at}: {} | {}", n(a), n(b)) };
        if *ha && *hb && !one_end { t.add(group, "thick links of different goals on one line", names); bad.insert("merge"); }
        else if *ha && *hb { t.add(group, "thick links of one card share a line", names); }
        else if ha != hb { t.add(group, "a thick and a thin link on one line", names); bad.insert("mixed"); }
    } }
    if !bad.is_empty() { t.add(group, "9 MAPS WITH SOMETHING WRONG", || at.to_owned()); }
}
fn run(part: usize, parts: usize) {
    let mut t = Tally::default();
    let sizes = [("100x28", (100, 23)), ("80x24", (80, 19)), ("200x50", (200, 45))];
    let path = std::env::var("MAPS").unwrap_or("/tmp/maps.tsv".to_owned());
    let all = read(&path);
    for (at, _, nodes, edges) in all.into_iter().skip(part).step_by(parts) {
        let nearby = nodes.iter().filter(|n| n.card.as_ref().unwrap().map.is_none()).count();
        let mut store = FlowStore::new();
        let names: BTreeSet<_> = nodes.iter().filter_map(|n| n.card.as_ref()?.map.clone()).collect();
        let spec = FlowOpenSpec { layout: FlowLayout::Around, nodes, edges, ..FlowOpenSpec::default() };
        if let Err(e) = store.open("harness", spec) { t.add("all", "RUVI REFUSES THE MAP", || format!("{at}: {e}")); continue; }
        let session = &store.sessions()[0];
        for (name, view) in sizes { for zoom in [MapZoom::Titles, MapZoom::Groups] {
            let far = if zoom == MapZoom::Groups { " far" } else { "" };
            let sizes = MapSizes { textwidth: 80, view };
            let mut v = MapView { zoom, ..MapView::default() };
            let map = v.layout(session, sizes);
            let bucket = match nearby { 0..=4 => "1-4 cards", 5..=9 => "5-9 cards", _ => "10+ cards" };
            check(&map, &format!("project {bucket} {name}{far}"), &at, &mut t);
            // The cursor on each card: which others go away.
            if name == "100x28" && far.is_empty() { for b in &map.boxes {
                v.selected = Some(b.id.clone());
                let with = v.layout(session, sizes);
                let gone = map.boxes.len() - with.boxes.len();
                if gone > 0 { let l = &b.card.as_ref().unwrap().label; t.add("cursor", &format!("on a {l} of the project's map hides others"), || format!("{at}: {} hides {gone} of {}", b.title, map.boxes.len())); }
            } }
            if name == "100x28" { for inner in &names {
                let v = MapView { zoom, level: Some(inner.clone()), ..MapView::default() };
                let kind = if inner.starts_with('T') { "team's" } else { "goal's" };
                check(&v.layout(session, sizes), &format!("{kind} own map {name}{far}"), &format!("{at} {inner}"), &mut t);
            } }
        } }
    }
    for ((g, r), (n, first)) in t.0 { println!("{g:34} {r:46} {n:6}  {first}"); }
}
#[test] fn fuzz() { run(0, 1); }
#[test]
fn picture() {
    let Ok(want) = std::env::var("PIC") else { return };
    let size: Vec<u16> = std::env::var("SIZE").unwrap_or("100x28".into()).split('x').map(|n| n.parse().unwrap()).collect();
    for (at, _, nodes, edges) in read(&std::env::var("MAPS").unwrap_or("/tmp/maps.tsv".to_owned())) {
        if at != want { continue; }
        let mut store = FlowStore::new();
        store.open("harness", FlowOpenSpec { layout: FlowLayout::Around, nodes, edges, ..FlowOpenSpec::default() }).unwrap();
        let session = &store.sessions()[0];
        let area = Rect { row: 0, col: 0, width: size[0], height: size[1] };
        let c = cards_canvas(area); let view = (usize::from(c.width), usize::from(c.height));
        let level = std::env::var("LEVEL").ok();
        let selected = std::env::var("SEL").ok().and_then(|s| session.nodes.iter().find(|n| n.title == s).map(|n| n.id.clone()));
        let v = MapView { zoom: if std::env::var("FAR").is_ok() { MapZoom::Groups } else { MapZoom::Titles }, level, selected, ..MapView::default() };
        let map = v.layout(session, MapSizes { textwidth: 80, view });
        let mut grid = CellGrid::new(area.width, area.height);
        render_cards(&map, v.placement(&map, view), CardsFrame { title: "Map", summary: &[], keys: &[] }, area, &mut grid, &UiTheme::default());
        for r in 0..grid.height() { println!("{}", grid.row_text(r).trim_end()); }
    }
    let _: HashMap<u8, u8> = HashMap::new();
}

/// Whether each goal's thick links are clean: (today, prototype), per map.
fn verdict(map: &MapLayout) -> Vec<(bool, bool)> {
    let mut plain: BTreeMap<(usize, usize), u8> = BTreeMap::new();
    { let mut p = Pipes { cells: BTreeMap::new(), gaps: Gaps::new(map), boxes: &map.boxes, joints: Joints::default() };
      for l in map.links.iter().filter(|l| l.tree || l.style == FlowStyle::Muted) { let (a, b) = ends(map, l).unwrap(); p.link(a, b, Rank::Plain, UiTheme::default().fg); }
      for (at, c) in p.cells { plain.insert(at, c.arms); } }
    let mut goals: BTreeMap<usize, Vec<&MapLink>> = BTreeMap::new();
    for l in map.links.iter().filter(|l| !l.tree && l.style != FlowStyle::Muted) { goals.entry(l.from).or_default().push(l); }
    let all: BTreeMap<usize, BTreeSet<(usize, usize)>> = goals.iter().map(|(g, ls)| (*g, ls.iter().flat_map(|l| cells(map, l)).collect())).collect();
    let mut used = plain.clone();
    goals.iter().map(|(g, ls)| {
        let mine = &all[g];
        let behind = ls.iter().any(|l| cells(map, l).iter().any(|&(x, y)| map.boxes.iter().enumerate().any(|(i, b)| i != l.from && i != l.to && covers(b, (x, x), (y, y)))));
        let merged = all.iter().any(|(o, c)| o != g && c.intersection(mine).count() > 1) || mine.iter().filter(|c| plain.contains_key(c)).count() > 2;
        let fits = proto::plan(map, ls, &used);
        if let Some(paths) = &fits { for (at, arms) in paths.iter().flat_map(|p| &p.0) { *used.entry(*at).or_default() |= arms; } }
        (!behind && !merged, fits.is_some())
    }).collect()
}
#[test]
fn table() {
    let path = std::env::var("MAPS").unwrap();
    let part: usize = std::env::var("PART").map_or(0, |p| p.parse().unwrap());
    let parts: usize = std::env::var("PARTS").map_or(1, |p| p.parse().unwrap());
    let only = std::env::var("ONLY").ok();
    for (size, view, zoom) in [("100x28", (100, 23), MapZoom::Titles), ("80x24", (80, 19), MapZoom::Titles), ("far", (100, 23), MapZoom::Groups)] {
        if only.as_ref().is_some_and(|o| o != size) { continue; }
        let mut sums: BTreeMap<String, [usize; 3]> = BTreeMap::new();
        for (at, _, nodes, edges) in read(&path).into_iter().skip(part).step_by(parts) {
            let mut store = FlowStore::new();
            if store.open("harness", FlowOpenSpec { layout: FlowLayout::Around, nodes, edges, ..FlowOpenSpec::default() }).is_err() { continue; }
            let map = MapView { zoom, ..MapView::default() }.layout(&store.sessions()[0], MapSizes { textwidth: 80, view });
            let v = verdict(&map);
            if v.is_empty() { continue; }
            let f: Vec<&str> = at.split(['-', '/']).collect();
            let key = if f[0] == "pair" { format!("one shared goal, {:>2} teams, others busy: {}", f[1], f[4]) } else if f[0].parse::<u32>().is_ok() { format!("random, {:>2} shared goals", v.len()) } else { continue };
            let e = sums.entry(key).or_default();
            for (now, proto) in v { e[0] += 1; e[1] += usize::from(now); e[2] += usize::from(proto); }
        }
        for (k, [n, now, proto]) in sums { println!("{size:7} {k:48} {n} {now} {proto} clean"); }
    }
}
