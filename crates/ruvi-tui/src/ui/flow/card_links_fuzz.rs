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
    let mut p = Pipes::new(map);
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

type Cells = BTreeSet<(usize, usize)>;
/// What draw_links draws: the thin cells, each goal's own cells or none, and each goal again as the cursor shows it.
fn drawn(map: &MapLayout) -> (Pipes<'_>, Vec<(usize, Vec<&MapLink>, Option<Cells>)>) {
    let mut pipes = Pipes::new(map);
    let mut beside: BTreeMap<usize, Vec<&MapLink>> = BTreeMap::new();
    for link in &map.links {
        let (from, to) = ends(map, link).unwrap();
        if link.style != FlowStyle::Muted && link.style != FlowStyle::Default && !link.tree { beside.entry(link.from).or_default().push(link); continue; }
        pipes.link(from, to, Rank::Plain, link_color(link.style, &UiTheme::default()));
    }
    let length = |link: &&MapLink| ends(map, link).map_or(0, |(a, b)| (a.x + a.width / 2).abs_diff(b.x + b.width / 2) + a.middle_row().abs_diff(b.middle_row()));
    let mut beside: Vec<_> = beside.into_iter().collect();
    beside.sort_by_key(|(_, l)| l.iter().map(length).sum::<usize>());
    let groups: Vec<Vec<_>> = beside.iter().map(|(_, links)| links.iter().map(|l| { let (a, b) = ends(map, l).unwrap(); (a, b, UiTheme::default().fg) }).collect()).collect();
    let failed = pipes.groups(&groups.iter().map(|g| &g[..]).collect::<Vec<_>>());
    // Each goal's own piece: the thick cells in reach of its card.
    let out = beside.into_iter().enumerate().map(|(i, (at, links))| {
        let b = &map.boxes[at];
        let near = |x: usize, y: usize| x + 1 >= b.x && x <= b.x + b.width && y + 1 >= b.y && y <= b.y + b.height;
        let inside = |x: usize, y: usize| map.boxes.iter().any(|b| covers(b, (x, x), (y, y)));
        let thick = |at: &(usize, usize)| pipes.cells.get(at).filter(|p| p.rank == Rank::BetweenCards && !inside(at.0, at.1));
        let mut seen: Vec<_> = pipes.cells.keys().copied().filter(|c| thick(c).is_some() && near(c.0, c.1) && {
            let a = pipes.cells[c].arms; let (x, y) = *c;
            let (over, beside) = ((b.x..b.x + b.width).contains(&x), (b.y..b.y + b.height).contains(&y)); (over && a & PIPE_DOWN != 0 && y + 1 == b.y) || (over && y == b.y + b.height && a & PIPE_UP != 0) || (beside && x + 1 == b.x && a & PIPE_RIGHT != 0) || (beside && x == b.x + b.width && a & PIPE_LEFT != 0) }).collect();
        let mut mine: Cells = seen.iter().copied().collect();
        while let Some((x, y)) = seen.pop() { let a = pipes.cells[&(x, y)].arms;
            for (n, arm, back) in [((x + 1, y), PIPE_RIGHT, PIPE_LEFT), ((x, y + 1), PIPE_DOWN, PIPE_UP), ((x.wrapping_sub(1), y), PIPE_LEFT, PIPE_RIGHT), ((x, y.wrapping_sub(1)), PIPE_UP, PIPE_DOWN)] {
                if a & arm != 0 && thick(&n).is_some_and(|p| p.arms & back != 0) && mine.insert(n) { seen.push(n); } } }
        (at, links, (!failed.contains(&i)).then_some(mine))
    }).collect::<Vec<_>>();
    // No cell is of two goals.
    (pipes, out)
}
/// What is wrong with the lines drawn.
fn wrong(map: &MapLayout) -> (usize, usize, Vec<String>) {
    let mut thin = Pipes::new(map);
    for l in map.links.iter().filter(|l| l.tree || l.style == FlowStyle::Muted) { let (a, b) = ends(map, l).unwrap(); thin.link(a, b, Rank::Plain, UiTheme::default().fg); }
    let (all, goals) = drawn(map);
    let mut bad = vec![];
    for (i, a) in goals.iter().enumerate() { for b in &goals[i + 1..] { if let (Some(a), Some(b)) = (&a.2, &b.2) && a.intersection(b).next().is_some() { bad.push("two goals join".to_owned()); } } }
    for (at, links, mine) in &goals {
        let Some(mine) = mine else { continue };
        let own: BTreeSet<usize> = links.iter().map(|l| l.to).chain([*at]).collect();
        for &(x, y) in mine {
            if x >= map.width || y >= map.height { bad.push("outside the map".to_owned()); }
            if map.boxes.iter().enumerate().any(|(i, b)| !own.contains(&i) && covers(b, (x, x), (y, y))) { bad.push("behind a card".to_owned()); }
            let arms = all.cells[&(x, y)].arms;
            if let Some(t) = thin.cells.get(&(x, y)) && t.arms & arms != 0 && map.boxes.iter().all(|b| !covers(b, (x, x), (y, y))) { bad.push("along a thin line".to_owned()); }
        }
        // One piece from the goal to each team.
        for l in links { 
            let (a, b) = ends(map, l).unwrap();
            let near = |b: &MapBox, (x, y): (usize, usize)| covers(&MapBox { x: b.x.saturating_sub(1), y: b.y.saturating_sub(1), width: b.width + 2, height: b.height + 2, ..b.clone() }, (x, x), (y, y));
            let mut seen: Vec<_> = mine.iter().copied().filter(|c| near(a, *c)).collect(); let mut done: BTreeSet<_> = seen.iter().copied().collect();
            while let Some((x, y)) = seen.pop() { for n in [(x + 1, y), (x, y + 1), (x.wrapping_sub(1), y), (x, y.wrapping_sub(1))] { if mine.contains(&n) && done.insert(n) { seen.push(n); } } }
            if !done.iter().any(|c| near(b, *c)) { bad.push("does not reach its team".to_owned()); }
        }
    }
    (goals.len(), goals.iter().filter(|g| g.2.is_some()).count(), bad)
}
#[test]
fn table() {
    let path = std::env::var("MAPS").unwrap();
    let num = |n: &str, d: usize| std::env::var(n).map_or(d, |p| p.parse().unwrap());
    for (size, view, zoom) in [("100x28", (100, 23), MapZoom::Titles), ("80x24", (80, 19), MapZoom::Titles), ("far", (100, 23), MapZoom::Groups)] {
        let mut sums: BTreeMap<String, [usize; 4]> = BTreeMap::new(); let mut faults: BTreeMap<String, (usize, String)> = BTreeMap::new();
        let mut slow = std::time::Duration::ZERO;
        for (at, _, nodes, edges) in read(&path).into_iter().skip(num("PART", 0)).step_by(num("PARTS", 1)) {
            let mut store = FlowStore::new();
            if store.open("harness", FlowOpenSpec { layout: FlowLayout::Around, nodes, edges, ..FlowOpenSpec::default() }).is_err() { println!("REFUSED {at}"); continue; }
            let map = MapView { zoom, ..MapView::default() }.layout(&store.sessions()[0], MapSizes { textwidth: 80, view });
            let now = std::time::Instant::now(); let _ = drawn(&map); slow = slow.max(now.elapsed());
            let (n, ok, bad) = wrong(&map);
            if n == 0 { continue; }
            for b in bad { faults.entry(b).or_insert((0, at.clone())).0 += 1; }
            let f: Vec<&str> = at.split(['-', '/']).collect();
            let key = if f[0] == "pair" { format!("one shared goal, {:>2} teams, others busy: {}", f[1], f[4]) } else if f.len() > 2 { format!("{} {}", f[2], match n { 1..=3 => "1-3", 4..=5 => "4-5", _ => "6-8" }) } else { format!("random, {n:>2} shared goals") };
            let e = sums.entry(key).or_default(); e[0] += 1; e[1] += usize::from(ok == n); e[2] += n; e[3] += ok;
        }
        for (k, [n, all, g, ok]) in sums { println!("{size:7} {k:48} maps {n} all {all} goals {g} linked {ok}"); }
        println!("{size} FAULTS {faults:?} slowest {slow:?}");
    }
}
