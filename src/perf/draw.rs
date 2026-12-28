//! The assembly picture: component side above, solder side (mirrored) below.

use super::footprint::{Item, Mount, Pad, Rect, Side};
use super::route::Link;
use super::{Board, Hole, Layout, row_name};
use crate::render::Part;
use crate::util::{esc, fmt_num, round2};

/// Pixels per hole.
const S: f64 = 18.0;
/// Room for the axis labels outside the board, and for a header's name beyond its pins.
const AXIS: f64 = 16.0;
const NAME: f64 = 18.0;
/// Board edge beyond the outer hole rows, in holes.
const RIM: f64 = 0.6;
const TITLE: f64 = 26.0;
const FOOTER: f64 = 30.0;
const HALO: &str =
    r##"stroke="#fff" stroke-width="2" paint-order="stroke" stroke-linejoin="round""##;

fn f(v: f64) -> String {
    fmt_num(round2(v))
}

/// One view of the board: maps holes to pixels.
struct Panel {
    x0: f64,
    y0: f64,
    board: Board,
    mirrored: bool,
}

impl Panel {
    fn x(&self, col: f64) -> f64 {
        let col = if self.mirrored {
            f64::from(self.board.cols - 1) - col
        } else {
            col
        };
        self.x0 + col * S
    }

    fn y(&self, row: f64) -> f64 {
        self.y0 + row * S
    }

    fn at(&self, h: Hole) -> (f64, f64) {
        (self.x(f64::from(h.col)), self.y(f64::from(h.row)))
    }

    /// x, y, width, height in px
    fn rect(&self, r: &Rect) -> (f64, f64, f64, f64) {
        let (a, b) = (self.x(r.x1), self.x(r.x2));
        (a.min(b), self.y(r.y1), (r.x2 - r.x1) * S, (r.y2 - r.y1) * S)
    }
}

fn dot(s: &mut String, (x, y): (f64, f64), r: f64, fill: &str) {
    *s += &format!(
        r#"<circle cx="{}" cy="{}" r="{}" fill="{}"/>"#,
        f(x),
        f(y),
        f(r),
        esc(fill)
    );
}

