//! Placement: simulated annealing over the positions of all parts, then routing of the best
//! candidates and a short local search on the routed score. Seeded and repeatable; the result
//! is the best layout found, not a proven optimum.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::footprint::{Item, Mount, Rect};
use super::net::Net;
use super::route::{self, Routing};
use super::{Board, Hole, Placed, STOCK};

/// `--place`: hole of the first pad and quarter turns clockwise, by item index.
pub type Pins = HashMap<usize, (Hole, u8)>;

pub struct Found {
    pub placed: Vec<Placed>,
    pub routing: Routing,
    pub score: f64,
}

const AUTO_EFFORT: usize = 8;
const CANDIDATES: usize = 12;
/// Routed changes per candidate and unit of effort.
const REFINE: usize = 15;
/// Rectangles that only touch do not overlap.
const TOUCH: f64 = 0.05;

/// splitmix64
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        ((u128::from(self.next()) * n as u128) >> 64) as usize
    }

    /// Inclusive.
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + self.below((hi - lo + 1) as usize) as i32
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// A pad with a net, relative to the first pad.
#[derive(Clone, Copy)]
struct NetPad {
    net: usize,
    dc: i32,
    dr: i32,
}

/// One footprint variant at one rotation, relative to the first pad.
struct Shape {
    pads: Vec<NetPad>,
    /// Range of `pads` per terminal of the item (`Problem::terms`).
    terms: Vec<(usize, usize)>,
    body: Rect,
    /// First-pad positions that keep it on the board: columns and rows, inclusive.
    cols: (i32, i32),
    rows: (i32, i32),
}

impl Shape {
    fn fits(&self) -> bool {
        self.cols.0 <= self.cols.1 && self.rows.0 <= self.rows.1
    }

    fn allows(&self, h: Hole) -> bool {
        h.col >= self.cols.0 && h.col <= self.cols.1 && h.row >= self.rows.0 && h.row <= self.rows.1
    }
}

/// Position of a pin header: along an edge (top, right, bottom, left), from its start.
#[derive(Clone, Copy, PartialEq)]
struct Slot {
    edge: u8,
    offset: i32,
    flip: bool,
}

#[derive(Clone)]
struct State {
    placed: Vec<Placed>,
    slots: Vec<Option<Slot>>,
}

/// New places for one part, or for two (`items.0 != items.1`).
struct Change {
    items: (usize, usize),
    placed: [Placed; 2],
    slots: [Option<Slot>; 2],
}

impl Change {
    fn one(item: usize, placed: Placed, slot: Option<Slot>) -> Change {
        Change {
            items: (item, item),
            placed: [placed; 2],
            slots: [slot; 2],
        }
    }

    /// Apply it, keeping the old places in its stead: a second call undoes the first.
    fn exchange(&mut self, s: &mut State) {
        let (i, j) = self.items;
        std::mem::swap(&mut s.placed[i], &mut self.placed[0]);
        std::mem::swap(&mut s.slots[i], &mut self.slots[0]);
        if j != i {
            std::mem::swap(&mut s.placed[j], &mut self.placed[1]);
            std::mem::swap(&mut s.slots[j], &mut self.slots[1]);
        }
    }
}

struct Problem<'a> {
    board: Board,
    items: &'a [Item],
    nets: &'a [Net],
    pins: &'a Pins,
    /// item -> variant -> rotation
    shapes: Vec<Vec<[Shape; 4]>>,
    /// Nets of each item.
    item_nets: Vec<Vec<usize>>,
    /// net -> (item, index into `Shape::terms`)
    net_terms: Vec<Vec<(usize, usize)>>,
    /// Items the search may change.
    movable: Vec<usize>,
    /// Items with a USB end.
    usb: Vec<usize>,
}

fn overlap_area(a: &Rect, b: &Rect) -> f64 {
    let w = a.x2.min(b.x2) - a.x1.max(b.x1);
    let h = a.y2.min(b.y2) - a.y1.max(b.y1);
    if w < TOUCH || h < TOUCH { 0.0 } else { w * h }
}

fn is_header(item: &Item) -> bool {
    item.mount == Mount::Cable
}

