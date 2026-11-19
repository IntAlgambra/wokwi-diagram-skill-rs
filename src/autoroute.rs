// Orthogonal auto-router. Produces Wokwi wire steps (["v-10","h40",...]) for connections
// whose steps are empty. Wires leave each pin perpendicular to the nearest edge of its
// part, avoid part bodies, avoid sharing tracks with already-routed wires, and prefer
// few bends. A* over a sparse grid built from pin, part-edge and channel coordinates.

use std::collections::HashMap;

use crate::parts::{Pin, Pt, Source};
use crate::render::{End, Part, Wire};
use crate::util::{fmt_num, js_round, round2};

const BEND: f64 = 30.0; // cost of a 90-degree turn
const THROUGH_PART: f64 = 4000.0; // cost of a segment crossing a part body
const SHARE_TRACK: f64 = 600.0; // cost of running on top of another wire
const CROSS_WIRE: f64 = 6.0; // cost of crossing another wire
const CLEAR: f64 = 10.0; // keep-out margin around parts
const LANE: f64 = 7.0; // spacing between parallel wires

/// Index into astar's `dirList = [up, down, left, right, null]`.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Dir {
    Up = 0,
    Down = 1,
    Left = 2,
    Right = 3,
}

impl Dir {
    fn delta(self) -> (f64, f64) {
        match self {
            Dir::Up => (0.0, -1.0),
            Dir::Down => (0.0, 1.0),
            Dir::Left => (-1.0, 0.0),
            Dir::Right => (1.0, 0.0),
        }
    }
    fn opposite(self) -> Dir {
        match self {
            Dir::Up => Dir::Down,
            Dir::Down => Dir::Up,
            Dir::Left => Dir::Right,
            Dir::Right => Dir::Left,
        }
    }
    fn from_index(i: usize) -> Option<Dir> {
        [Dir::Up, Dir::Down, Dir::Left, Dir::Right].get(i).copied()
    }
}

/// Outward direction for a pin: perpendicular to the nearest edge of the (unrotated) part.
fn exit_direction(part: &Part, pin: &Pin) -> Option<Dir> {
    if part.is_breadboard {
        return None;
    }
    let d = [
        (Dir::Left, pin.x),
        (Dir::Right, part.w - pin.x),
        (Dir::Up, pin.y),
        (Dir::Down, part.h - pin.y),
    ];
    let best = d
        .into_iter()
        .reduce(|a, b| if a.1 <= b.1 { a } else { b })
        .unwrap()
        .0;
    // rotate the direction with the part (nearest multiple of 90 degrees)
    let turns = ((js_round(part.rotate / 90.0) % 4.0) + 4.0) % 4.0;
    let order = [Dir::Up, Dir::Right, Dir::Down, Dir::Left];
    let i = order.iter().position(|o| *o == best).unwrap();
    Some(order[(i + turns as usize) % 4])
}

#[derive(Clone, Copy)]
struct Obox {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

struct Obstacle<'a> {
    id: &'a str,
    b: Obox,
}

#[derive(Clone, Copy)]
struct Seg {
    a: Pt,
    b: Pt,
}

fn seg_hits_box(a: Pt, b: Pt, bx: &Obox) -> f64 {
    if a.y == b.y {
        if !(a.y > bx.y1 && a.y < bx.y2) {
            return 0.0;
        }
        let lo = a.x.min(b.x).max(bx.x1);
        let hi = a.x.max(b.x).min(bx.x2);
        return if hi > lo { hi - lo } else { 0.0 };
    }
    if !(a.x > bx.x1 && a.x < bx.x2) {
        return 0.0;
    }
    let lo = a.y.min(b.y).max(bx.y1);
    let hi = a.y.max(b.y).min(bx.y2);
    if hi > lo { hi - lo } else { 0.0 }
}

