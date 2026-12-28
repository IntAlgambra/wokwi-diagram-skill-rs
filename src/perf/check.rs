//! Independent check of a finished layout. Shares no code with the router: connectivity is
//! rebuilt from the links alone, the way a continuity tester sees the soldered board.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::footprint::{Item, Mount, Rect};
use super::net::Net;
use super::route::{Link, Routing};
use super::{Board, Hole, Placed};

/// Rectangles that only touch do not overlap.
const TOUCH: f64 = 0.05;

struct Joined {
    parent: HashMap<Hole, Hole>,
}

impl Joined {
    fn root(&mut self, h: Hole) -> Hole {
        let p = *self.parent.entry(h).or_insert(h);
        if p == h {
            return h;
        }
        let r = self.root(p);
        self.parent.insert(h, r);
        r
    }

    fn join(&mut self, a: Hole, b: Hole) {
        let (a, b) = (self.root(a), self.root(b));
        self.parent.insert(a, b);
    }
}

fn overlap(a: &Rect, b: &Rect) -> bool {
    a.x2.min(b.x2) - a.x1.max(b.x1) > TOUCH && a.y2.min(b.y2) - a.y1.max(b.y1) > TOUCH
}

/// A set of pads that beep together, with the net they belong to.
pub struct Piece {
    pub net: usize,
    /// (hole, `part:pin`)
    pub pads: Vec<(Hole, String)>,
}

pub struct Unplugged {
    pub pieces: Vec<Piece>,
    /// Pieces of different nets with solder in neighbouring holes, where a bridge can form.
    pub close: BTreeSet<(usize, usize)>,
}

/// What a continuity tester finds on the soldered board with nothing plugged in: pins that
/// are only joined inside a socketed board are separate pieces.
pub fn unplugged(items: &[Item], placed: &[Placed], routing: &Routing) -> Unplugged {
    let mut joined = Joined {
        parent: HashMap::new(),
    };
    for (_, link) in &routing.links {
        match link {
            Link::Trace(holes) => holes.windows(2).for_each(|w| joined.join(w[0], w[1])),
            Link::Jumper(a, b) | Link::Under(a, b) => joined.join(*a, *b),
        }
    }
    let mut pads = Vec::new();
    for p in placed {
        let item = &items[p.item];
        let mut first: HashMap<usize, Hole> = HashMap::new();
        for (h, pad) in p.pads(items) {
            let Some(net) = pad.net else { continue };
            if item.mount != Mount::Socket {
                let to = *first.entry(pad.group).or_insert(h);
                joined.join(h, to);
            }
            pads.push((h, format!("{}:{}", item.id, pad.label), net));
        }
    }
    let mut pieces: BTreeMap<(usize, Hole), Vec<(Hole, String)>> = BTreeMap::new();
    for (h, name, net) in pads {
        let root = joined.root(h);
        pieces.entry((net, root)).or_default().push((h, name));
    }
    let index: HashMap<Hole, usize> = pieces.keys().zip(0..).map(|((_, r), i)| (*r, i)).collect();
    let pieces: Vec<Piece> = pieces
        .into_iter()
        .map(|((net, _), pads)| Piece { net, pads })
        .collect();

    let holes: Vec<Hole> = joined.parent.keys().copied().collect();
    let soldered: HashMap<Hole, usize> = holes
        .into_iter()
        .filter_map(|h| Some((h, *index.get(&joined.root(h))?)))
        .collect();
    let mut close = BTreeSet::new();
    for (h, &a) in &soldered {
        for next in [Hole::new(h.col + 1, h.row), Hole::new(h.col, h.row + 1)] {
            if let Some(&b) = soldered.get(&next)
                && pieces[a].net != pieces[b].net
            {
                close.insert((a.min(b), a.max(b)));
            }
        }
    }
    Unplugged { pieces, close }
}