impl<'a> Problem<'a> {
    fn new(board: Board, items: &'a [Item], nets: &'a [Net], pins: &'a Pins) -> Problem<'a> {
        let mut item_nets: Vec<Vec<usize>> = vec![Vec::new(); items.len()];
        let mut item_terms: Vec<Vec<(usize, usize)>> = vec![Vec::new(); items.len()]; // (net, group)
        let mut net_terms = Vec::with_capacity(nets.len());
        for (n, net) in nets.iter().enumerate() {
            let mut list = Vec::with_capacity(net.terms.len());
            for &(item, group) in &net.terms {
                if !item_nets[item].contains(&n) {
                    item_nets[item].push(n);
                }
                list.push((item, item_terms[item].len()));
                item_terms[item].push((n, group));
            }
            net_terms.push(list);
        }
        let shapes = (0..items.len())
            .map(|i| {
                (0..items[i].variants.len())
                    .map(|v| [0, 1, 2, 3].map(|rot| shape(board, items, i, v, rot, &item_terms[i])))
                    .collect()
            })
            .collect();
        let movable = (0..items.len())
            .filter(|i| !pins.contains_key(i) || items[*i].variants.len() > 1)
            .collect();
        let usb = (0..items.len())
            .filter(|i| !items[*i].usb.is_empty())
            .collect();
        Problem {
            board,
            items,
            nets,
            pins,
            shapes,
            item_nets,
            net_terms,
            movable,
            usb,
        }
    }

    fn shape(&self, p: &Placed) -> &Shape {
        &self.shapes[p.item][p.variant][p.rot as usize]
    }

    fn body(&self, p: &Placed) -> Rect {
        let b = self.shape(p).body;
        let (c, r) = (f64::from(p.col), f64::from(p.row));
        Rect {
            x1: b.x1 + c,
            y1: b.y1 + r,
            x2: b.x2 + c,
            y2: b.y2 + r,
        }
    }

    /// Whether every part can be on this board at all, pinned ones at their place.
    fn fits(&self) -> bool {
        (0..self.items.len()).all(|i| match self.pins.get(&i) {
            Some((h, rot)) => self.shapes[i].iter().any(|v| v[*rot as usize].allows(*h)),
            None if is_header(&self.items[i]) => (0..4).any(|e| self.edge_room(i, e) >= 0),
            None => self.shapes[i].iter().flatten().any(Shape::fits),
        })
    }

    /// The largest offset of a header along an edge; negative when it is too long.
    fn edge_room(&self, item: usize, edge: u8) -> i32 {
        let along = if edge.is_multiple_of(2) {
            self.board.cols
        } else {
            self.board.rows
        };
        along - self.items[item].variants[0].pads.len() as i32
    }

    fn at_slot(&self, item: usize, s: Slot) -> Placed {
        let last = self.items[item].variants[0].pads.len() as i32 - 1;
        let first = s.offset + if s.flip { last } else { 0 };
        let (col, row) = match s.edge {
            0 => (first, 0),
            1 => (self.board.cols - 1, first),
            2 => (first, self.board.rows - 1),
            _ => (0, first),
        };
        Placed {
            item,
            variant: 0,
            rot: s.edge % 2 + if s.flip { 2 } else { 0 },
            col,
            row,
        }
    }

    fn random_slot(&self, item: usize, rng: &mut Rng) -> Slot {
        let edges: Vec<u8> = (0..4).filter(|e| self.edge_room(item, *e) >= 0).collect();
        let edge = edges[rng.below(edges.len())];
        Slot {
            edge,
            offset: rng.range(0, self.edge_room(item, edge)),
            flip: rng.below(2) == 1,
        }
    }

    fn random_state(&self, rng: &mut Rng) -> State {
        let mut placed = Vec::with_capacity(self.items.len());
        let mut slots = vec![None; self.items.len()];
        for i in 0..self.items.len() {
            if let Some(&(h, rot)) = self.pins.get(&i) {
                let ok: Vec<usize> = (0..self.shapes[i].len())
                    .filter(|v| self.shapes[i][*v][rot as usize].allows(h))
                    .collect();
                placed.push(Placed {
                    item: i,
                    variant: ok[rng.below(ok.len())],
                    rot,
                    col: h.col,
                    row: h.row,
                });
            } else if is_header(&self.items[i]) {
                let s = self.random_slot(i, rng);
                slots[i] = Some(s);
                placed.push(self.at_slot(i, s));
            } else {
                let ok: Vec<(usize, usize)> = (0..self.shapes[i].len())
                    .flat_map(|v| (0..4).map(move |r| (v, r)))
                    .filter(|(v, r)| self.shapes[i][*v][*r].fits())
                    .collect();
                let (variant, rot) = ok[rng.below(ok.len())];
                let s = &self.shapes[i][variant][rot];
                placed.push(Placed {
                    item: i,
                    variant,
                    rot: rot as u8,
                    col: rng.range(s.cols.0, s.cols.1),
                    row: rng.range(s.rows.0, s.rows.1),
                });
            }
        }
        State { placed, slots }
    }

    /// Propose a change of one or two parts, moving by at most `reach` holes; `None` for a dud.
    fn propose(&self, s: &State, reach: i32, rng: &mut Rng) -> Option<Change> {
        let i = self.movable[rng.below(self.movable.len())];
        let pick = rng.below(100);
        let mut new = s.placed[i];
        if self.pins.contains_key(&i) {
            // A pinned part keeps its hole and rotation; only its lead spacing is free.
            new.variant = rng.below(self.shapes[i].len());
            let ok = new != s.placed[i] && self.shape(&new).allows(new.hole());
            return ok.then_some(Change::one(i, new, None));
        }
        if (75..90).contains(&pick) {
            return self.swap(s, i, rng);
        }
        if let Some(slot) = s.slots[i] {
            let to = if (60..75).contains(&pick) {
                Slot {
                    flip: !slot.flip,
                    ..slot
                }
            } else if rng.below(5) == 0 {
                self.random_slot(i, rng)
            } else {
                let room = self.edge_room(i, slot.edge);
                Slot {
                    offset: (slot.offset + rng.range(-reach, reach)).clamp(0, room),
                    ..slot
                }
            };
            return (to != slot).then(|| Change::one(i, self.at_slot(i, to), Some(to)));
        }
        if (60..75).contains(&pick) {
            new.rot = rng.below(4) as u8;
        } else if pick >= 90 && self.shapes[i].len() > 1 {
            new.variant = rng.below(self.shapes[i].len());
        } else {
            new.col += rng.range(-reach, reach);
            new.row += rng.range(-reach, reach);
        }
        (self.settle(&mut new) && new != s.placed[i]).then_some(Change::one(i, new, None))
    }

    /// Move a placement to the nearest position on the board.
    fn settle(&self, p: &mut Placed) -> bool {
        let s = self.shape(p);
        if !s.fits() {
            return false;
        }
        p.col = p.col.clamp(s.cols.0, s.cols.1);
        p.row = p.row.clamp(s.rows.0, s.rows.1);
        true
    }

    fn swap(&self, s: &State, i: usize, rng: &mut Rng) -> Option<Change> {
        let header = s.slots[i].is_some();
        let free: Vec<usize> = self
            .movable
            .iter()
            .copied()
            .filter(|&j| j != i && !self.pins.contains_key(&j) && s.slots[j].is_some() == header)
            .collect();
        if free.is_empty() {
            return None;
        }
        let j = free[rng.below(free.len())];
        if let (Some(a), Some(b)) = (s.slots[i], s.slots[j]) {
            let (room_i, room_j) = (self.edge_room(i, b.edge), self.edge_room(j, a.edge));
            if room_i < 0 || room_j < 0 {
                return None;
            }
            let to_i = Slot {
                offset: b.offset.min(room_i),
                ..b
            };
            let to_j = Slot {
                offset: a.offset.min(room_j),
                ..a
            };
            return Some(Change {
                items: (i, j),
                placed: [self.at_slot(i, to_i), self.at_slot(j, to_j)],
                slots: [Some(to_i), Some(to_j)],
            });
        }
        // Exchange the body centres, so parts of different size trade places sensibly.
        let (mut a, mut b) = (s.placed[i], s.placed[j]);
        let mid = |p: &Placed| {
            let r = self.body(p);
            ((r.x1 + r.x2) / 2.0, (r.y1 + r.y2) / 2.0)
        };
        let ((ax, ay), (bx, by)) = (mid(&a), mid(&b));
        let (dc, dr) = ((bx - ax).round() as i32, (by - ay).round() as i32);
        a.col += dc;
        a.row += dr;
        b.col -= dc;
        b.row -= dr;
        (self.settle(&mut a) && self.settle(&mut b)).then_some(Change {
            items: (i, j),
            placed: [a, b],
            slots: [None, None],
        })
    }

    fn net_length(&self, net: usize, placed: &[Placed], scratch: &mut Vec<(i32, usize)>) -> i32 {
        let terms = &self.net_terms[net];
        let gap = |a: usize, b: usize| {
            let ((ia, ta), (ib, tb)) = (terms[a], terms[b]);
            let (pa, pb) = (&placed[ia], &placed[ib]);
            let (sa, sb) = (self.shape(pa), self.shape(pb));
            let (dc, dr) = (pa.col - pb.col, pa.row - pb.row);
            let mut best = i32::MAX;
            for p in &sa.pads[sa.terms[ta].0..sa.terms[ta].1] {
                for q in &sb.pads[sb.terms[tb].0..sb.terms[tb].1] {
                    let d = (p.dc - q.dc + dc).abs() + (p.dr - q.dr + dr).abs();
                    best = best.min(d);
                }
            }
            best
        };
        if terms.len() == 2 {
            return gap(0, 1);
        }
        scratch.clear();
        scratch.extend((1..terms.len()).map(|t| (gap(0, t), t)));
        let mut total = 0;
        while let Some(k) = (0..scratch.len()).min_by_key(|k| scratch[*k]) {
            let (d, t) = scratch.swap_remove(k);
            total += d;
            for o in scratch.iter_mut() {
                o.0 = o.0.min(gap(t, o.1));
            }
        }
        total
    }

    /// Adjacent pads of different nets: bridges waiting to happen, and blocked ways out.
    fn crowding(&self, a: &Placed, b: &Placed) -> i32 {
        let (ra, rb) = (self.body(a), self.body(b));
        // Pads lie inside their bodies, so distant bodies have no adjacent pads.
        if ra.x2 + 1.0 < rb.x1 || rb.x2 + 1.0 < ra.x1 || ra.y2 + 1.0 < rb.y1 || rb.y2 + 1.0 < ra.y1
        {
            return 0;
        }
        let (dc, dr) = (a.col - b.col, a.row - b.row);
        let mut n = 0;
        for p in &self.shape(a).pads {
            for q in &self.shape(b).pads {
                let d = (p.dc - q.dc + dc).abs() + (p.dr - q.dr + dr).abs();
                n += i32::from(d == 1 && p.net != q.net);
            }
        }
        n
    }

    fn usb_cost(&self, placed: &[Placed]) -> f64 {
        self.usb
            .iter()
            .map(|i| placed[*i].usb_cost(self.items, placed, self.board))
            .sum()
    }

    /// The part of the annealing cost that depends on items `i` and `j`.
    fn local_cost(
        &self,
        placed: &[Placed],
        (i, j): (usize, usize),
        weight: f64,
        scratch: &mut Vec<(i32, usize)>,
    ) -> f64 {
        let mut length = 0;
        for &n in &self.item_nets[i] {
            length += self.net_length(n, placed, scratch);
        }
        if j != i {
            for &n in &self.item_nets[j] {
                if !self.item_nets[i].contains(&n) {
                    length += self.net_length(n, placed, scratch);
                }
            }
        }
        let mut cost = f64::from(length) + self.usb_cost(placed);
        let mut crowded = 0;
        for (k, me) in [i, j].into_iter().enumerate() {
            if k == 1 && j == i {
                break;
            }
            let body = self.body(&placed[me]);
            for (o, other) in placed.iter().enumerate() {
                if o == me || (k == 1 && o == i) {
                    continue;
                }
                crowded += self.crowding(&placed[me], other);
                let area = overlap_area(&body, &self.body(other));
                if area > 0.0 {
                    cost += weight * (1.0 + area);
                }
            }
        }
        cost + 2.0 * f64::from(crowded)
    }

    fn overlaps(&self, placed: &[Placed], i: usize) -> bool {
        let body = self.body(&placed[i]);
        placed
            .iter()
            .enumerate()
            .any(|(o, p)| o != i && overlap_area(&body, &self.body(p)) > 0.0)
    }

    /// One annealing run; `None` when parts still overlap at the end.
    fn anneal(&self, rng: &mut Rng) -> Option<State> {
        let mut s = self.random_state(rng);
        let moves = (20_000 * self.items.len()).clamp(60_000, 400_000);
        let widest = f64::from(self.board.cols.max(self.board.rows)) / 2.0;
        let mut scratch = Vec::new();
        for m in 0..moves {
            if self.movable.is_empty() {
                break;
            }
            let t = m as f64 / moves as f64;
            let heat = 20.0 * (0.3f64 / 20.0).powf(t);
            let weight = 5.0 + 95.0 * t;
            let reach = ((widest * (1.0 - t)).round() as i32).max(1);
            let Some(mut change) = self.propose(&s, reach, rng) else {
                continue;
            };
            let old = self.local_cost(&s.placed, change.items, weight, &mut scratch);
            change.exchange(&mut s);
            let new = self.local_cost(&s.placed, change.items, weight, &mut scratch);
            if new > old && rng.unit() >= ((old - new) / heat).exp() {
                change.exchange(&mut s);
            }
        }
        (0..s.placed.len())
            .all(|i| !self.overlaps(&s.placed, i))
            .then_some(s)
    }

    /// Route a placement; `None` when it scores worse than `limit`.
    fn score(&self, placed: &[Placed], limit: f64) -> Option<(f64, Routing)> {
        let usb = self.usb_cost(placed);
        let routing = route::route_within(self.board, self.items, placed, self.nets, limit - usb)?;
        Some((routing.work + usb, routing))
    }

    /// A second, short annealing on the score of the routed layout.
    fn refine(&self, mut state: State, mut found: Found, steps: usize, rng: &mut Rng) -> Found {
        if self.movable.is_empty() {
            return found;
        }
        let mut now = found.score;
        for m in 0..steps {
            let heat = 15.0 * (0.3f64 / 15.0).powf(m as f64 / steps as f64);
            let Some(mut change) = self.propose(&state, 3, rng) else {
                continue;
            };
            change.exchange(&mut state);
            let (i, j) = change.items;
            if !self.overlaps(&state.placed, i) && !self.overlaps(&state.placed, j) {
                // The usual acceptance test, drawn beforehand so that routing can stop early.
                let limit = now - heat * (1.0 - rng.unit()).ln();
                if let Some((score, routing)) = self.score(&state.placed, limit) {
                    now = score;
                    if score < found.score - 1e-9 {
                        found = Found {
                            placed: state.placed.clone(),
                            routing,
                            score,
                        };
                    }
                    continue;
                }
            }
            change.exchange(&mut state);
        }
        found
    }

    fn search(&self, effort: usize, seed: u64) -> Option<Found> {
        if !self.fits() {
            return None;
        }
        let rng = |k: usize| Rng(seed.wrapping_mul(1000).wrapping_add(k as u64));
        let mut runs: Vec<(usize, State, Found)> = parallel(effort, |k| {
            let state = self.anneal(&mut rng(k))?;
            let (score, routing) = self.score(&state.placed, f64::INFINITY)?;
            let placed = state.placed.clone();
            Some((
                k,
                state,
                Found {
                    placed,
                    routing,
                    score,
                },
            ))
        })
        .into_iter()
        .flatten()
        .collect();
        runs.sort_by(|a, b| a.2.score.total_cmp(&b.2.score).then(a.0.cmp(&b.0)));
        let mut best: Vec<(usize, State, Found)> = Vec::new();
        for r in runs {
            if best.len() < CANDIDATES && best.iter().all(|b| b.1.placed != r.1.placed) {
                best.push(r);
            }
        }
        let slots: Vec<Mutex<Option<(usize, State, Found)>>> =
            best.into_iter().map(|b| Mutex::new(Some(b))).collect();
        parallel(slots.len(), |i| {
            let (k, state, found) = slots[i].lock().unwrap().take().expect("taken once");
            self.refine(state, found, REFINE * effort, &mut Rng(!rng(k).0))
        })
        .into_iter()
        .reduce(|a, b| if b.score < a.score { b } else { a })
    }
}

/// Run `job(0..n)` on all cores; results in order, whatever the number of cores.
fn parallel<T: Send>(n: usize, job: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<(usize, T)>> = Mutex::new(Vec::with_capacity(n));
    let threads = std::thread::available_parallelism()
        .map_or(1, |t| t.get())
        .min(n);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let k = next.fetch_add(1, Ordering::Relaxed);
                    if k >= n {
                        break;
                    }
                    let out = job(k);
                    done.lock().unwrap().push((k, out));
                }
            });
        }
    });
    let mut out = done.into_inner().unwrap();
    out.sort_by_key(|(k, _)| *k);
    out.into_iter().map(|(_, t)| t).collect()
}

