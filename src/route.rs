// Geometry helpers: rotation, wire routing (Wokwi mini-language), layout checks.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::parts::{BBox, Pt, Source};
use crate::render::{Part, Wire};
use crate::util::{fmt_num, js_round, js_string, round2};

pub fn rotate_point(x: f64, y: f64, w: f64, h: f64, deg: f64) -> Pt {
    if deg == 0.0 || deg.is_nan() {
        return Pt { x, y };
    }
    let r = (deg * std::f64::consts::PI) / 180.0;
    let (cx, cy) = (w / 2.0, h / 2.0);
    let (dx, dy) = (x - cx, y - cy);
    Pt {
        x: cx + dx * r.cos() - dy * r.sin(),
        y: cy + dx * r.sin() + dy * r.cos(),
    }
}

/// Axis-aligned box of a part after rotation (about its centre), in diagram coordinates.
pub fn part_box(left: f64, top: f64, w: f64, h: f64, rotate: f64) -> BBox {
    let corners =
        [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| rotate_point(x, y, w, h, rotate));
    let xs = corners.map(|c| c.x + left);
    let ys = corners.map(|c| c.y + top);
    BBox {
        x1: xs.into_iter().fold(f64::INFINITY, f64::min),
        y1: ys.into_iter().fold(f64::INFINITY, f64::min),
        x2: xs.into_iter().fold(f64::NEG_INFINITY, f64::max),
        y2: ys.into_iter().fold(f64::NEG_INFINITY, f64::max),
    }
}