fn seg_share(a: Pt, b: Pt, s: &Seg) -> f64 {
    // overlap length of collinear axis-aligned segments (within 2px)
    if a.y == b.y && s.a.y == s.b.y && (a.y - s.a.y).abs() < LANE - 1.0 {
        return f64::max(
            0.0,
            a.x.max(b.x).min(s.a.x.max(s.b.x)) - a.x.min(b.x).max(s.a.x.min(s.b.x)),
        );
    }
    if a.x == b.x && s.a.x == s.b.x && (a.x - s.a.x).abs() < LANE - 1.0 {
        return f64::max(
            0.0,
            a.y.max(b.y).min(s.a.y.max(s.b.y)) - a.y.min(b.y).max(s.a.y.min(s.b.y)),
        );
    }
    0.0
}

fn seg_cross(a: Pt, b: Pt, s: &Seg) -> bool {
    let h1 = a.y == b.y;
    let h2 = s.a.y == s.b.y;
    if h1 == h2 {
        return false;
    }
    let (hh, vv) = if h1 {
        ([a, b], [s.a, s.b])
    } else {
        ([s.a, s.b], [a, b])
    };
    let (y, x) = (hh[0].y, vv[0].x);
    x > hh[0].x.min(hh[1].x)
        && x < hh[0].x.max(hh[1].x)
        && y > vv[0].y.min(vv[1].y)
        && y < vv[0].y.max(vv[1].y)
}

#[derive(Clone, Copy)]
struct Node {
    x: usize,
    y: usize,
    d: usize,
    g: f64,
    f: f64,
    k: usize,
}

/// Binary heap with the exact tie-breaking of the JS original (routes depend on it).
struct Heap {
    a: Vec<Node>,
}

impl Heap {
    fn push(&mut self, x: Node) {
        let a = &mut self.a;
        a.push(x);
        let mut i = a.len() - 1;
        while i > 0 {
            let p = (i - 1) >> 1;
            if a[p].f <= a[i].f {
                break;
            }
            a.swap(p, i);
            i = p;
        }
    }
    fn pop(&mut self) -> Option<Node> {
        let a = &mut self.a;
        let last = a.pop()?;
        if a.is_empty() {
            return Some(last);
        }
        let top = std::mem::replace(&mut a[0], last);
        let mut i = 0;
        loop {
            let l = 2 * i + 1;
            let r = l + 1;
            let mut m = i;
            if l < a.len() && a[l].f < a[m].f {
                m = l;
            }
            if r < a.len() && a[r].f < a[m].f {
                m = r;
            }
            if m == i {
                break;
            }
            a.swap(m, i);
            i = m;
        }
        Some(top)
    }
}