/// Everything wrong with the layout; empty when it can be built as drawn.
pub fn verify(
    board: Board,
    items: &[Item],
    placed: &[Placed],
    nets: &[Net],
    routing: &Routing,
) -> Vec<String> {
    let mut out = Vec::new();

    // ---- parts
    let mut pad_at: BTreeMap<Hole, (usize, String, Option<usize>)> = BTreeMap::new();
    for p in placed {
        let id = &items[p.item].id;
        let mut off = false;
        for (h, pad) in p.pads(items) {
            off |= !board.contains(h);
            let name = format!("{id}:{}", pad.label);
            if let Some((_, other, _)) = pad_at.get(&h) {
                out.push(format!("hole {} used by {other} and {name}", h.name()));
            }
            pad_at.insert(h, (p.item, name, pad.net));
        }
        let b = p.body(items);
        let [left, top, right, bottom] = p.overhang(items);
        off |= b.x1 < -left - TOUCH
            || b.y1 < -top - TOUCH
            || b.x2 > f64::from(board.cols - 1) + right + TOUCH
            || b.y2 > f64::from(board.rows - 1) + bottom + TOUCH;
        if off {
            out.push(format!("{id} is off the board"));
        }
    }
    for (i, a) in placed.iter().enumerate() {
        for b in &placed[i + 1..] {
            if overlap(&a.body(items), &b.body(items)) {
                out.push(format!(
                    "{} overlaps {}",
                    items[a.item].id, items[b.item].id
                ));
            }
        }
    }
    for (i, item) in items.iter().enumerate() {
        if !placed.iter().any(|p| p.item == i) {
            out.push(format!("{} is off the board", item.id));
        }
    }

    // ---- links: who uses which hole, and what gets joined
    let mut joined = Joined {
        parent: HashMap::new(),
    };
    let mut users: BTreeMap<Hole, BTreeSet<usize>> = BTreeMap::new();
    let mut jumper_ends: BTreeSet<Hole> = BTreeSet::new();
    let mut runs: BTreeSet<(Hole, Hole)> = BTreeSet::new();
    for (net, link) in &routing.links {
        let mut touch = |h: Hole| {
            users.entry(h).or_default().insert(*net);
        };
        match link {
            Link::Trace(holes) => {
                holes.iter().for_each(|h| touch(*h));
                for w in holes.windows(2) {
                    if (w[0].col - w[1].col).abs() + (w[0].row - w[1].row).abs() == 1 {
                        joined.join(w[0], w[1]);
                    }
                }
            }
            Link::Under(a, b) => {
                touch(*a);
                touch(*b);
                joined.join(*a, *b);
            }
            Link::Jumper(a, b) => {
                touch(*a);
                touch(*b);
                joined.join(*a, *b);
                let name = format!("jumper {}-{}", a.name(), b.name());
                if a.col != b.col && a.row != b.row {
                    out.push(format!("{name} is not straight"));
                    continue;
                }
                let (lo, hi) = (*a.min(b), *a.max(b));
                for (h, (_, pad, _)) in &pad_at {
                    if h.col >= lo.col && h.col <= hi.col && h.row >= lo.row && h.row <= hi.row {
                        out.push(format!("{name} crosses {pad}"));
                    }
                }
                // Thin enough to run along the edge of a body without overlapping it.
                let line = Rect {
                    x1: f64::from(lo.col) - 0.04,
                    y1: f64::from(lo.row) - 0.04,
                    x2: f64::from(hi.col) + 0.04,
                    y2: f64::from(hi.row) + 0.04,
                };
                for p in placed {
                    if items[p.item].mount != Mount::Socket && overlap(&line, &p.body(items)) {
                        out.push(format!("{name} crosses {}", items[p.item].id));
                    }
                }
                for end in [*a, *b] {
                    if !jumper_ends.insert(end) {
                        out.push(format!("hole {} used by two jumpers", end.name()));
                    }
                }
                let step = Hole::new((hi.col - lo.col).signum(), (hi.row - lo.row).signum());
                let mut h = lo;
                while h != hi {
                    let next = Hole::new(h.col + step.col, h.row + step.row);
                    if !runs.insert((h, next)) {
                        out.push(format!("{name} runs along another jumper at {}", h.name()));
                    }
                    h = next;
                }
            }
        }
    }
    for (h, nets_here) in &users {
        if !board.contains(*h) {
            out.push(format!("hole {} is off the board", h.name()));
        }
        if let Some((_, pad, None)) = pad_at.get(h) {
            for n in nets_here {
                out.push(format!(
                    "hole {} used by {} and {pad}",
                    h.name(),
                    nets[*n].name
                ));
            }
        }
    }

    // ---- what a continuity tester finds
    for p in placed {
        let mut first: HashMap<usize, Hole> = HashMap::new();
        for (h, pad) in p.pads(items) {
            let to = *first.entry(pad.group).or_insert(h);
            joined.join(h, to);
        }
    }
    let mut pieces: Vec<BTreeMap<Hole, Vec<&str>>> = vec![BTreeMap::new(); nets.len()];
    let mut nets_in: BTreeMap<Hole, BTreeSet<usize>> = BTreeMap::new();
    for (h, (_, name, net)) in &pad_at {
        if let Some(n) = net {
            let root = joined.root(*h);
            pieces[*n].entry(root).or_default().push(name);
            nets_in.entry(root).or_default().insert(*n);
        }
    }
    for (h, here) in &users {
        let root = joined.root(*h);
        nets_in.entry(root).or_default().extend(here);
    }
    for (root, together) in &nets_in {
        let together: Vec<usize> = together.iter().copied().collect();
        for w in together.windows(2) {
            let (a, b) = (w[0], w[1]);
            // Where they meet: a hole both use, by a link or by a pad.
            let uses = |h: &Hole, n: usize| {
                users.get(h).is_some_and(|u| u.contains(&n))
                    || pad_at.get(h).is_some_and(|p| p.2 == Some(n))
            };
            let at = users
                .keys()
                .find(|h| uses(h, a) && uses(h, b))
                .unwrap_or(root);
            out.push(format!(
                "short: {} and {} joined at {}",
                nets[a].name,
                nets[b].name,
                at.name()
            ));
        }
    }
    for (net, p) in nets.iter().zip(&pieces) {
        if p.len() > 1 {
            let names: Vec<String> = p.values().map(|v| v.join(" ")).collect();
            out.push(format!(
                "open: {} is in {} pieces ({})",
                net.name,
                p.len(),
                names.join(" | ")
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perf::route::tests::dots;

    const BOARD: Board = Board { cols: 5, rows: 5 };

    fn trace(net: usize, holes: &[(i32, i32)]) -> (usize, Link) {
        let holes = holes.iter().map(|(c, r)| Hole::new(*c, *r)).collect();
        (net, Link::Trace(holes))
    }

    /// Net 0 joins A1 and A5, net 1 joins C1 and C5.
    fn check(links: Vec<(usize, Link)>) -> Vec<String> {
        let (items, placed, nets) = dots(&[
            (0, 0, Some(0)),
            (4, 0, Some(0)),
            (0, 2, Some(1)),
            (4, 2, Some(1)),
        ]);
        let routing = Routing { links, work: 0.0 };
        verify(BOARD, &items, &placed, &nets, &routing)
    }

    fn along(net: usize, row: i32) -> (usize, Link) {
        trace(net, &[(0, row), (1, row), (2, row), (3, row), (4, row)])
    }

    #[test]
    fn a_correct_layout_has_no_findings() {
        assert_eq!(check(vec![along(0, 0), along(1, 2)]), Vec::<String>::new());
    }

    #[test]
    fn a_shared_hole_is_a_short() {
        let stray = trace(1, &[(2, 2), (2, 1), (2, 0)]);
        let found = check(vec![along(0, 0), along(1, 2), stray]);
        assert_eq!(found, ["short: n0 and n1 joined at A3"]);
    }

    #[test]
    fn a_cut_trace_is_an_open() {
        let cut = trace(1, &[(0, 2), (1, 2), (3, 2), (4, 2)]);
        let found = check(vec![along(0, 0), cut]);
        assert_eq!(found, ["open: n1 is in 2 pieces (p2:1 | p3:1)"]);
    }

    #[test]
    fn pins_joined_inside_a_socketed_board_do_not_beep_unplugged() {
        let (mut items, mut placed, nets) = dots(&[
            (0, 0, Some(0)),
            (0, 2, Some(0)),
            (4, 0, Some(0)),
            (4, 2, Some(0)),
        ]);
        // Parts 2 and 3 become the two GND pins of one plugged-in board.
        let mut second = items.pop().unwrap().variants.remove(0).pads.remove(0);
        placed.pop();
        second.y = 2;
        items[2].variants[0].pads.push(second);
        items[2].mount = Mount::Socket;
        let routing = Routing {
            links: vec![along(0, 0), along(0, 2)],
            work: 0.0,
        };
        let found = unplugged(&items, &placed, &routing);
        assert_eq!(nets.len(), 1);
        assert_eq!(found.pieces.len(), 2);
        assert!(found.pieces.iter().all(|p| p.pads.len() == 2));
        assert!(found.close.is_empty());
    }

    #[test]
    fn solder_of_two_nets_side_by_side_is_close() {
        // Net 1 passes one row below net 0; net 2 is a lone pad two rows further down.
        let (items, placed, _) = dots(&[
            (0, 0, Some(0)),
            (4, 0, Some(0)),
            (0, 2, Some(1)),
            (4, 2, Some(1)),
            (2, 4, Some(2)),
        ]);
        let detour = [(0, 2), (0, 1), (1, 1), (2, 1), (3, 1), (4, 1), (4, 2)];
        let routing = Routing {
            links: vec![along(0, 0), trace(1, &detour)],
            work: 0.0,
        };
        let found = unplugged(&items, &placed, &routing);
        let nets: Vec<_> = found
            .close
            .iter()
            .map(|(a, b)| (found.pieces[*a].net, found.pieces[*b].net))
            .collect();
        assert_eq!(nets, [(0, 1)]);
    }

    #[test]
    fn a_jumper_over_a_pad_is_reported() {
        let mut links = vec![along(0, 0), along(1, 2)];
        links.push((1, Link::Jumper(Hole::new(4, 1), Hole::new(4, 3))));
        let found = check(links);
        assert!(
            found.iter().any(|f| f == "jumper B5-D5 crosses p3:1"),
            "{found:?}"
        );
    }
}
