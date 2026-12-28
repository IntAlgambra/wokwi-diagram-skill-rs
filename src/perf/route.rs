//! Wiring: joins the pads of every net with bare traces on the solder side, straight insulated
//! jumpers on the component side and, when nothing else is left, insulated wires on the solder
//! side.
//!
//! Every net grows as a tree by A* from everything already joined to the nearest pad that is
//! not. Nets may first share holes; sharing gets dearer every round until nobody shares
//! (negotiated congestion).

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use super::footprint::{Item, Mount};
use super::net::Net;
use super::{Board, Hole, Placed};

#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    /// Solder side: bare wire or solder bridges through adjacent holes.
    Trace(Vec<Hole>),
    /// Component side: straight insulated wire between two free holes.
    Jumper(Hole, Hole),
    /// Solder side: insulated wire, any angle.
    Under(Hole, Hole),
}

#[derive(Clone, Debug, Default)]
pub struct Routing {
    pub links: Vec<(usize, Link)>,
    pub work: f64,
}

// Work units: how much soldering a link takes.
const TRACE: f64 = 1.0;
const BEND: f64 = 1.5;
const JUMPER: f64 = 12.0;
const UNDER: f64 = 30.0;
const WIRE: f64 = 0.5; // per hole of insulated wire

const ROUNDS: usize = 20;
/// Right, down, left, up.
const DIRS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
/// Search states per hole: 0-3 arrived by trace in that direction, 4 start or just landed,
/// 5-8 on a jumper in that direction.
const MODES: usize = 9;
const LANDED: usize = 4;
const FLYING: usize = 5;

impl Link {
    pub fn bends(&self) -> usize {
        match self {
            Link::Trace(h) => h
                .windows(3)
                .filter(|w| w[0].col != w[2].col && w[0].row != w[2].row)
                .count(),
            _ => 0,
        }
    }

    /// Length in holes.
    pub fn length(&self) -> f64 {
        match self {
            Link::Trace(h) => (h.len() - 1) as f64,
            Link::Jumper(a, b) | Link::Under(a, b) => {
                f64::from(a.col - b.col).hypot(f64::from(a.row - b.row))
            }
        }
    }

    pub fn work(&self) -> f64 {
        match self {
            Link::Trace(_) => TRACE * self.length() + BEND * self.bends() as f64,
            Link::Jumper(..) => JUMPER + WIRE * self.length(),
            Link::Under(..) => UNDER + WIRE * self.length(),
        }
    }
}

impl Routing {
    pub fn under_wires(&self) -> usize {
        self.links
            .iter()
            .filter(|(_, l)| matches!(l, Link::Under(..)))
            .count()
    }
}

#[derive(PartialEq)]
struct Node {
    f: f64,
    state: u32,
    g: f64,
}

impl Eq for Node {}

impl Ord for Node {
    /// Reversed, so `BinaryHeap` pops the cheapest; ties by state, for repeatable results.
    fn cmp(&self, o: &Node) -> Ordering {
        o.f.total_cmp(&self.f).then(o.state.cmp(&self.state))
    }
}

