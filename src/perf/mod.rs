//! Perfboard layout: turns a diagram into an assembly plan for a pad-per-hole prototype board.
//!
//! Coordinates everywhere: `col` grows rightwards, `row` downwards, both from 0, seen from the
//! component side. One hole = 2.54 mm = 9.6 px of part geometry.

pub mod check;
pub mod draw;
pub mod footprint;
pub mod guide;
pub mod net;
pub mod place;
pub mod route;

use footprint::{Item, Pad, Rect, Side};
use net::Net;
use route::Routing;

pub const HOLE_PX: f64 = 9.6;
pub const HOLE_MM: f64 = 2.54;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Hole {
    pub col: i32,
    pub row: i32,
}

impl Hole {
    pub fn new(col: i32, row: i32) -> Hole {
        Hole { col, row }
    }

    /// Row letter(s) + 1-based column: `A1`, `C7`, row 26 = `AA`.
    pub fn name(self) -> String {
        format!("{}{}", row_name(self.row), self.col + 1)
    }

    pub fn parse(s: &str) -> Option<Hole> {
        let split = s.find(|c: char| !c.is_ascii_alphabetic())?;
        let (letters, digits) = s.split_at(split);
        if letters.is_empty() || letters.len() > 2 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let row = letters.bytes().fold(0, |n, b| {
            n * 26 + i32::from(b.to_ascii_uppercase() - b'A') + 1
        }) - 1;
        let col = digits.parse::<i32>().ok().filter(|c| *c >= 1)? - 1;
        Some(Hole { col, row })
    }
}

pub fn row_name(row: i32) -> String {
    let mut n = row + 1;
    let mut out = Vec::new();
    while n > 0 {
        out.push((b'A' + ((n - 1) % 26) as u8) as char);
        n = (n - 1) / 26;
    }
    out.iter().rev().collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Board {
    pub cols: i32,
    pub rows: i32,
}

/// Stock prototype boards, in the order they are tried.
pub const STOCK: [(Board, &str); 6] = [
    (Board { cols: 28, rows: 6 }, "2x8 cm"),
    (Board { cols: 24, rows: 10 }, "3x7 cm"),
    (Board { cols: 20, rows: 14 }, "4x6 cm"),
    (Board { cols: 24, rows: 18 }, "5x7 cm"),
    (Board { cols: 31, rows: 26 }, "7x9 cm"),
    (Board { cols: 42, rows: 30 }, "8x12 cm"),
];

impl Board {
    pub fn contains(self, h: Hole) -> bool {
        h.col >= 0 && h.row >= 0 && h.col < self.cols && h.row < self.rows
    }

    /// `28x6 holes (2x8 cm)`
    pub fn label(self) -> String {
        let stock = STOCK.iter().find(|(b, _)| *b == self);
        format!(
            "{}x{} holes{}",
            self.cols,
            self.rows,
            stock.map_or(String::new(), |(_, cm)| format!(" ({cm})"))
        )
    }
}

/// Where a part sits: the hole of its first pad and its rotation in quarter turns clockwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub item: usize,
    pub variant: usize,
    pub rot: u8,
    pub col: i32,
    pub row: i32,
}

/// Rotate a point about the origin by quarter turns clockwise (y grows downwards).
fn turn<T: std::ops::Neg<Output = T>>(x: T, y: T, rot: u8) -> (T, T) {
    match rot % 4 {
        0 => (x, y),
        1 => (-y, x),
        2 => (-x, -y),
        _ => (y, -x),
    }
}

impl Placed {
    pub fn hole(&self) -> Hole {
        Hole::new(self.col, self.row)
    }