pub fn pin_position(p: &Part, x: f64, y: f64) -> Pt {
    let r = rotate_point(x, y, p.w, p.h, p.rotate);
    Pt {
        x: round2(r.x + p.left),
        y: round2(r.y + p.top),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Axis {
    H,
    V,
}

fn parse_step(s: &str) -> Option<(Axis, f64)> {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^([hv])\s*(-?[0-9]+(?:\.[0-9]+)?)$").unwrap());
    let m = RE.captures(s.trim())?;
    let axis = if &m[1] == "h" { Axis::H } else { Axis::V };
    Some((axis, m[2].parse().ok()?))
}

fn walk(c: Pt, (axis, d): (Axis, f64)) -> Pt {
    match axis {
        Axis::H => Pt { x: c.x + d, y: c.y },
        Axis::V => Pt { x: c.x, y: c.y + d },
    }
}

/// Build the polyline for a wire. Mirrors Wokwi: steps before "*" walk from the source pin,
/// steps after "*" walk (in reverse order) from the target pin, and the two loose ends are
/// joined with one horizontal + one vertical segment.
pub fn route_wire(a: Pt, b: Pt, steps: &[Value]) -> (Vec<Pt>, Vec<String>) {
    let mut errors = Vec::new();
    let is_star = |s: &Value| s.as_str() == Some("*");
    let star = steps.iter().position(is_star);
    if steps.iter().filter(|s| is_star(s)).count() > 1 {
        errors.push(r#""*" may appear only once"#.to_string());
    }
    let parse = |s: &Value| {
        let raw = js_string(s);
        let st = parse_step(&raw);
        (raw, st)
    };
    let head: Vec<_> = match star {
        Some(i) => &steps[..i],
        None => steps,
    }
    .iter()
    .map(parse)
    .collect();
    let tail: Vec<_> = match star {
        Some(i) => &steps[i + 1..],
        None => &[],
    }
    .iter()
    .map(parse)
    .collect();
    for (raw, st) in head.iter().chain(&tail) {
        if st.is_none() {
            errors.push(format!(r#"bad step "{raw}" (use "h<px>" or "v<px>")"#));
        }
    }

    let mut pts = vec![a];
    let mut last_head = None;
    for st in head.iter().filter_map(|(_, st)| *st) {
        pts.push(walk(*pts.last().unwrap(), st));
        last_head = Some(st.0);
    }
    let mut back = vec![b];
    let mut last_tail = None;
    for st in tail.iter().rev().filter_map(|(_, st)| *st) {
        back.push(walk(*back.last().unwrap(), st));
        last_tail = Some(st.0);
    }
    let p = *pts.last().unwrap();
    let q = *back.last().unwrap();
    if (p.x - q.x).abs() > 0.01 && (p.y - q.y).abs() > 0.01 {
        // Alternate direction with the previous head segment; otherwise pick the direction
        // that lets the tail side arrive perpendicular to its own last segment.
        let first = match (last_head, last_tail) {
            (Some(Axis::H), _) => Axis::V,
            (Some(Axis::V), _) => Axis::H,
            (None, Some(t)) => t,
            (None, None) => Axis::H,
        };
        pts.push(if first == Axis::H {
            Pt { x: q.x, y: p.y }
        } else {
            Pt { x: p.x, y: q.y }
        });
    }
    let all = pts.into_iter().chain(back.into_iter().rev()).map(|pt| Pt {
        x: round2(pt.x),
        y: round2(pt.y),
    });
    // drop zero-length and merge collinear points
    let mut out: Vec<Pt> = Vec::new();
    for pt in all {
        if let Some(l) = out.last()
            && (l.x - pt.x).abs() < 0.01
            && (l.y - pt.y).abs() < 0.01
        {
            continue;
        }
        out.push(pt);
        while out.len() >= 3 {
            let n = out.len();
            let (u, v, w) = (out[n - 3], out[n - 2], out[n - 1]);
            let col = ((u.x - v.x).abs() < 0.01 && (v.x - w.x).abs() < 0.01)
                || ((u.y - v.y).abs() < 0.01 && (v.y - w.y).abs() < 0.01);
            if !col {
                break;
            }
            out.remove(n - 2);
        }
    }
    (out, errors)
}

fn inside(x: f64, y: f64, b: &BBox, m: f64) -> bool {
    x > b.x1 + m && x < b.x2 - m && y > b.y1 + m && y < b.y2 - m
}

struct Sample {
    x: f64,
    y: f64,
    d: f64,
}

/// Sample a polyline every `step` px, keeping the distance travelled from the start.
fn sample(points: &[Pt], step: f64) -> (Vec<Sample>, f64) {
    let mut out = Vec::new();
    let mut dist = 0.0;
    for seg in points.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let len = (b.x - a.x).hypot(b.y - a.y);
        let n = (len / step).ceil().max(1.0) as usize;
        for k in 0..n {
            let t = k as f64 / n as f64;
            out.push(Sample {
                x: a.x + (b.x - a.x) * t,
                y: a.y + (b.y - a.y) * t,
                d: dist + len * t,
            });
        }
        dist += len;
    }
    if let Some(last) = points.last() {
        out.push(Sample {
            x: last.x,
            y: last.y,
            d: dist,
        });
    }
    (out, dist)
}

/// Readability checks. Returns warning strings.
///  - parts overlapping each other (breadboards excluded)
///  - wires running across the body of a part
///  - different wires sharing the same track (collinear overlap)
pub fn check_layout(parts: &[Part], wires: &[Wire]) -> Vec<String> {
    let mut warnings = Vec::new();
    let solid: Vec<&Part> = parts
        .iter()
        .filter(|p| !p.hide && !p.is_breadboard && p.source != Source::Text)
        .collect();
    for i in 0..solid.len() {
        for j in i + 1..solid.len() {
            let (a, b) = (&solid[i].bbox, &solid[j].bbox);
            let ox = a.x2.min(b.x2) - a.x1.max(b.x1);
            let oy = a.y2.min(b.y2) - a.y1.max(b.y1);
            if ox > 2.0 && oy > 2.0 {
                warnings.push(format!(
                    "parts overlap: {} and {} ({}x{} px)",
                    solid[i].id,
                    solid[j].id,
                    fmt_num(js_round(ox)),
                    fmt_num(js_round(oy))
                ));
            } else {
                let gap = (-ox).max(-oy);
                if gap < 12.0 && ox > -12.0 && oy > -12.0 {
                    warnings.push(format!(
                        "parts {} and {} are only {}px apart; leave 30px+ so wires can pass between them",
                        solid[i].id,
                        solid[j].id,
                        fmt_num(js_round(gap).max(0.0))
                    ));
                }
            }
        }
    }
    const GRACE: f64 = 14.0; // px of wire allowed inside the part that owns the pin
    for w in wires.iter().filter(|w| w.visible) {
        let (samples, total) = sample(&w.points, 2.0);
        for p in &solid {
            let own = p.id == w.from.part || p.id == w.to.part;
            let (mut run, mut worst) = (0.0f64, 0.0f64);
            for s in &samples {
                let near_own_pin = own
                    && ((p.id == w.from.part && s.d < GRACE)
                        || (p.id == w.to.part && total - s.d < GRACE));
                if inside(s.x, s.y, &p.bbox, 2.0) && !near_own_pin {
                    run += 2.0;
                    worst = worst.max(run);
                } else {
                    run = 0.0;
                }
            }
            if worst >= 8.0 {
                warnings.push(format!(
                    "wire {} runs across part {} ({}px inside its outline)",
                    w.label,
                    p.id,
                    fmt_num(worst)
                ));
            }
        }
    }
    struct Seg {
        wi: usize,
        a: Pt,
        b: Pt,
    }
    let mut segs = Vec::new();
    for (wi, w) in wires.iter().enumerate().filter(|(_, w)| w.visible) {
        for s in w.points.windows(2) {
            segs.push(Seg {
                wi,
                a: s[0],
                b: s[1],
            });
        }
    }
    let mut reported = HashSet::new();
    for i in 0..segs.len() {
        for j in i + 1..segs.len() {
            let (s, t) = (&segs[i], &segs[j]);
            if s.wi == t.wi {
                continue;
            }
            let (w1, w2) = (&wires[s.wi], &wires[t.wi]);
            let shared = [&w1.from.key, &w1.to.key]
                .iter()
                .any(|k| **k == w2.from.key || **k == w2.to.key);
            if shared {
                continue;
            }
            let mut overlap = 0.0;
            if (s.a.y - s.b.y).abs() < 0.5
                && (t.a.y - t.b.y).abs() < 0.5
                && (s.a.y - t.a.y).abs() < 2.0
            {
                overlap =
                    s.a.x.max(s.b.x).min(t.a.x.max(t.b.x)) - s.a.x.min(s.b.x).max(t.a.x.min(t.b.x));
            } else if (s.a.x - s.b.x).abs() < 0.5
                && (t.a.x - t.b.x).abs() < 0.5
                && (s.a.x - t.a.x).abs() < 2.0
            {
                overlap =
                    s.a.y.max(s.b.y).min(t.a.y.max(t.b.y)) - s.a.y.min(s.b.y).max(t.a.y.min(t.b.y));
            }
            if overlap > 4.0 && reported.insert((s.wi, t.wi)) {
                warnings.push(format!(
                    "wires {} and {} share a track for {}px (move one of them a few px)",
                    w1.label,
                    w2.label,
                    fmt_num(js_round(overlap))
                ));
            }
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(s: &[&str]) -> Vec<Value> {
        s.iter().map(|v| Value::from(*v)).collect()
    }

    #[test]
    fn documented_example() {
        let (pts, errors) = route_wire(
            Pt { x: 0.0, y: 0.0 },
            Pt { x: 100.0, y: 50.0 },
            &steps(&["v-20", "h60", "*", "v15"]),
        );
        assert!(errors.is_empty(), "{errors:?}");
        let want = [
            (0.0, 0.0),
            (0.0, -20.0),
            (60.0, -20.0),
            (60.0, 65.0),
            (100.0, 65.0),
            (100.0, 50.0),
        ];
        assert_eq!(pts, want.map(|(x, y)| Pt { x, y }));
    }

    #[test]
    fn step_errors() {
        let (a, b) = (Pt { x: 0.0, y: 0.0 }, Pt { x: 10.0, y: 10.0 });
        let (_, e) = route_wire(a, b, &steps(&["*", "*"]));
        assert!(
            e.iter().any(|m| m.contains(r#""*" may appear only once"#)),
            "{e:?}"
        );
        let (_, e) = route_wire(a, b, &steps(&["x5"]));
        assert!(
            e.iter()
                .any(|m| m.contains(r#"bad step "x5" (use "h<px>" or "v<px>")"#)),
            "{e:?}"
        );
    }
}