impl PartialOrd for Node {
    fn partial_cmp(&self, o: &Node) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// One net's wiring and the resources it occupies.
#[derive(Default)]
struct Path {
    links: Vec<Link>,
    /// Holes taken besides pads.
    holes: Vec<usize>,
    /// Hole-to-hole edges under its jumpers.
    edges: Vec<usize>,
}

impl Path {
    fn work(&self) -> f64 {
        self.links.iter().map(Link::work).sum()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum PadAt {
    None,
    Unused,
    Net(usize),
}

struct Router {
    board: Board,
    pad: Vec<PadAt>,
    /// Holes a jumper can neither pass nor end at.
    no_jumper: Vec<bool>,
    /// Pads of every terminal of every net.
    terms: Vec<Vec<Vec<usize>>>,

    hole_use: Vec<u16>,
    hole_history: Vec<f64>,
    edge_use: Vec<u16>,
    edge_history: Vec<f64>,
    present: f64,
    /// Occupied resources are blocked instead of dear.
    hard: bool,

    // search scratch, valid where `stamp` is the current generation
    cost: Vec<f64>,
    from: Vec<u32>,
    stamp: Vec<u32>,
    generation: u32,
    heap: BinaryHeap<Node>,
    /// Marks of the net being routed, by generation of `mark`.
    tree: Vec<u32>,
    jumper_end: Vec<u32>,
    own_edge: Vec<u32>,
    target: Vec<u32>,
    mark: u32,
}

impl Router {
    fn new(board: Board, items: &[Item], placed: &[Placed], nets: &[Net]) -> Router {
        let n = (board.cols * board.rows) as usize;
        let mut pad = vec![PadAt::None; n];
        let mut no_jumper = vec![false; n];
        let mut terms: Vec<Vec<Vec<usize>>> = nets
            .iter()
            .map(|net| vec![Vec::new(); net.terms.len()])
            .collect();
        for p in placed {
            let item = &items[p.item];
            for (hole, q) in p.pads(items) {
                let i = index(board, hole);
                no_jumper[i] = true;
                pad[i] = match q.net {
                    None => PadAt::Unused,
                    Some(net) => {
                        let t = nets[net]
                            .terms
                            .iter()
                            .position(|t| *t == (p.item, q.group))
                            .expect("a pad in a net belongs to one of its terminals");
                        terms[net][t].push(i);
                        PadAt::Net(net)
                    }
                };
            }
            // Female headers lift a socketed board; jumpers fit under it.
            if item.mount != Mount::Socket {
                let b = p.body(items);
                for row in 0..board.rows {
                    for col in 0..board.cols {
                        let (x, y) = (f64::from(col), f64::from(row));
                        let e = 1e-6;
                        if x > b.x1 + e && x < b.x2 - e && y > b.y1 + e && y < b.y2 - e {
                            no_jumper[index(board, Hole::new(col, row))] = true;
                        }
                    }
                }
            }
        }
        Router {
            board,
            pad,
            no_jumper,
            terms,
            hole_use: vec![0; n],
            hole_history: vec![0.0; n],
            edge_use: vec![0; n * 2],
            edge_history: vec![0.0; n * 2],
            present: 0.5,
            hard: false,
            cost: vec![0.0; n * MODES],
            from: vec![0; n * MODES],
            stamp: vec![0; n * MODES],
            generation: 0,
            heap: BinaryHeap::new(),
            tree: vec![0; n],
            jumper_end: vec![0; n],
            own_edge: vec![0; n * 2],
            target: vec![0; n],
            mark: 0,
        }
    }

    fn hole(&self, i: usize) -> Hole {
        let i = i as i32;
        Hole::new(i % self.board.cols, i / self.board.cols)
    }

    fn step(&self, i: usize, dir: usize) -> Option<usize> {
        let h = self.hole(i);
        let to = Hole::new(h.col + DIRS[dir].0, h.row + DIRS[dir].1);
        self.board.contains(to).then(|| index(self.board, to))
    }

    /// The edge between hole `i` and its neighbour in direction `dir`.
    fn edge(&self, i: usize, dir: usize) -> usize {
        match dir {
            0 => i * 2,
            1 => i * 2 + 1,
            2 => (i - 1) * 2,
            _ => (i - self.board.cols as usize) * 2 + 1,
        }
    }

    /// Price factor of a resource; `None` when it is taken and may not be shared.
    fn factor(&self, used: u16, history: f64) -> Option<f64> {
        if self.hard {
            return (used == 0).then_some(1.0);
        }
        Some((1.0 + history) * (1.0 + self.present * f64::from(used)))
    }

    fn hole_factor(&self, i: usize) -> Option<f64> {
        self.factor(self.hole_use[i], self.hole_history[i])
    }

    /// Price of moving a jumper from `i` one hole in `dir`; `None` when it cannot.
    fn fly(&self, i: usize, dir: usize) -> Option<(usize, f64)> {
        let to = self.step(i, dir)?;
        let e = self.edge(i, dir);
        if self.no_jumper[to] || self.own_edge[e] == self.mark {
            return None;
        }
        let k = self.factor(self.edge_use[e], self.edge_history[e])?;
        Some((to, WIRE * k))
    }

    fn relax(&mut self, state: usize, g: f64, from: usize, targets: &[usize]) {
        if self.stamp[state] == self.generation && self.cost[state] <= g {
            return;
        }
        self.stamp[state] = self.generation;
        self.cost[state] = g;
        self.from[state] = from as u32;
        let h = self.hole(state / MODES);
        let d = targets
            .iter()
            .map(|t| {
                let t = self.hole(*t);
                (t.col - h.col).abs() + (t.row - h.row).abs()
            })
            .min()
            .unwrap_or(0);
        let d = f64::from(d);
        // On the solder side the rest is a trace, or a jumper that has yet to be paid for.
        let left = if state % MODES >= FLYING {
            WIRE * d
        } else {
            (TRACE * d).min(JUMPER + WIRE * d)
        };
        self.heap.push(Node {
            f: g + left,
            state: state as u32,
            g,
        });
    }

    /// Cheapest way from the tree to any target pad, as (hole, mode) from start to end.
    fn search(
        &mut self,
        net: usize,
        tree: &[usize],
        targets: &[usize],
    ) -> Option<Vec<(usize, usize)>> {
        self.generation += 1;
        self.heap.clear();
        for &h in tree {
            let s = h * MODES + LANDED;
            self.relax(s, 0.0, s, targets);
        }
        while let Some(Node { state, g, .. }) = self.heap.pop() {
            let state = state as usize;
            if g > self.cost[state] {
                continue;
            }
            let (h, mode) = (state / MODES, state % MODES);
            if self.target[h] == self.mark {
                let mut path = vec![(h, mode)];
                let mut s = state;
                while self.from[s] as usize != s {
                    s = self.from[s] as usize;
                    path.push((s / MODES, s % MODES));
                }
                path.reverse();
                return Some(path);
            }
            if mode >= FLYING {
                let dir = mode - FLYING;
                if let Some((to, c)) = self.fly(h, dir) {
                    self.relax(to * MODES + mode, g + c, state, targets);
                }
                // The base price of a hole is paid by the wire; landing pays for sharing it.
                if let Some(k) = self.hole_factor(h) {
                    self.relax(h * MODES + LANDED, g + k - 1.0, state, targets);
                }
                continue;
            }
            for dir in 0..4 {
                if mode < LANDED && (dir + 2) % 4 == mode {
                    continue;
                }
                let Some(to) = self.step(h, dir) else {
                    continue;
                };
                if self.pad[to] != PadAt::None && self.pad[to] != PadAt::Net(net) {
                    continue;
                }
                let Some(k) = self.hole_factor(to) else {
                    continue;
                };
                let bend = if mode < LANDED && mode != dir {
                    BEND
                } else {
                    0.0
                };
                self.relax(to * MODES + dir, g + TRACE * k + bend, state, targets);
            }
            // A jumper starts at a free hole that holds no other jumper end.
            let in_tree = self.tree[h] == self.mark;
            if self.no_jumper[h] || self.jumper_end[h] == self.mark || (mode == LANDED && !in_tree)
            {
                continue;
            }
            for dir in 0..4 {
                if let Some((mid, a)) = self.fly(h, dir)
                    && let Some((to, b)) = self.fly(mid, dir)
                {
                    self.relax(
                        to * MODES + FLYING + dir,
                        g + JUMPER + a + b,
                        state,
                        targets,
                    );
                }
            }
        }
        None
    }

    fn route_net(&mut self, net: usize) -> Path {
        self.mark += 1;
        let mark = self.mark;
        let mut out = Path::default();
        let terms = std::mem::take(&mut self.terms[net]);
        // `max_by_key` returns the last maximum; the first one keeps the order natural.
        let start = (0..terms.len())
            .rev()
            .max_by_key(|t| terms[*t].len())
            .unwrap_or(0);
        let mut tree: Vec<usize> = Vec::new();
        for &h in &terms[start] {
            self.tree[h] = mark;
            tree.push(h);
        }
        let mut open: Vec<usize> = (0..terms.len()).filter(|t| *t != start).collect();
        while !open.is_empty() {
            let targets: Vec<usize> = open.iter().flat_map(|t| &terms[*t]).copied().collect();
            for &t in &targets {
                self.target[t] = mark;
            }
            let reached = match self.search(net, &tree, &targets) {
                Some(path) => {
                    self.take_path(&path, &mut tree, &mut out);
                    path[path.len() - 1].0
                }
                None => {
                    let (_, a, b) = tree
                        .iter()
                        .flat_map(|a| targets.iter().map(move |b| (*a, *b)))
                        .map(|(a, b)| {
                            let (p, q) = (self.hole(a), self.hole(b));
                            ((p.col - q.col).pow(2) + (p.row - q.row).pow(2), a, b)
                        })
                        .min()
                        .expect("both ends have pads");
                    out.links.push(Link::Under(self.hole(a), self.hole(b)));
                    b
                }
            };
            let at = open
                .iter()
                .position(|t| terms[*t].contains(&reached))
                .expect("the search ends at an open terminal");
            for &h in &terms[open.remove(at)] {
                self.target[h] = 0;
                self.tree[h] = mark;
                tree.push(h);
            }
        }
        self.terms[net] = terms;
        out
    }

    /// Turn a found path into links and add its holes to the tree.
    fn take_path(&mut self, path: &[(usize, usize)], tree: &mut Vec<usize>, out: &mut Path) {
        let mark = self.mark;
        let mut trace = vec![self.hole(path[0].0)];
        let mut k = 1;
        while k < path.len() {
            let (h, mode) = path[k];
            if mode < LANDED {
                trace.push(self.hole(h));
                k += 1;
            } else {
                // flying: the jumper runs from the previous hole to where it lands
                let from = path[k - 1].0;
                let dir = mode - FLYING;
                while path[k].1 != LANDED {
                    k += 1;
                }
                let to = path[k].0;
                k += 1;
                if trace.len() > 1 {
                    out.links.push(Link::Trace(std::mem::take(&mut trace)));
                }
                out.links.push(Link::Jumper(self.hole(from), self.hole(to)));
                self.jumper_end[from] = mark;
                self.jumper_end[to] = mark;
                let mut at = from;
                while at != to {
                    let e = self.edge(at, dir);
                    self.own_edge[e] = mark;
                    out.edges.push(e);
                    at = self.step(at, dir).expect("the jumper was on the board");
                }
                trace = vec![self.hole(to)];
            }
            let h = path[k - 1].0;
            if self.tree[h] != mark && self.pad[h] == PadAt::None {
                self.tree[h] = mark;
                tree.push(h);
                out.holes.push(h);
            }
        }
        if trace.len() > 1 {
            out.links.push(Link::Trace(trace));
        }
    }

    fn occupy(&mut self, path: &Path) {
        for &h in &path.holes {
            self.hole_use[h] += 1;
        }
        for &e in &path.edges {
            self.edge_use[e] += 1;
        }
    }

    fn release(&mut self, path: &Path) {
        for &h in &path.holes {
            self.hole_use[h] -= 1;
        }
        for &e in &path.edges {
            self.edge_use[e] -= 1;
        }
    }

    fn shares(&self, path: &Path) -> bool {
        path.holes.iter().any(|h| self.hole_use[*h] > 1)
            || path.edges.iter().any(|e| self.edge_use[*e] > 1)
    }

    /// Raise the price of everything used twice. False when nothing is.
    fn learn(&mut self) -> bool {
        let mut any = false;
        for (used, history) in self
            .hole_use
            .iter()
            .zip(&mut self.hole_history)
            .chain(self.edge_use.iter().zip(&mut self.edge_history))
        {
            if *used > 1 {
                *history += 1.0;
                any = true;
            }
        }
        any
    }

    /// Spanning-tree length of a net's terminals (closest pads, Manhattan).
    fn span(&self, net: usize) -> i32 {
        let terms = &self.terms[net];
        let far = |a: &[usize], b: &[usize]| {
            a.iter()
                .flat_map(|p| b.iter().map(move |q| (self.hole(*p), self.hole(*q))))
                .map(|(p, q)| (p.col - q.col).abs() + (p.row - q.row).abs())
                .min()
                .unwrap_or(0)
        };
        let mut best: Vec<i32> = terms.iter().map(|t| far(&terms[0], t)).collect();
        let mut open: Vec<usize> = (1..terms.len()).collect();
        let mut total = 0;
        while let Some(k) = (0..open.len()).min_by_key(|k| best[open[*k]]) {
            let t = open.swap_remove(k);
            total += best[t];
            for &o in &open {
                best[o] = best[o].min(far(&terms[t], &terms[o]));
            }
        }
        total
    }
}

fn index(board: Board, h: Hole) -> usize {
    (h.row * board.cols + h.col) as usize
}

pub fn route(board: Board, items: &[Item], placed: &[Placed], nets: &[Net]) -> Routing {
    route_within(board, items, placed, nets, f64::INFINITY).expect("there is no limit")
}

/// Like `route`, but gives up as soon as the wiring looks like more work than `limit`.
pub fn route_within(
    board: Board,
    items: &[Item],
    placed: &[Placed],
    nets: &[Net],
    limit: f64,
) -> Option<Routing> {
    let mut r = Router::new(board, items, placed, nets);
    let total = |paths: &[Path]| -> f64 { paths.iter().map(Path::work).sum() };
    let mut order: Vec<usize> = (0..nets.len()).collect();
    order.sort_by_key(|n| (r.span(*n), *n));
    let mut paths: Vec<Path> = nets.iter().map(|_| Path::default()).collect();
    // Every net on its own first: together they rarely take less than that.
    for &n in &order {
        paths[n] = r.route_net(n);
    }
    for p in &paths {
        r.occupy(p);
    }
    let mut clean = false;
    for _ in 0..ROUNDS {
        if total(&paths) > limit {
            return None;
        }
        if !r.learn() {
            clean = true;
            break;
        }
        r.present *= 1.6;
        for &n in &order {
            if r.shares(&paths[n]) {
                r.release(&paths[n]);
                paths[n] = r.route_net(n);
                r.occupy(&paths[n]);
            }
        }
    }
    if !clean {
        // Those still sharing are laid one after the other around everything else.
        let again: Vec<usize> = order
            .iter()
            .copied()
            .filter(|n| r.shares(&paths[*n]))
            .collect();
        for &n in &again {
            r.release(&paths[n]);
        }
        r.hard = true;
        for n in again {
            paths[n] = r.route_net(n);
            r.occupy(&paths[n]);
        }
    }
    // The bargaining leaves detours whose reason is gone: relay each net around the others.
    r.hard = true;
    let mut better = true;
    while better {
        better = false;
        for &n in &order {
            r.release(&paths[n]);
            let path = r.route_net(n);
            if path.work() < paths[n].work() - 1e-9 {
                paths[n] = path;
                better = true;
            }
            r.occupy(&paths[n]);
        }
    }
    if total(&paths) > limit {
        return None;
    }
    let links: Vec<(usize, Link)> = paths
        .into_iter()
        .enumerate()
        .flat_map(|(n, p)| p.links.into_iter().map(move |l| (n, l)))
        .collect();
    let work = links.iter().map(|(_, l)| l.work()).sum();
    Some(Routing { links, work })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::perf::check::verify;
    use crate::perf::footprint::{Footprint, Pad, Rect};

    /// One-pad parts at the given holes; equal net numbers belong together.
    pub fn dots(at: &[(i32, i32, Option<usize>)]) -> (Vec<Item>, Vec<Placed>, Vec<Net>) {
        let mut nets: Vec<Net> = Vec::new();
        let mut items = Vec::new();
        let mut placed = Vec::new();
        for (i, &(col, row, net)) in at.iter().enumerate() {
            if let Some(n) = net {
                while nets.len() <= n {
                    nets.push(Net {
                        name: format!("n{}", nets.len()),
                        color: "red".into(),
                        terms: Vec::new(),
                        pins: Vec::new(),
                    });
                }
                nets[n].terms.push((i, 0));
            }
            items.push(Item {
                id: format!("p{i}"),
                part: i,
                module: format!("p{i}"),
                title: String::new(),
                mount: Mount::Direct,
                variants: vec![Footprint {
                    pads: vec![Pad {
                        group: 0,
                        label: "1".into(),
                        net,
                        x: 0,
                        y: 0,
                    }],
                    body: Rect {
                        x1: -0.4,
                        y1: -0.4,
                        x2: 0.4,
                        y2: 0.4,
                    },
                }],
                usb: Vec::new(),
                height: 1,
            });
            placed.push(Placed {
                item: i,
                variant: 0,
                rot: 0,
                col,
                row,
            });
        }
        (items, placed, nets)
    }

    #[test]
    fn crossing_nets_close_without_a_short() {
        let board = Board { cols: 7, rows: 7 };
        // The pads sit on opposite edges, so one net has to jump over the other.
        let (items, placed, nets) = dots(&[
            (0, 3, Some(0)),
            (6, 3, Some(0)),
            (3, 0, Some(1)),
            (3, 6, Some(1)),
        ]);
        let r = route(board, &items, &placed, &nets);
        assert_eq!(
            verify(board, &items, &placed, &nets, &r),
            Vec::<String>::new()
        );
        assert_eq!(r.under_wires(), 0);
        assert!(r.links.iter().any(|(_, l)| matches!(l, Link::Jumper(..))));
    }

    #[test]
    fn a_boxed_in_pad_gets_an_under_wire() {
        let board = Board { cols: 7, rows: 7 };
        let (items, placed, nets) = dots(&[
            (3, 3, Some(0)),
            (0, 0, Some(0)),
            (2, 3, None),
            (4, 3, None),
            (3, 2, None),
            (3, 4, None),
        ]);
        let r = route(board, &items, &placed, &nets);
        assert_eq!(r.under_wires(), 1);
        assert_eq!(
            verify(board, &items, &placed, &nets, &r),
            Vec::<String>::new()
        );
    }

    #[test]
    fn jumpers_keep_out_of_bodies_and_off_pads() {
        // A wall of unconnected pads with one gap in line with the only free crossing.
        let board = Board { cols: 7, rows: 5 };
        let (items, placed, nets) = dots(&[
            (0, 0, Some(0)),
            (6, 4, Some(0)),
            (3, 0, None),
            (3, 1, None),
            (3, 2, None),
            (3, 4, None),
        ]);
        let r = route(board, &items, &placed, &nets);
        assert_eq!(
            verify(board, &items, &placed, &nets, &r),
            Vec::<String>::new()
        );
        assert!(r.links.iter().all(|(_, l)| matches!(l, Link::Trace(_))));
    }
}