#[allow(clippy::too_many_arguments)]
fn astar(
    p: Pt,
    start_dir: Option<Dir>,
    q: Pt,
    end_dir: Option<Dir>,
    xs: &[f64],
    ys: &[f64],
    obstacles: &[Obstacle],
    routed: &[Seg],
) -> Option<Vec<Pt>> {
    let idx = |v: &[f64], x: f64| v.iter().position(|e| *e == x);
    let (sx, sy, tx, ty) = (idx(xs, p.x)?, idx(ys, p.y)?, idx(xs, q.x), idx(ys, q.y));
    let ny_len = ys.len();
    let key = |x: usize, y: usize, d: usize| (x * ny_len + y) * 5 + d;
    let h = |x: usize, y: usize| (xs[x] - q.x).abs() + (ys[y] - q.y).abs();
    let mut open = Heap { a: Vec::new() };
    let mut best: HashMap<usize, f64> = HashMap::new();
    let mut prev: HashMap<usize, usize> = HashMap::new();
    let d0 = start_dir.map_or(4, |d| d as usize);
    let k0 = key(sx, sy, d0);
    best.insert(k0, 0.0);
    open.push(Node {
        x: sx,
        y: sy,
        d: d0,
        g: 0.0,
        f: h(sx, sy),
        k: k0,
    });
    let want = end_dir.map(Dir::opposite);
    while let Some(cur) = open.pop() {
        if cur.g > best.get(&cur.k).copied().unwrap_or(f64::INFINITY) {
            continue;
        }
        if Some(cur.x) == tx && Some(cur.y) == ty {
            // arrival direction must point toward the target pin (opposite of its exit)
            let mut pts = Vec::new();
            let mut k = cur.k;
            loop {
                let n = k / 5;
                let (y, x) = (n % ny_len, n / ny_len);
                pts.push(Pt { x: xs[x], y: ys[y] });
                match prev.get(&k) {
                    Some(&pk) => k = pk,
                    None => break,
                }
            }
            pts.reverse();
            return Some(pts);
        }
        let cur_dir = Dir::from_index(cur.d);
        for dn in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
            let (dx, dy) = dn.delta();
            if let Some(cd) = cur_dir {
                let (cx, cy) = cd.delta();
                if cx == -dx && cy == -dy {
                    continue; // no U-turns
                }
            }
            let nx = cur.x as isize + dx as isize;
            let ny = cur.y as isize + dy as isize;
            if nx < 0 || ny < 0 || nx as usize >= xs.len() || ny as usize >= ys.len() {
                continue;
            }
            let (nx, ny) = (nx as usize, ny as usize);
            let a = Pt {
                x: xs[cur.x],
                y: ys[cur.y],
            };
            let b = Pt {
                x: xs[nx],
                y: ys[ny],
            };
            let mut c = (b.x - a.x).abs() + (b.y - a.y).abs();
            if cur_dir.is_some_and(|cd| cd != dn) {
                c += BEND;
            }
            for o in obstacles {
                let hit = seg_hits_box(a, b, &o.b);
                if hit != 0.0 {
                    c += THROUGH_PART + hit * 10.0;
                }
            }
            for s in routed {
                let sh = seg_share(a, b, s);
                if sh > 0.5 {
                    c += SHARE_TRACK + sh * 5.0;
                } else if seg_cross(a, b, s) {
                    c += CROSS_WIRE;
                }
            }
            if Some(nx) == tx && Some(ny) == ty && want.is_some_and(|w| w != dn) {
                c += BEND * 2.0;
            }
            let nd = dn as usize;
            let nk = key(nx, ny, nd);
            let g = cur.g + c;
            if g < best.get(&nk).copied().unwrap_or(f64::INFINITY) {
                best.insert(nk, g);
                prev.insert(nk, cur.k);
                open.push(Node {
                    x: nx,
                    y: ny,
                    d: nd,
                    g,
                    f: g + h(nx, ny),
                    k: nk,
                });
            }
        }
    }
    None
}

const GRACE: f64 = 16.0; // px of wire allowed inside the part that owns the pin

/// Full cost of a pin-to-pin polyline, comparable between candidate routes.
fn path_cost(pts: &[Pt], w: &Wire, obstacles: &[Obstacle], routed: &[Seg]) -> f64 {
    let mut cost = 0.0;
    let mut dist = 0.0;
    let total = pts.windows(2).fold(0.0, |t, s| {
        t + (s[1].x - s[0].x).abs() + (s[1].y - s[0].y).abs()
    });
    for (i, s) in pts.windows(2).enumerate() {
        let (a, b) = (s[0], s[1]);
        let len = (b.x - a.x).abs() + (b.y - a.y).abs();
        cost += len;
        if i > 0 {
            cost += BEND;
        }
        // sample for part bodies, honouring the grace zone at the wire's own pins
        let n = (len / 2.0).ceil().max(1.0) as usize;
        let mut hits: Vec<(&str, f64)> = Vec::new(); // insertion-ordered, like a JS Map
        for k in 0..n {
            let t = (k as f64 + 0.5) / n as f64;
            let x = a.x + (b.x - a.x) * t;
            let y = a.y + (b.y - a.y) * t;
            let d = dist + len * t;
            for o in obstacles {
                let o_b = &o.b;
                let inner = Obox {
                    x1: o_b.x1 + CLEAR - 2.0,
                    y1: o_b.y1 + CLEAR - 2.0,
                    x2: o_b.x2 - CLEAR + 2.0,
                    y2: o_b.y2 - CLEAR + 2.0,
                };
                if !(x > inner.x1 && x < inner.x2 && y > inner.y1 && y < inner.y2) {
                    continue;
                }
                if (o.id == w.from.part && d < GRACE) || (o.id == w.to.part && total - d < GRACE) {
                    continue;
                }
                match hits.iter_mut().find(|(id, _)| *id == o.id) {
                    Some(e) => e.1 += len / n as f64,
                    None => hits.push((o.id, len / n as f64)),
                }
            }
        }
        for (_, h) in &hits {
            cost += THROUGH_PART + h * 10.0;
        }
        for s in routed {
            let sh = seg_share(a, b, s);
            if sh > 0.5 {
                cost += SHARE_TRACK + sh * 5.0;
            } else if seg_cross(a, b, s) {
                cost += CROSS_WIRE;
            }
        }
        dist += len;
    }
    cost
}