fn shape(
    board: Board,
    items: &[Item],
    item: usize,
    variant: usize,
    rot: u8,
    terms: &[(usize, usize)],
) -> Shape {
    let p = Placed {
        item,
        variant,
        rot,
        col: 0,
        row: 0,
    };
    let all: Vec<_> = p.pads(items).collect();
    let mut pads = Vec::new();
    let mut ranges = Vec::with_capacity(terms.len());
    for (net, group) in terms {
        let from = pads.len();
        pads.extend(
            all.iter()
                .filter(|(_, q)| q.group == *group)
                .map(|(h, _)| NetPad {
                    net: *net,
                    dc: h.col,
                    dr: h.row,
                }),
        );
        ranges.push((from, pads.len()));
    }
    let body = p.body(items);
    let [left, top, right, bottom] = p.overhang(items);
    let lo = |f: fn(&Hole) -> i32| all.iter().map(|(h, _)| f(h)).min().unwrap_or(0);
    let hi = |f: fn(&Hole) -> i32| all.iter().map(|(h, _)| f(h)).max().unwrap_or(0);
    let limits = |pads: (i32, i32), body: (f64, f64), over: (f64, f64), size: i32| {
        let first = (-body.0 - over.0 - 1e-6).ceil() as i32;
        let last = (f64::from(size - 1) + over.1 - body.1 + 1e-6).floor() as i32;
        (first.max(-pads.0), last.min(size - 1 - pads.1))
    };
    Shape {
        pads,
        terms: ranges,
        body,
        cols: limits(
            (lo(|h| h.col), hi(|h| h.col)),
            (body.x1, body.x2),
            (left, right),
            board.cols,
        ),
        rows: limits(
            (lo(|h| h.row), hi(|h| h.row)),
            (body.y1, body.y2),
            (top, bottom),
            board.rows,
        ),
    }
}