/// `turned`: the text runs upwards.
fn text(
    s: &mut String,
    (x, y): (f64, f64),
    size: f64,
    anchor: &str,
    turned: bool,
    more: &str,
    t: &str,
) {
    let rotate = if turned {
        format!(r#" transform="rotate(-90 {} {})""#, f(x), f(y))
    } else {
        String::new()
    };
    *s += &format!(
        r#"<text x="{}" y="{}" font-size="{}" text-anchor="{anchor}" dominant-baseline="central"{rotate} {more}>{}</text>"#,
        f(x),
        f(y),
        f(size),
        esc(t)
    );
}

fn polyline(s: &mut String, points: &[(f64, f64)], color: &str, width: f64, more: &str) {
    let d: Vec<String> = points
        .iter()
        .map(|(x, y)| format!("{} {}", f(*x), f(*y)))
        .collect();
    *s += &format!(
        r#"<path d="M{}" fill="none" stroke="{}" stroke-width="{}" stroke-linecap="round" stroke-linejoin="round" {more}/>"#,
        d.join("L"),
        esc(color),
        f(width)
    );
}

/// A wire with a dark casing, so light colours stay visible on the board.
fn wire(s: &mut String, points: &[(f64, f64)], color: &str, width: f64, more: &str) {
    polyline(s, points, "rgba(0,0,0,0.45)", width + 1.4, more);
    polyline(s, points, color, width, more);
}

fn board(s: &mut String, p: &Panel) {
    let (cols, rows) = (f64::from(p.board.cols), f64::from(p.board.rows));
    let edge = Rect {
        x1: -RIM,
        y1: -RIM,
        x2: cols - 1.0 + RIM,
        y2: rows - 1.0 + RIM,
    };
    let (x, y, w, h) = p.rect(&edge);
    *s += &format!(
        r##"<rect x="{}" y="{}" width="{}" height="{}" rx="4" fill="#e9d9b0" stroke="#a58f58"/>"##,
        f(x),
        f(y),
        f(w),
        f(h)
    );
    for row in 0..p.board.rows {
        for col in 0..p.board.cols {
            let (x, y) = p.at(Hole::new(col, row));
            *s += &format!(
                r##"<circle cx="{}" cy="{}" r="4" fill="#fffaf0" stroke="#b87333" stroke-width="2"/>"##,
                f(x),
                f(y)
            );
        }
    }
    let grey = r##"fill="#666""##;
    for col in 0..p.board.cols {
        let cx = p.x(f64::from(col));
        for y in [y - 7.0, y + h + 7.0] {
            text(
                s,
                (cx, y),
                8.0,
                "middle",
                false,
                grey,
                &(col + 1).to_string(),
            );
        }
    }
    for row in 0..p.board.rows {
        let cy = p.y(f64::from(row));
        for x in [x - 8.0, x + w + 8.0] {
            text(s, (x, cy), 8.0, "middle", false, grey, &row_name(row));
        }
    }
}

/// Fill of a part's body: LEDs in their colour, boards bluish, everything else white.
fn body_fill(item: &Item, part: &Part) -> (String, &'static str) {
    if item.mount == Mount::Socket {
        return ("#2f6fb5".into(), "0.22");
    }
    match part.attrs.get("color").and_then(|c| c.as_str()) {
        Some(c) if !c.is_empty() => (c.to_string(), "0.35"),
        _ => ("#ffffff".into(), "0.7"),
    }
}

/// The board edge a pin header sits on, if it does.
fn header_edge(item: &Item, pads: &[(Hole, &Pad)], board: Board) -> Option<Side> {
    if item.mount != Mount::Cable {
        return None;
    }
    let all = |f: &dyn Fn(&Hole) -> bool| pads.iter().all(|(h, _)| f(h));
    // A single pin in a corner touches two edges; top and bottom read best.
    if all(&|h| h.row == 0) {
        Some(Side::Top)
    } else if all(&|h| h.row == board.rows - 1) {
        Some(Side::Bottom)
    } else if all(&|h| h.col == 0) {
        Some(Side::Left)
    } else if all(&|h| h.col == board.cols - 1) {
        Some(Side::Right)
    } else {
        None
    }
}

/// Room for the longest pin name of a header, in px.
fn names_width(pads: &[(Hole, &Pad)]) -> f64 {
    let longest = pads.iter().map(|(_, q)| q.label.chars().count()).max();
    longest.unwrap_or(0) as f64 * 4.4 + 4.0
}

/// Whether the pads of a footprint stand in a vertical line (or two).
fn upright(pads: &[(Hole, &Pad)]) -> bool {
    let distinct = |f: fn(&Hole) -> i32| {
        let mut v: Vec<i32> = pads.iter().map(|(h, _)| f(h)).collect();
        v.sort_unstable();
        v.dedup();
        v.len()
    };
    distinct(|h| h.col) < distinct(|h| h.row)
}

fn component_side(s: &mut String, p: &Panel, l: &Layout, parts: &[Part]) {
    board(s, p);
    for (net, link) in &l.routing.links {
        if let Link::Trace(holes) = link {
            let pts: Vec<_> = holes.iter().map(|h| p.at(*h)).collect();
            polyline(
                s,
                &pts,
                &l.nets[*net].color,
                5.0,
                r#"stroke-opacity="0.25""#,
            );
        }
    }
    let bodies = |s: &mut String, sockets: bool| {
        for q in &l.placed {
            let item = &l.items[q.item];
            if (item.mount == Mount::Socket) != sockets {
                continue;
            }
            let (x, y, w, h) = p.rect(&q.body(&l.items));
            let (fill, opacity) = body_fill(item, &parts[item.part]);
            *s += &format!(
                r##"<rect x="{}" y="{}" width="{}" height="{}" rx="3" fill="{}" fill-opacity="{opacity}" stroke="#333" stroke-width="1.2"/>"##,
                f(x),
                f(y),
                f(w),
                f(h),
                esc(&fill)
            );
            for side in q.usb_sides(&l.items).take(usize::from(item.usb.len() == 1)) {
                usb_mark(s, (x, y, w, h), side);
            }
        }
    };
    // Jumpers run under socketed boards and never under anything else.
    bodies(s, true);
    for (net, link) in &l.routing.links {
        if let Link::Jumper(a, b) = link {
            let color = &l.nets[*net].color;
            wire(s, &[p.at(*a), p.at(*b)], color, 4.0, "");
            for h in [*a, *b] {
                dot(s, p.at(h), 4.6, "#333");
                dot(s, p.at(h), 3.4, color);
            }
        }
    }
    bodies(s, false);
    for q in &l.placed {
        let pads: Vec<_> = q.pads(&l.items).collect();
        for (i, (h, pad)) in pads.iter().enumerate() {
            let (x, y) = p.at(*h);
            let fill = pad.net.map_or("#ffffff", |n| l.nets[n].color.as_str());
            if i == 0 {
                *s += &format!(
                    r##"<rect x="{}" y="{}" width="9" height="9" fill="{}" stroke="#222"/>"##,
                    f(x - 4.5),
                    f(y - 4.5),
                    esc(fill)
                );
            } else {
                *s += &format!(
                    r##"<circle cx="{}" cy="{}" r="4.5" fill="{}" stroke="#222"/>"##,
                    f(x),
                    f(y),
                    esc(fill)
                );
            }
            dot(s, (x, y), 1.5, "#ffffff");
        }
    }
    // Text last, so no neighbour covers it.
    for q in &l.placed {
        let pads: Vec<_> = q.pads(&l.items).collect();
        pad_labels(s, p, &l.items[q.item], &q.body(&l.items), &pads);
        name(s, p, l, q, &pads);
    }
}

fn usb_mark(s: &mut String, (x, y, w, h): (f64, f64, f64, f64), side: Side) {
    let at = match side {
        Side::Top => (x + w / 2.0, y + 7.0),
        Side::Bottom => (x + w / 2.0, y + h - 7.0),
        Side::Left => (x + 7.0, y + h / 2.0),
        Side::Right => (x + w - 7.0, y + h / 2.0),
    };
    let turned = matches!(side, Side::Left | Side::Right);
    text(
        s,
        at,
        8.0,
        "middle",
        turned,
        &format!(r##"font-weight="bold" fill="#1d3f66" {HALO}"##),
        "USB",
    );
}

fn pad_labels(s: &mut String, p: &Panel, item: &Item, body: &Rect, pads: &[(Hole, &Pad)]) {
    if let Some(edge) = header_edge(item, pads, p.board) {
        // Outside the board, where no part can be in the way.
        let more = format!(r##"fill="#111" {HALO}"##);
        let out = RIM * S + AXIS;
        for (h, pad) in pads {
            let (x, y) = p.at(*h);
            let (at, anchor, turned) = match edge {
                Side::Top => ((x, y - out), "start", true),
                Side::Bottom => ((x, y + out), "end", true),
                Side::Left => ((x - out, y), "end", false),
                Side::Right => ((x + out, y), "start", false),
            };
            text(s, at, 7.0, anchor, turned, &more, &pad.label);
        }
        return;
    }
    // Leads that can go either way round need no names.
    if item.mount == Mount::Direct && item.height == 1 {
        return;
    }
    let up = upright(pads);
    let more = format!(r##"fill="#111" {HALO}"##);
    let mid = |axis: fn(&Hole) -> i32| {
        let v = pads.iter().map(|(h, _)| axis(h));
        f64::from(v.clone().min().unwrap_or(0) + v.max().unwrap_or(0)) / 2.0
    };
    let (mc, mr) = (mid(|h| h.col), mid(|h| h.row));
    for (h, pad) in pads {
        let (x, y) = p.at(*h);
        // Which way is free: into the board for headers and sockets, away from the
        // middle of the part for components.
        let (centre, at) = match (item.mount, up) {
            (Mount::Cable, true) => (f64::from(p.board.cols - 1) / 2.0, f64::from(h.col)),
            (Mount::Cable, false) => (f64::from(p.board.rows - 1) / 2.0, f64::from(h.row)),
            (Mount::Socket, true) => ((body.x1 + body.x2) / 2.0, f64::from(h.col)),
            (Mount::Socket, false) => ((body.y1 + body.y2) / 2.0, f64::from(h.row)),
            (_, true) => (f64::from(h.col), mc - 0.1),
            (_, false) => (f64::from(h.row), mr - 0.1),
        };
        let forward = centre > at;
        let d = if forward { 7.5 } else { -7.5 };
        if up {
            let anchor = if forward { "start" } else { "end" };
            text(s, (x + d, y), 6.0, anchor, false, &more, &pad.label);
        } else if pad.label.chars().count() <= 2 {
            text(s, (x, y + d * 1.2), 6.0, "middle", false, &more, &pad.label);
        } else {
            let anchor = if forward { "end" } else { "start" };
            text(s, (x, y + d), 6.0, anchor, true, &more, &pad.label);
        }
    }
}

/// The part's name: headers are named outside the board, everything else on its body.
fn name(s: &mut String, p: &Panel, l: &Layout, q: &super::Placed, pads: &[(Hole, &Pad)]) {
    let item = &l.items[q.item];
    let bold = format!(r##"font-weight="bold" fill="#000" {HALO}"##);
    let (x, y, w, h) = p.rect(&q.body(&l.items));
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    if item.mount == Mount::Cable {
        let t = format!("{}: {}", item.id, item.module);
        // On the solder side the pins are not named, and left and right change places.
        let names = if p.mirrored { 0.0 } else { names_width(pads) };
        let out = RIM * S + AXIS + names + 4.0;
        let (px, py) = p.at(pads[0].0);
        let (at, turned) = match header_edge(item, pads, l.board) {
            Some(Side::Top) => ((cx, py - out), false),
            Some(Side::Bottom) => ((cx, py + out), false),
            Some(Side::Left) if !p.mirrored => ((px - out, cy), true),
            Some(Side::Right) if p.mirrored => ((px - out, cy), true),
            Some(Side::Left | Side::Right) => ((px + out, cy), true),
            None => ((cx, y - 5.0), false),
        };
        text(s, at, 9.0, "middle", turned, &bold, &t);
        return;
    }
    let value = item
        .title
        .split_once(' ')
        .filter(|_| item.mount == Mount::Direct && !p.mirrored)
        .map(|(_, v)| format!(" {v}"))
        .unwrap_or_default();
    let label = format!("{}{value}", item.id);
    let size = if item.mount == Mount::Socket {
        12.0
    } else {
        7.5
    };
    let turned = h > w * 1.5;
    let long = if turned { h } else { w };
    // The value is dropped when it would run far over the body.
    let fits = label.chars().count() as f64 * size * 0.55 <= long + 8.0;
    let label = if fits { &label } else { &item.id };
    let at = if item.mount == Mount::Direct && item.height > 1 {
        // Above the pads, or beside a standing row of them.
        if turned {
            (x + 5.0, cy)
        } else if upright(pads) && pads.len() < 4 {
            (cx, y + 6.0)
        } else {
            (cx, y + if h > 60.0 { h / 2.0 } else { 6.0 })
        }
    } else {
        (cx, cy)
    };
    text(s, at, size, "middle", turned, &bold, label);
}

fn solder_side(s: &mut String, p: &Panel, l: &Layout) {
    board(s, p);
    for q in &l.placed {
        let (x, y, w, h) = p.rect(&q.body(&l.items));
        *s += &format!(
            r##"<rect x="{}" y="{}" width="{}" height="{}" rx="3" fill="none" stroke="#777" stroke-dasharray="4 3"/>"##,
            f(x),
            f(y),
            f(w),
            f(h)
        );
    }
    for (net, link) in &l.routing.links {
        let color = &l.nets[*net].color;
        match link {
            Link::Trace(holes) => {
                let pts: Vec<_> = holes.iter().map(|h| p.at(*h)).collect();
                wire(s, &pts, color, 5.0, "");
                for w in holes.windows(3) {
                    if w[0].col != w[2].col && w[0].row != w[2].row {
                        dot(s, p.at(w[1]), 4.4, "#333");
                        dot(s, p.at(w[1]), 3.4, color);
                    }
                }
            }
            Link::Under(..) | Link::Jumper(..) => {}
        }
    }
    for q in &l.placed {
        for (h, pad) in q.pads(&l.items) {
            let at = p.at(h);
            dot(s, at, 5.6, "#333");
            dot(s, at, 4.8, pad.net.map_or("#d8d8d8", |n| &l.nets[n].color));
            dot(s, at, 1.5, "#ffffff");
        }
    }
    for (net, link) in &l.routing.links {
        let color = &l.nets[*net].color;
        match link {
            Link::Jumper(a, b) => {
                for h in [*a, *b] {
                    dot(s, p.at(h), 5.0, "#333");
                    dot(s, p.at(h), 4.2, color);
                    dot(s, p.at(h), 2.0, "#e9d9b0");
                }
            }
            Link::Under(a, b) => wire(
                s,
                &[p.at(*a), p.at(*b)],
                color,
                2.6,
                r#"stroke-dasharray="7 5""#,
            ),
            Link::Trace(_) => {}
        }
    }
    for q in &l.placed {
        let pads: Vec<_> = q.pads(&l.items).collect();
        name(s, p, l, q, &pads);
    }
}

/// Counts for the footer and the report.
pub struct Counts {
    pub trace_holes: usize,
    pub traces: usize,
    pub bends: usize,
    pub jumpers: usize,
    pub under: usize,
}

pub fn counts(l: &Layout) -> Counts {
    let mut c = Counts {
        trace_holes: 0,
        traces: 0,
        bends: 0,
        jumpers: 0,
        under: 0,
    };
    for (_, link) in &l.routing.links {
        match link {
            Link::Trace(h) => {
                c.traces += 1;
                c.trace_holes += h.len() - 1;
                c.bends += link.bends();
            }
            Link::Jumper(..) => c.jumpers += 1,
            Link::Under(..) => c.under += 1,
        }
    }
    c
}

/// The whole picture as one SVG, with its size in px.
pub fn sheet(l: &Layout, parts: &[Part]) -> (String, f64, f64) {
    // How far bodies stick out over the board edge, in px.
    let (cols, rows) = (f64::from(l.board.cols - 1), f64::from(l.board.rows - 1));
    let (mut mx, mut my) = (AXIS, AXIS);
    for q in &l.placed {
        let b = q.body(&l.items);
        mx = mx.max((-RIM - b.x1).max(b.x2 - cols - RIM) * S + 8.0);
        my = my.max((-RIM - b.y1).max(b.y2 - rows - RIM) * S + 8.0);
        let pads: Vec<_> = q.pads(&l.items).collect();
        let room = AXIS + names_width(&pads) + NAME;
        match header_edge(&l.items[q.item], &pads, l.board) {
            Some(Side::Top | Side::Bottom) => my = my.max(room),
            Some(Side::Left | Side::Right) => mx = mx.max(room),
            None => {}
        }
    }
    let (mx, my) = (RIM * S + mx, RIM * S + my);
    let w = cols * S + 2.0 * mx;
    let panel_h = TITLE + rows * S + 2.0 * my;
    let w = w.max(420.0);
    let h = panel_h * 2.0 + FOOTER;
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{0}" height="{1}" viewBox="0 0 {0} {1}" font-family="Arial, Helvetica, sans-serif" style="position:absolute;left:0;top:0">"#,
        f(w),
        f(h)
    );
    let left = (w - cols * S) / 2.0;
    let heading = r##"font-weight="bold" fill="#111""##;
    for (i, title) in [
        "Component side",
        "Solder side (board turned over left to right)",
    ]
    .iter()
    .enumerate()
    {
        let top = panel_h * i as f64;
        text(
            &mut s,
            (12.0, top + 16.0),
            14.0,
            "start",
            false,
            heading,
            title,
        );
        let p = Panel {
            x0: left,
            y0: top + TITLE + my,
            board: l.board,
            mirrored: i == 1,
        };
        if i == 0 {
            component_side(&mut s, &p, l, parts);
        } else {
            solder_side(&mut s, &p, l);
        }
    }
    let c = counts(l);
    let footer = format!(
        "{} · {} traces · {} jumpers (component side) · {} insulated wires (solder side)",
        l.board.label(),
        c.traces,
        c.jumpers,
        c.under
    );
    text(
        &mut s,
        (12.0, h - 14.0),
        10.0,
        "start",
        false,
        r##"fill="#444""##,
        &footer,
    );
    (s + "</svg>", w, h)
}