fn simplify(full: &[Pt]) -> Vec<Pt> {
    let mut pts: Vec<Pt> = Vec::new();
    for &p in full {
        if let Some(l) = pts.last()
            && l.x == p.x
            && l.y == p.y
        {
            continue;
        }
        pts.push(p);
        while pts.len() >= 3 {
            let n = pts.len();
            let (u, v, z) = (pts[n - 3], pts[n - 2], pts[n - 1]);
            if (u.x == v.x && v.x == z.x) || (u.y == v.y && v.y == z.y) {
                pts.remove(n - 2);
            } else {
                break;
            }
        }
    }
    pts
}

fn sorted_set(mut v: Vec<f64>) -> Vec<f64> {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v.dedup();
    v
}

/// Route every wire `wires[i]` for `i` in `todo`. `parts` are measured parts with box, w, h,
/// rotate. `fixed` wires keep their steps; they are treated as existing tracks.
/// Returns `(wire index, steps)` in routing order.
pub fn autoroute(
    parts: &[Part],
    wires: &[Wire],
    todo: &[usize],
    fixed: &[usize],
) -> Vec<(usize, Vec<String>)> {
    let solid: Vec<&Part> = parts
        .iter()
        .filter(|p| !p.hide && !p.is_breadboard && p.source != Source::Text)
        .collect();
    let obstacles: Vec<Obstacle> = solid
        .iter()
        .map(|p| Obstacle {
            id: &p.id,
            b: Obox {
                x1: p.bbox.x1 - CLEAR + 1.0,
                y1: p.bbox.y1 - CLEAR + 1.0,
                x2: p.bbox.x2 + CLEAR - 1.0,
                y2: p.bbox.y2 + CLEAR - 1.0,
            },
        })
        .collect();
    let mut routed: Vec<Seg> = Vec::new();
    for &wi in fixed {
        for s in wires[wi].points.windows(2) {
            routed.push(Seg { a: s[0], b: s[1] });
        }
    }

    let fold = |init: f64, f: fn(f64, f64) -> f64, get: fn(&Part) -> f64| {
        solid.iter().map(|p| get(p)).fold(init, f)
    };
    let bounds = Obox {
        x1: fold(f64::INFINITY, f64::min, |p| p.bbox.x1) - 60.0,
        y1: fold(f64::INFINITY, f64::min, |p| p.bbox.y1) - 60.0,
        x2: fold(f64::NEG_INFINITY, f64::max, |p| p.bbox.x2) + 60.0,
        y2: fold(f64::NEG_INFINITY, f64::max, |p| p.bbox.y2) + 60.0,
    };

    struct Ep<'a> {
        e: &'a End,
        part: &'a Part,
        ex: Option<Dir>,
    }
    let ends = |wi: usize| -> [Ep; 2] {
        let w = &wires[wi];
        [&w.from, &w.to].map(|e| {
            let part = parts
                .iter()
                .find(|p| p.id == e.part)
                .expect("wire end refers to a known part");
            Ep {
                e,
                part,
                ex: exit_direction(part, &e.pin_def),
            }
        })
    };
    let manhattan =
        |w: &Wire| (w.from.pos.x - w.to.pos.x).abs() + (w.from.pos.y - w.to.pos.y).abs();

    let mut order = todo.to_vec();
    order.sort_by(|&a, &b| {
        manhattan(&wires[a])
            .partial_cmp(&manhattan(&wires[b]))
            .unwrap()
    });
    let mut result = Vec::with_capacity(order.len());
    for wi in order {
        let w = &wires[wi];
        let [ea, eb] = ends(wi);
        let stub_end = |ep: &Ep| -> Pt {
            let Some(dir) = ep.ex else { return ep.e.pos };
            let bx = &ep.part.bbox;
            let (dx, dy) = dir.delta();
            let pos = ep.e.pos;
            // distance from the pin to the outside of the keep-out zone
            let to_edge = if dx > 0.0 {
                bx.x2 - pos.x
            } else if dx < 0.0 {
                pos.x - bx.x1
            } else if dy > 0.0 {
                bx.y2 - pos.y
            } else {
                pos.y - bx.y1
            };
            let len = round2(to_edge.max(0.0) + CLEAR + 2.0);
            Pt {
                x: round2(pos.x + dx * len),
                y: round2(pos.y + dy * len),
            }
        };
        let (p, q) = (stub_end(&ea), stub_end(&eb));
        let mut xs = vec![p.x, q.x, bounds.x1, bounds.x2, round2((p.x + q.x) / 2.0)];
        let mut ys = vec![p.y, q.y, bounds.y1, bounds.y2, round2((p.y + q.y) / 2.0)];
        for o in &obstacles {
            xs.push(round2(o.b.x1 - 1.0));
            xs.push(round2(o.b.x2 + 1.0));
            ys.push(round2(o.b.y1 - 1.0));
            ys.push(round2(o.b.y2 + 1.0));
        }
        for s in &routed {
            for k in [-2.0, -1.0, 1.0, 2.0] {
                if s.a.x == s.b.x {
                    xs.push(round2(s.a.x + k * LANE));
                }
                if s.a.y == s.b.y {
                    ys.push(round2(s.a.y + k * LANE));
                }
            }
        }
        for k in [1.0, 2.0, 3.0] {
            // extra lanes beyond stub ends
            for (ep, at) in [(&ea, p), (&eb, q)] {
                if let Some(dir) = ep.ex {
                    let (dx, dy) = dir.delta();
                    if dx != 0.0 {
                        xs.push(round2(at.x + dx * k * LANE));
                    }
                    if dy != 0.0 {
                        ys.push(round2(at.y + dy * k * LANE));
                    }
                }
            }
        }
        let (xs, ys) = (sorted_set(xs), sorted_set(ys));
        let path = astar(p, ea.ex, q, eb.ex, &xs, &ys, &obstacles, &routed);
        let mut candidates: Vec<Vec<Pt>> = Vec::new();
        let (a, b) = (ea.e.pos, eb.e.pos);
        if let Some(path) = path {
            let mut full = Vec::with_capacity(path.len() + 2);
            full.push(a);
            full.extend(path);
            full.push(b);
            candidates.push(simplify(&full));
        }
        // simple direct shapes: often best when the pins already face each other
        if a.x == b.x || a.y == b.y {
            candidates.push(vec![a, b]);
        }
        candidates.push(simplify(&[a, Pt { x: b.x, y: a.y }, b]));
        candidates.push(simplify(&[a, Pt { x: a.x, y: b.y }, b]));
        let mid_y = round2((a.y + b.y) / 2.0);
        let mid_x = round2((a.x + b.x) / 2.0);
        candidates.push(simplify(&[
            a,
            Pt { x: a.x, y: mid_y },
            Pt { x: b.x, y: mid_y },
            b,
        ]));
        candidates.push(simplify(&[
            a,
            Pt { x: mid_x, y: a.y },
            Pt { x: mid_x, y: b.y },
            b,
        ]));
        let mut best = 0;
        let mut best_cost = f64::INFINITY;
        for (ci, c) in candidates.iter().enumerate() {
            let cost = path_cost(c, w, &obstacles, &routed);
            if cost < best_cost - 0.01 {
                best_cost = cost;
                best = ci;
            }
        }
        let pts = &candidates[best];
        for s in pts.windows(2) {
            routed.push(Seg { a: s[0], b: s[1] });
        }
        // steps: every segment except the last (Wokwi joins the remaining straight run)
        let mut steps = Vec::new();
        for i in 0..pts.len().saturating_sub(2) {
            let (a, b) = (pts[i], pts[i + 1]);
            if a.x != b.x {
                steps.push(format!("h{}", fmt_num(round2(b.x - a.x))));
            } else if a.y != b.y {
                steps.push(format!("v{}", fmt_num(round2(b.y - a.y))));
            }
        }
        result.push((wi, steps));
    }
    result
}