/// Best layout found on this board; `None` when no legal one was found.
pub fn search(
    board: Board,
    items: &[Item],
    nets: &[Net],
    pins: &Pins,
    effort: usize,
    seed: u64,
) -> Option<Found> {
    Problem::new(board, items, nets, pins).search(effort, seed)
}

/// The smallest stock board the circuit fits on without solder-side wires, or a bigger one
/// when that saves a fifth of the work.
pub fn choose_board(items: &[Item], nets: &[Net], pins: &Pins, seed: u64) -> Option<Board> {
    let area: f64 = items
        .iter()
        .map(|it| {
            let b = it.variants[0].body;
            (b.x2 - b.x1) * (b.y2 - b.y1)
        })
        .sum();
    let mut sizes = STOCK
        .iter()
        .map(|(b, _)| *b)
        .filter(|b| area * 1.25 <= f64::from(b.cols * b.rows))
        .filter_map(|b| {
            let found = search(b, items, nets, pins, AUTO_EFFORT, seed)?;
            Some((b, found))
        });
    let mut fallback: Option<(Board, f64)> = None;
    while let Some((board, found)) = sizes.next() {
        if found.routing.under_wires() == 0 {
            return Some(match sizes.next() {
                Some((next, better)) if better.score <= 0.8 * found.score => next,
                _ => board,
            });
        }
        if fallback.is_none_or(|(_, s)| found.score < s) {
            fallback = Some((board, found.score));
        }
    }
    fallback.map(|(b, _)| b)
}