    /// Every pad with the hole it occupies.
    pub fn pads<'a>(&self, items: &'a [Item]) -> impl Iterator<Item = (Hole, &'a Pad)> + use<'a> {
        let pads = &items[self.item].variants[self.variant].pads;
        let (x0, y0) = (pads[0].x, pads[0].y);
        let me = *self;
        pads.iter().map(move |p| {
            let (x, y) = turn(p.x - x0, p.y - y0, me.rot);
            (Hole::new(me.col + x, me.row + y), p)
        })
    }

    /// The body outline in board holes.
    pub fn body(&self, items: &[Item]) -> Rect {
        let v = &items[self.item].variants[self.variant];
        let (x0, y0) = (f64::from(v.pads[0].x), f64::from(v.pads[0].y));
        let (ax, ay) = turn(v.body.x1 - x0, v.body.y1 - y0, self.rot);
        let (bx, by) = turn(v.body.x2 - x0, v.body.y2 - y0, self.rot);
        let (c, r) = (f64::from(self.col), f64::from(self.row));
        Rect {
            x1: ax.min(bx) + c,
            y1: ay.min(by) + r,
            x2: ax.max(bx) + c,
            y2: ay.max(by) + r,
        }
    }

    /// The sides of the placed body that may be the USB end.
    pub fn usb_sides(&self, items: &[Item]) -> impl Iterator<Item = Side> {
        let rot = self.rot;
        items[self.item].usb.iter().map(move |s| s.turned(rot))
    }

    /// Holes between the USB end and the board edge, beyond the first.
    pub fn usb_inset(&self, items: &[Item], board: Board) -> f64 {
        let b = self.body(items);
        self.usb_sides(items)
            .map(|s| {
                let gap = match s {
                    Side::Left => b.x1 + 0.5,
                    Side::Top => b.y1 + 0.5,
                    Side::Right => f64::from(board.cols) - 0.5 - b.x2,
                    Side::Bottom => f64::from(board.rows) - 0.5 - b.y2,
                };
                (gap - 1.0).max(0.0)
            })
            .reduce(f64::min)
            .unwrap_or(0.0)
    }

    /// How far the body may pass each edge of the outer hole rows, in holes: 3 where the USB
    /// connector may hang over, 1 elsewhere. Order: left, top, right, bottom.
    pub fn overhang(&self, items: &[Item]) -> [f64; 4] {
        let mut out = [1.0; 4];
        for s in self.usb_sides(items) {
            let i = match s {
                Side::Left => 0,
                Side::Top => 1,
                Side::Right => 2,
                Side::Bottom => 3,
            };
            out[i] = 3.0;
        }
        out
    }
}

/// A finished layout: everything the picture, the guide and the report are made from.
pub struct Layout {
    pub board: Board,
    pub items: Vec<Item>,
    pub nets: Vec<Net>,
    pub placed: Vec<Placed>,
    pub routing: Routing,
}

#[cfg(test)]
pub mod testutil {
    use std::collections::HashMap;

    use serde_json::{Value, json};

    use crate::parts::{BBox, Pin, Pt, Source};
    use crate::render::{End, Part, Wire};

    /// A part at the origin with pins given in px.
    pub fn part(id: &str, type_: &str, w: f64, h: f64, pins: &[(&str, f64, f64)]) -> Part {
        let pins: Vec<Pin> = pins
            .iter()
            .map(|(n, x, y)| Pin {
                name: n.to_string(),
                x: *x,
                y: *y,
            })
            .collect();
        let pin_map: HashMap<String, usize> = pins
            .iter()
            .enumerate()
            .map(|(i, p)| (p.name.clone(), i))
            .collect();
        Part {
            id: id.into(),
            type_: type_.into(),
            attrs: json!({}),
            mcu: false,
            perfboard: Value::Null,
            hide: false,
            left: 0.0,
            top: 0.0,
            rotate: 0.0,
            source: Source::Element,
            w,
            h,
            pin_names: pins.iter().map(|p| p.name.clone()).collect(),
            pins,
            is_breadboard: type_.contains("breadboard"),
            bbox: BBox {
                x1: 0.0,
                y1: 0.0,
                x2: w,
                y2: h,
            },
            pin_map,
        }
    }

    /// A connection between two `part:pin` ends.
    pub fn wire(parts: &[Part], a: &str, b: &str, color: &str) -> Wire {
        let end = |s: &str| {
            let (id, pin) = s.split_once(':').unwrap();
            let p = parts.iter().find(|p| p.id == id).unwrap();
            End {
                part: id.into(),
                pin: pin.into(),
                key: s.into(),
                pos: Pt { x: 0.0, y: 0.0 },
                pin_def: p.pins[p.pin_map[pin]].clone(),
            }
        };
        Wire {
            label: format!("{a}->{b}"),
            from: end(a),
            to: end(b),
            color: color.into(),
            visible: !color.is_empty(),
            points: Vec::new(),
            steps: Vec::new(),
            idx: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hole_names_round_trip_past_row_z() {
        for (h, n) in [((0, 0), "A1"), ((6, 2), "C7"), ((11, 26), "AA12")] {
            let h = Hole::new(h.0, h.1);
            assert_eq!(h.name(), n);
            assert_eq!(Hole::parse(n), Some(h));
        }
        for bad in ["", "A", "7", "A0", "A-1", "AAA1", "A1x"] {
            assert_eq!(Hole::parse(bad), None, "{bad}");
        }
    }
}