/// Why the pinned parts cannot be where `--place` puts them.
pub fn pin_errors(board: Board, items: &[Item], nets: &[Net], pins: &Pins) -> Vec<String> {
    let p = Problem::new(board, items, nets, pins);
    let mut out = Vec::new();
    // Every legal lead spacing at the pinned place.
    let mut options: Vec<(usize, Vec<Placed>)> = Vec::new();
    let mut order: Vec<_> = pins.iter().collect();
    order.sort_by_key(|(i, _)| **i);
    for (&item, &(h, rot)) in order {
        let ok: Vec<Placed> = (0..items[item].variants.len())
            .map(|variant| Placed {
                item,
                variant,
                rot,
                col: h.col,
                row: h.row,
            })
            .filter(|q| p.shape(q).allows(h))
            .collect();
        if ok.is_empty() {
            out.push(format!(
                "--place {}={}: it does not fit on the {}x{} board there",
                items[item].id,
                h.name(),
                board.cols,
                board.rows
            ));
        } else {
            options.push((item, ok));
        }
    }
    for (k, (a, pa)) in options.iter().enumerate() {
        for (b, pb) in &options[k + 1..] {
            let clash = |x: &Placed, y: &Placed| overlap_area(&p.body(x), &p.body(y)) > 0.0;
            if pa.iter().all(|x| pb.iter().all(|y| clash(x, y))) {
                out.push(format!(
                    "--place: {} overlaps {}",
                    items[*a].id, items[*b].id
                ));
            }
        }
    }
    out
}
