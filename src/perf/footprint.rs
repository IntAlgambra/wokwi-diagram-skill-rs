//! How each part of the diagram is mounted on the board, and which holes it needs.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::net::{Group, Net, Netlist, strip_suffix};
use super::{HOLE_MM, HOLE_PX};
use crate::render::Part;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mount {
    /// Soldered into the board.
    Direct,
    /// A dev board plugged into female headers.
    Socket,
    /// Off the board, wired to a pin header.
    Cable,
    Skip,
}

impl Mount {
    pub fn as_str(self) -> &'static str {
        match self {
            Mount::Direct => "direct",
            Mount::Socket => "socket",
            Mount::Cable => "cable",
            Mount::Skip => "skip",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    /// The side it becomes after `rot` quarter turns clockwise.
    pub fn turned(self, rot: u8) -> Side {
        const RING: [Side; 4] = [Side::Top, Side::Right, Side::Bottom, Side::Left];
        RING[(self as usize + rot as usize) % 4]
    }
}

#[derive(Clone, Debug)]
pub struct Pad {
    /// Index into the part's internally joined pin groups.
    pub group: usize,
    pub label: String,
    /// `None`: the pin is not connected, it only occupies its hole.
    pub net: Option<usize>,
    pub x: i32,
    pub y: i32,
}

/// In holes, same frame as the pads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

impl Rect {
    /// Rectangles that only touch do not overlap.
    pub fn overlaps(&self, o: &Rect) -> bool {
        const TOUCH: f64 = 0.05;
        self.x2.min(o.x2) - self.x1.max(o.x1) > TOUCH
            && self.y2.min(o.y2) - self.y1.max(o.y1) > TOUCH
    }
}

#[derive(Clone, Debug)]
pub struct Footprint {
    pub pads: Vec<Pad>,
    pub body: Rect,
}

pub struct Item {
    /// Part id, or `J<k>` for the header of a cabled module.
    pub id: String,
    /// Index of the diagram part.
    pub part: usize,
    /// Id of the diagram part.
    pub module: String,
    pub title: String,
    pub mount: Mount,
    /// Alternatives (lead spacings); all have the same pads in the same order.
    pub variants: Vec<Footprint>,
    /// Sides of the unrotated footprint that may be the USB end; empty when there is none.
    pub usb: Vec<Side>,
    /// Soldering order, low parts first.
    pub height: u8,
}

#[derive(Default)]
pub struct Options {
    pub mount: HashMap<String, Mount>,
    pub pitch: HashMap<String, i32>,
    /// Pins of a module's cable header, first to last.
    pub order: HashMap<String, Vec<String>>,
}

pub struct Built {
    pub items: Vec<Item>,
    /// Terminals are (item, group); nets with fewer than two are gone.
    pub nets: Vec<Net>,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
}

/// Largest distance from the 2.54 mm grid (in holes) at which a pin still fits its hole.
const TOLERANCE: f64 = 0.2;
const MAX_HEADER: usize = 20;
/// Holes in the middle of the Nano's outline (the ICSP header).
const NANO_ICSP: [&str; 6] = ["12.2", "5V.2", "13.2", "11.2", "RESET.3", "GND.3"];

fn is_dev_board(p: &Part) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(arduino|esp32|esp8266|rp2040|rp2350|pi-pico|stm32|nucleo|xiao|nodemcu|teensy|feather)").unwrap()
    });
    p.mcu || RE.is_match(&p.type_)
}

/// A two-lead resistor or choke, Wokwi's or a custom one. Not `photoresistor-sensor`, which
/// is a module.
fn is_axial(p: &Part) -> bool {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)(^|[^a-z])(resistor|inductor|choke)").unwrap());
    p.pins.len() == 2 && RE.is_match(&p.type_)
}

fn is_small_component(type_: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(capacitor|ceramic|electrolytic|diode|transistor|mosfet|\d+[npu]f)")
            .unwrap()
    });
    RE.is_match(type_)
}

fn usb_side(p: &Part) -> Option<Side> {
    match p.perfboard.get("usb").and_then(Value::as_str) {
        Some("top") => return Some(Side::Top),
        Some("bottom") => return Some(Side::Bottom),
        Some("left") => return Some(Side::Left),
        Some("right") => return Some(Side::Right),
        _ => {}
    }
    Some(match p.type_.as_str() {
        "wokwi-arduino-nano" | "wokwi-nano-rp2040-connect" => Side::Left,
        "wokwi-pi-pico"
        | "board-waveshare-esp32-c6-pico"
        | "board-waveshare-rp2040-zero"
        | "board-waveshare-esp32-c3-zero"
        | "board-xiao-esp32-c3"
        | "board-aitewinrobot-esp32c3-supermini"
        | "board-stm32-bluepill" => Side::Top,
        "wokwi-esp32-devkit-v1"
        | "board-esp32-devkit-c-v4"
        | "board-esp32-s3-devkitc-1"
        | "board-esp32-c3-devkitm-1"
        | "board-esp32-c6-devkitc-1"
        | "board-esp32-s2-devkitm-1"
        | "board-stm32-blackpill"
        | "board-wemos-s2-mini" => Side::Bottom,
        _ => return None,
    })
}

// ---------------------------------------------------------------- bare components

/// A known component: pads, body, soldering order and the lead spacing the pads are given for.
struct Known {
    pads: Vec<(String, i32, i32)>,
    body: Rect,
    height: u8,
    pitch: i32,
}

fn rect(x1: f64, y1: f64, x2: f64, y2: f64) -> Rect {
    Rect { x1, y1, x2, y2 }
}

fn known(p: &Part) -> Option<Known> {
    let row = |names: &[&str], step: i32| -> Vec<(String, i32, i32)> {
        names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.to_string(), i as i32 * step, 0))
            .collect()
    };
    let button = |x: i32| {
        vec![
            ("1.l".into(), 0, 0),
            ("1.r".into(), x, 0),
            ("2.l".into(), 0, 2),
            ("2.r".into(), x, 2),
        ]
    };
    let (pads, body, height, pitch) = match p.type_.as_str() {
        "wokwi-led" => (row(&["C", "A"], 1), rect(-0.65, -1.15, 1.65, 1.15), 3, 1),
        "wokwi-rgb-led" => (
            row(&["R", "COM", "G", "B"], 1),
            rect(-0.4, -1.15, 3.4, 1.15),
            3,
            1,
        ),
        "wokwi-buzzer" => (row(&["1", "2"], 3), rect(-0.86, -2.36, 3.86, 2.36), 3, 3),
        // Wokwi draws 7 x 2 holes; a real 12 mm tact switch is 5 x 2.
        "wokwi-pushbutton" => (button(5), rect(-0.4, -1.36, 5.4, 3.36), 3, 5),
        "wokwi-pushbutton-6mm" => (button(3), rect(-0.4, -0.4, 3.4, 2.4), 3, 3),
        "wokwi-potentiometer" => (
            row(&["GND", "SIG", "VCC"], 1),
            rect(-0.9, -1.0, 2.9, 1.0),
            3,
            1,
        ),
        "wokwi-slide-switch" => (row(&["1", "2", "3"], 1), rect(-0.7, -0.75, 2.7, 0.75), 3, 1),
        "wokwi-ds18b20" | "board-ds18b20" | "board-lm35" => {
            let mut pins: Vec<_> = p.pins.iter().collect();
            pins.sort_by(|a, b| a.x.total_cmp(&b.x));
            let names: Vec<&str> = pins.iter().map(|p| p.name.as_str()).collect();
            (row(&names, 1), rect(-0.4, -0.9, 2.4, 0.9), 3, 1)
        }
        t => {
            let n: i32 = t.strip_prefix("connector-1x")?.parse().ok()?;
            (
                (1..=n).map(|i| (i.to_string(), 0, i - 1)).collect(),
                rect(-0.5, -0.5, 0.5, f64::from(n) - 0.5),
                4,
                1,
            )
        }
    };
    Some(Known {
        pads,
        body,
        height,
        pitch,
    })
}

/// The group a pad name belongs to (`1` finds contact `1.l`/`1.r` of a connector).
fn group_named(groups: &[Group], name: &str) -> Option<usize> {
    let base = strip_suffix(name).to_uppercase();
    groups.iter().position(|g| g.base == base)
}

/// Footprints of a component from the table; `None` when the type is not in it.
fn known_variants(p: &Part, groups: &[Group], pitch: Option<i32>) -> Option<(Vec<Footprint>, u8)> {
    let pad = |name: &str, x: i32, y: i32| {
        Some(Pad {
            group: group_named(groups, name)?,
            label: name.to_string(),
            net: None,
            x,
            y,
        })
    };
    if is_axial(p) {
        let (a, b) = (&p.pins[0], &p.pins[1]);
        let (a, b) = if (b.x, b.y) < (a.x, a.y) {
            (b, a)
        } else {
            (a, b)
        };
        let spacings = pitch.map_or(vec![4, 3, 5, 6], |n| vec![n]);
        let variants = spacings
            .into_iter()
            .map(|n| {
                Some(Footprint {
                    pads: vec![pad(&a.name, 0, 0)?, pad(&b.name, n, 0)?],
                    body: rect(-0.4, -0.45, f64::from(n) + 0.4, 0.45),
                })
            })
            .collect::<Option<_>>()?;
        return Some((variants, 1));
    }
    let k = known(p)?;
    let n = pitch.unwrap_or(k.pitch);
    // The connector's contacts run down the board, all other pads run across.
    let vertical = k.pads.len() > 1 && k.pads.iter().all(|p| p.1 == 0);
    let stretch = |v: i32| v / k.pitch * n;
    let pads: Vec<Pad> = k
        .pads
        .iter()
        .map(|(name, x, y)| {
            if vertical {
                pad(name, *x, stretch(*y))
            } else {
                pad(name, stretch(*x), *y)
            }
        })
        .collect::<Option<_>>()?;
    // The body keeps its size and its place over the middle of the pads.
    let grow = |lo: f64, hi: f64, old: i32, new: i32| {
        let mid = (lo + hi) / 2.0 + f64::from(new - old) / 2.0;
        let half = ((hi - lo) / 2.0).max(f64::from(new) / 2.0 + 0.4);
        (mid - half, mid + half)
    };
    let mut body = k.body;
    if n != k.pitch {
        let last = k
            .pads
            .iter()
            .map(|p| p.1.max(p.2 * i32::from(vertical)))
            .max()?;
        if vertical {
            (body.y1, body.y2) = grow(body.y1, body.y2, last, stretch(last));
        } else {
            (body.x1, body.x2) = grow(body.x1, body.x2, last, stretch(last));
        }
    }
    Some((vec![Footprint { pads, body }], k.height))
}

// ---------------------------------------------------------------- generic footprint

/// What the outline of a generic footprint is made from.
#[derive(Clone, Copy)]
enum Outline {
    /// The drawing's rectangle (a top view).
    Drawing,
    /// This much around the pads.
    Margin(f64),
    /// A component drawn from the side: as wide as the drawing, thin or round.
    SideView { round: bool },
}

enum Unfit {
    /// A connected pin is not on the hole grid.
    OffGrid(String),
    /// More than two rows of pins.
    Rows,
}

/// Number of distinct lines the values fall on, and the line of each value.
fn lines(values: &[f64]) -> (usize, Vec<usize>) {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|a, b| values[*a].total_cmp(&values[*b]));
    let mut out = vec![0; values.len()];
    let mut n = 0;
    for w in order.windows(2) {
        if values[w[1]] - values[w[0]] > 0.3 {
            n += 1;
        }
        out[w[1]] = n;
    }
    (if values.is_empty() { 0 } else { n + 1 }, out)
}

/// Snap values to whole holes with the phase that fits most of them. Returns the grid
/// coordinate per value (`None` = off the grid) and the position of coordinate 0.
fn snap(values: &[f64]) -> (Vec<Option<i32>>, f64) {
    let residual = |v: f64, phase: f64| ((v - phase) - (v - phase).round()).abs();
    let mut best = (usize::MAX, f64::INFINITY, 0.0);
    for &phase in values {
        let bad = values
            .iter()
            .filter(|v| residual(**v, phase) > TOLERANCE)
            .count();
        let sum: f64 = values.iter().map(|v| residual(*v, phase)).sum();
        if bad < best.0 || (bad == best.0 && sum < best.1 - 1e-9) {
            best = (bad, sum, phase);
        }
    }
    let phase = best.2;
    let coords = values
        .iter()
        .map(|v| (residual(*v, phase) <= TOLERANCE).then(|| (v - phase).round() as i32))
        .collect();
    (coords, phase)
}

struct Generic<'a> {
    part: &'a Part,
    groups: &'a [Group],
    wired: &'a HashSet<usize>,
    /// `--pitch` or board.json.
    pitch: Option<i32>,
    /// Real row spacing where the drawing is known to be wrong.
    row_spacing: Option<i32>,
    socket: bool,
    outline: Outline,
}

impl Generic<'_> {
    /// Holes from the drawn pin positions.
    fn build(&self, warnings: &mut Vec<String>) -> Result<Footprint, Unfit> {
        let p = self.part;
        let pos: [Vec<f64>; 2] = [
            p.pins.iter().map(|q| q.x / HOLE_PX).collect(),
            p.pins.iter().map(|q| q.y / HOLE_PX).collect(),
        ];
        let dim = [p.w / HOLE_PX, p.h / HOLE_PX];
        let mut group_of = vec![0; p.pins.len()];
        for (gi, g) in self.groups.iter().enumerate() {
            for &i in &g.pins {
                group_of[i] = gi;
            }
        }
        let mut keep: Vec<usize> = (0..p.pins.len())
            .filter(|&i| {
                p.type_ != "wokwi-arduino-nano" || !NANO_ICSP.contains(&p.pins[i].name.as_str())
            })
            .collect();
        let at = |keep: &[usize], axis: usize| -> Vec<f64> {
            keep.iter().map(|&i| pos[axis][i]).collect()
        };

        // Two clean rows are used as they are: their spacing is judged on its own, because
        // drawings often get it wrong. Anything else first loses the pins off the grid.
        let mut cross = self.two_rows(&at(&keep, 0), &at(&keep, 1));
        if cross.is_none() {
            let (xs, _) = snap(&at(&keep, 0));
            let (ys, _) = snap(&at(&keep, 1));
            keep = keep
                .iter()
                .enumerate()
                .filter(|(k, _)| xs[*k].is_some() && ys[*k].is_some())
                .map(|(_, i)| *i)
                .collect();
            cross = self.two_rows(&at(&keep, 0), &at(&keep, 1));
            if cross.is_none() && self.socket {
                // A stray extra pad beside two pin rows (an LED test point) is not a header.
                if let Some(rest) = self.without_strays(&keep, &pos, &group_of) {
                    keep = rest;
                    cross = self.two_rows(&at(&keep, 0), &at(&keep, 1));
                }
            }
        }

        // Coordinates per kept pin, and the raw position of coordinate 0 per axis.
        let mut coord: [Vec<Option<i32>>; 2] = [Vec::new(), Vec::new()];
        let mut origin = [0.0; 2];
        let mut span: [Option<(f64, f64)>; 2] = [None, None]; // the outline where it is known
        for axis in 0..2 {
            if cross != Some(axis) {
                (coord[axis], origin[axis]) = snap(&at(&keep, axis));
            }
        }
        if let Some(axis) = cross {
            let v = at(&keep, axis);
            let (_, row) = lines(&v);
            let mean = |r: usize| {
                let sel: Vec<f64> = v
                    .iter()
                    .zip(&row)
                    .filter(|(_, q)| **q == r)
                    .map(|(v, _)| *v)
                    .collect();
                sel.iter().sum::<f64>() / sel.len() as f64
            };
            let (a, b) = (mean(0), mean(1));
            let on_edge = a < TOLERANCE && dim[axis] - b < TOLERANCE;
            let n = self.spacing(b - a, dim[axis], on_edge, warnings);
            coord[axis] = row.iter().map(|r| Some(*r as i32 * n)).collect();
            let n = f64::from(n);
            origin[axis] = (a + b - n) / 2.0;
            if on_edge {
                span[axis] = Some((-0.5, n + 0.5));
            }
        }

        let mut pads: Vec<(usize, i32, i32)> = Vec::new();
        for (k, &i) in keep.iter().enumerate() {
            if let (Some(x), Some(y)) = (coord[0][k], coord[1][k]) {
                pads.push((i, x, y));
            }
        }
        // Every connected group needs a hole.
        for g in (0..self.groups.len()).filter(|g| self.wired.contains(g)) {
            if !pads.iter().any(|(i, _, _)| group_of[*i] == g) {
                let pin = self.groups[g].pins[0];
                return Err(Unfit::OffGrid(p.pins[pin].name.clone()));
            }
        }
        let distinct =
            |f: fn(&(usize, i32, i32)) -> i32| pads.iter().map(f).collect::<HashSet<i32>>().len();
        let (cols, rows) = (distinct(|p| p.1), distinct(|p| p.2));
        if pads.is_empty() || (self.socket && cols > 2 && rows > 2) {
            return Err(Unfit::Rows);
        }
        if let Some(n) = self.pitch
            && cross.is_none()
            && (cols == 1 || rows == 1)
        {
            // One row: the pitch is the distance between neighbours.
            let mut line: Vec<i32> = pads.iter().map(|p| p.1 + p.2 * 1000).collect();
            line.sort_unstable();
            for p in &mut pads {
                let rank = line.binary_search(&(p.1 + p.2 * 1000)).unwrap() as i32;
                (p.1, p.2) = if rows == 1 {
                    (rank * n, p.2)
                } else {
                    (p.1, rank * n)
                };
            }
        }
        let min = |f: fn(&(usize, i32, i32)) -> i32| pads.iter().map(f).min().unwrap();
        let max = |f: fn(&(usize, i32, i32)) -> i32| pads.iter().map(f).max().unwrap();
        let lo = [min(|p| p.1), min(|p| p.2)];
        let hi = [max(|p| p.1), max(|p| p.2)];
        let side = |axis: usize| {
            let (l, h) = (f64::from(lo[axis]), f64::from(hi[axis]));
            let (a, b) = match self.outline {
                Outline::Drawing => {
                    let whole = (-origin[axis], dim[axis] - origin[axis]);
                    span[axis].unwrap_or(whole)
                }
                Outline::Margin(m) => (l - m, h + m),
                Outline::SideView { round } => {
                    let wide = lo[axis] != hi[axis];
                    let half = if wide || round { dim[0] / 2.0 } else { 0.5 };
                    ((l + h) / 2.0 - half, (l + h) / 2.0 + half)
                }
            };
            // The pads always belong to the body.
            (
                a.min(l - 0.4) - f64::from(lo[axis]),
                b.max(h + 0.4) - f64::from(lo[axis]),
            )
        };
        let ((x1, x2), (y1, y2)) = (side(0), side(1));
        Ok(Footprint {
            pads: pads
                .iter()
                .map(|&(i, x, y)| Pad {
                    group: group_of[i],
                    label: p.pins[i].name.clone(),
                    net: None,
                    x: x - lo[0],
                    y: y - lo[1],
                })
                .collect(),
            body: rect(x1, y1, x2, y2),
        })
    }

    /// The axis across two parallel rows of pins (0 = the rows are columns side by side).
    fn two_rows(&self, xs: &[f64], ys: &[f64]) -> Option<usize> {
        let mut best: Option<(usize, f64, usize)> = None; // (pins per row, spacing, axis)
        for (axis, v) in [xs, ys].into_iter().enumerate() {
            let (n, row) = lines(v);
            if n != 2 {
                continue;
            }
            let small = row.iter().filter(|r| **r == 0).count();
            let per_row = small.min(row.len() - small);
            if per_row < 2 {
                continue;
            }
            let hi = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let lo = v.iter().copied().fold(f64::INFINITY, f64::min);
            // A 2 x 2 part has both: its rows are the ones further apart.
            let lines_along = lines(if axis == 0 { ys } else { xs }).0;
            let key = (lines_along, hi - lo, axis);
            if best.is_none_or(|b| (key.0, key.1) > (b.0, b.1)) {
                best = Some(key);
            }
        }
        best.map(|b| b.2)
    }

    /// The pins of the two fullest rows, when at most two unconnected pins are elsewhere.
    fn without_strays(
        &self,
        keep: &[usize],
        pos: &[Vec<f64>; 2],
        group_of: &[usize],
    ) -> Option<Vec<usize>> {
        for axis in pos {
            let v: Vec<f64> = keep.iter().map(|&i| axis[i]).collect();
            let (n, row) = lines(&v);
            let mut count: Vec<(usize, usize)> = (0..n)
                .map(|r| (row.iter().filter(|q| **q == r).count(), r))
                .collect();
            count.sort_unstable_by(|a, b| b.cmp(a));
            if n < 3 || count[1].0 < 3 {
                continue;
            }
            let (stay, stray): (Vec<_>, Vec<_>) = keep
                .iter()
                .zip(&row)
                .partition(|(_, r)| **r == count[0].1 || **r == count[1].1);
            if stray.len() <= 2
                && stray
                    .iter()
                    .all(|(i, _)| !self.wired.contains(&group_of[**i]))
            {
                return Some(stay.into_iter().map(|(i, _)| *i).collect());
            }
        }
        None
    }

    /// Holes between the two pin rows drawn `drawn` holes apart on a part `width` wide.
    fn spacing(&self, drawn: f64, width: f64, on_edge: bool, warnings: &mut Vec<String>) -> i32 {
        if let Some(n) = self.pitch.or(self.row_spacing) {
            return n;
        }
        let id = &self.part.id;
        let n = if on_edge { width - 1.0 } else { drawn }.round().max(1.0) as i32;
        let why = if on_edge {
            "pins are drawn on the board edge".to_string()
        } else if (drawn - f64::from(n)).abs() > TOLERANCE {
            format!("the pin rows are drawn {drawn:.1} holes apart")
        } else {
            return n;
        };
        warnings.push(format!(
            "{id}: {why}; assuming {n} holes ({:.2} mm) between the two pin rows. Measure it, then pass --pitch {id}={n}",
            f64::from(n) * HOLE_MM
        ));
        n
    }
}

/// Multi-pin components whose drawing gives the pins: (row spacing, margin, height).
fn generic_component(type_: &str) -> Option<(Option<i32>, f64, u8)> {
    match type_ {
        "wokwi-7segment" => Some((Some(6), 0.75, 4)),
        "wokwi-dip-switch-8"
        | "wokwi-led-bar-graph"
        | "wokwi-74hc595"
        | "wokwi-74hc165"
        | "wokwi-attiny85" => Some((Some(3), 0.5, 2)),
        "wokwi-ks2e-m-dc5" => Some((None, 0.5, 2)),
        _ => None,
    }
}

// ---------------------------------------------------------------- all parts

fn title(p: &Part) -> String {
    let t = p
        .type_
        .strip_prefix("wokwi-")
        .or_else(|| p.type_.strip_prefix("board-"))
        .unwrap_or(&p.type_);
    let mut out = t.to_string();
    for key in ["value", "color"] {
        if let Some(v) = p.attrs.get(key).and_then(Value::as_str)
            && !v.is_empty()
        {
            out += &format!(" {v}");
        }
    }
    out
}

/// The pin order asked for a module's header: `--order`, else `order` in its board.json.
fn wanted_order(p: &Part, opts: &Options) -> Option<Vec<String>> {
    opts.order.get(&p.id).cloned().or_else(|| {
        let list = p.perfboard.get("order")?.as_array()?;
        Some(
            list.iter()
                .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string))
                .collect(),
        )
    })
}

/// Put a header's pads in the wanted order. A listed pin without a wire keeps its place, so
/// the header matches the cable.
fn reorder(
    p: &Part,
    groups: &[Group],
    mut pads: Vec<(usize, String)>,
    order: &[String],
) -> Result<Vec<(usize, String)>, String> {
    let id = &p.id;
    let mut out: Vec<(usize, String)> = Vec::with_capacity(order.len());
    for name in order {
        let name = name.trim();
        let pin = p
            .pins
            .iter()
            .position(|q| q.name.eq_ignore_ascii_case(name));
        let group = match pin {
            Some(i) => groups.iter().position(|g| g.pins.contains(&i)),
            None => group_named(groups, name),
        };
        let Some(g) = group else {
            let all: Vec<&str> = p.pins.iter().map(|q| q.name.as_str()).collect();
            return Err(format!(
                "pin order of {id}: no pin \"{name}\". Pins: {}",
                all.join(", ")
            ));
        };
        if let Some((_, twin)) = out.iter().find(|(o, _)| *o == g) {
            return Err(format!(
                "pin order of {id}: {twin} and {name} are the same connection; list it once"
            ));
        }
        out.push(match pads.iter().position(|(o, _)| *o == g) {
            Some(k) => pads.remove(k),
            None => (g, name.to_string()),
        });
    }
    if pads.is_empty() {
        return Ok(out);
    }
    let left: Vec<String> = pads.into_iter().map(|(_, l)| l).collect();
    Err(format!(
        "pin order of {id}: {} is wired but not listed",
        left.join(", ")
    ))
}

/// The pads of a cabled module: one per connected group, ordered along the module's connector.
fn cable_pads(p: &Part, pi: usize, groups: &[Group], nets: &[Net]) -> Vec<(usize, String)> {
    let extent = |f: fn(&crate::parts::Pin) -> f64| {
        let v = p.pins.iter().map(f);
        v.clone().fold(f64::NEG_INFINITY, f64::max) - v.fold(f64::INFINITY, f64::min)
    };
    let along_x = extent(|q| q.x) >= extent(|q| q.y);
    let mut out: Vec<((f64, f64), usize, String)> = Vec::new();
    for (g, group) in groups.iter().enumerate() {
        let wired: Vec<usize> = nets
            .iter()
            .flat_map(|n| &n.pins)
            .filter(|(part, pin)| *part == pi && group.pins.contains(pin))
            .map(|(_, pin)| *pin)
            .collect();
        let Some(&first) = wired.first() else {
            continue;
        };
        let pin = &p.pins[first];
        // Several wired pins of one group share a pad: any of them will do.
        let label = if wired.len() == 1 {
            pin.name.as_str()
        } else {
            strip_suffix(&pin.name)
        };
        let key = if along_x {
            (pin.x, pin.y)
        } else {
            (pin.y, pin.x)
        };
        out.push((key, g, label.to_string()));
    }
    out.sort_by(|a, b| a.0.0.total_cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1)));
    out.into_iter().map(|(_, g, l)| (g, l)).collect()
}

pub fn build(parts: &[Part], list: Netlist, opts: &Options) -> Built {
    let Netlist { groups, mut nets } = list;
    let mut items: Vec<Item> = Vec::new();
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut notes = Vec::new();
    let mut headers = 0;
    for (pi, p) in parts.iter().enumerate() {
        if p.is_breadboard || p.type_ == "wokwi-text" {
            continue;
        }
        let id = &p.id;
        let wired: HashSet<usize> = nets
            .iter()
            .flat_map(|n| &n.terms)
            .filter(|t| t.0 == pi)
            .map(|t| t.1)
            .collect();
        if wired.is_empty() {
            notes.push(format!("{id} is not wired; left out"));
            continue;
        }
        let dev = is_dev_board(p);
        let on_board = if dev { Mount::Socket } else { Mount::Direct };
        let wish = match p.perfboard.get("mount").and_then(Value::as_str) {
            Some("board") => Some(on_board),
            Some("cable") => Some(Mount::Cable),
            _ => None,
        };
        let generic = generic_component(&p.type_);
        let listed =
            generic.is_some() || is_axial(p) || known(p).is_some() || is_small_component(&p.type_);
        let mut mount = match opts.mount.get(id) {
            Some(Mount::Direct) => on_board,
            Some(m) => *m,
            None => match wish {
                Some(m) => m,
                // Their headers are off the 2.54 mm grid.
                None if matches!(p.type_.as_str(), "wokwi-arduino-uno" | "wokwi-arduino-mega") => {
                    Mount::Cable
                }
                None if dev => Mount::Socket,
                None if listed => Mount::Direct,
                None => Mount::Cable,
            },
        };
        if mount == Mount::Skip {
            notes.push(format!("{id} is left out (--mount {id}=skip)"));
            continue;
        }
        let pitch = opts.pitch.get(id).copied().or_else(|| {
            let n = p.perfboard.get("pitch")?.as_i64()?;
            i32::try_from(n).ok().filter(|n| *n >= 1)
        });

        let mut found: Option<(Vec<Footprint>, u8)> = None;
        if mount == Mount::Direct {
            found = known_variants(p, &groups[pi], pitch).filter(|(v, _)| {
                // An attribute can give a part pins the table does not know.
                wired
                    .iter()
                    .all(|g| v[0].pads.iter().any(|pad| pad.group == *g))
            });
        }
        if mount != Mount::Cable && found.is_none() {
            let (row_spacing, outline, height) = match generic {
                _ if mount == Mount::Socket => (None, Outline::Drawing, 5),
                Some((n, m, h)) => (n, Outline::Margin(m), h),
                None if is_small_component(&p.type_) => {
                    let round = p.type_.to_lowercase().contains("electrolytic");
                    (None, Outline::SideView { round }, 3)
                }
                None => (None, Outline::Drawing, 4),
            };
            let shape = Generic {
                part: p,
                groups: &groups[pi],
                wired: &wired,
                pitch,
                row_spacing,
                socket: mount == Mount::Socket,
                outline,
            };
            let mut found_warnings = Vec::new();
            match shape.build(&mut found_warnings) {
                Ok(f) => {
                    warnings.append(&mut found_warnings);
                    found = Some((vec![f], height));
                }
                Err(Unfit::OffGrid(pin)) => {
                    let what = if mount == Mount::Socket {
                        "a socket"
                    } else {
                        "soldering it in"
                    };
                    warnings.push(format!(
                        "{id}: {pin} is off the 2.54 mm grid; wired by cable instead of {what}"
                    ));
                }
                Err(Unfit::Rows) => notes.push(format!(
                    "{id}: its pins are not in one or two straight rows; wired by cable"
                )),
            }
            if found.is_none() {
                mount = Mount::Cable;
            }
        }

        if let Some((variants, height)) = found {
            if opts.order.contains_key(id) {
                warnings.push(format!(
                    "{id} is mounted on the board; --order has no effect"
                ));
            }
            let mut usb = Vec::new();
            if mount == Mount::Socket {
                if let Some(s) = usb_side(p) {
                    usb.push(s);
                } else {
                    let cols: HashSet<i32> = variants[0].pads.iter().map(|p| p.x).collect();
                    usb = if cols.len() <= 2 {
                        vec![Side::Top, Side::Bottom]
                    } else {
                        vec![Side::Left, Side::Right]
                    };
                    notes.push(format!(
                        "{id}: USB end unknown; check it faces the board edge"
                    ));
                }
            }
            items.push(Item {
                id: id.clone(),
                part: pi,
                module: id.clone(),
                title: title(p),
                mount,
                variants,
                usb,
                height,
            });
            continue;
        }
        if opts.pitch.contains_key(id) {
            warnings.push(format!("{id} is wired by cable; --pitch has no effect"));
        }
        let mut pads = cable_pads(p, pi, &groups[pi], &nets);
        if let Some(order) = wanted_order(p, opts) {
            match reorder(p, &groups[pi], pads, &order) {
                Ok(sorted) => pads = sorted,
                Err(e) => {
                    errors.push(e);
                    continue;
                }
            }
        }
        for chunk in pads.chunks(MAX_HEADER) {
            let name = loop {
                headers += 1;
                let name = format!("J{headers}");
                if parts.iter().all(|p| p.id != name) {
                    break name;
                }
            };
            items.push(Item {
                id: name,
                part: pi,
                module: id.clone(),
                title: title(p),
                mount: Mount::Cable,
                variants: vec![Footprint {
                    body: rect(-0.5, -0.5, chunk.len() as f64 - 0.5, 0.5),
                    pads: chunk
                        .iter()
                        .enumerate()
                        .map(|(i, (group, label))| Pad {
                            group: *group,
                            label: label.clone(),
                            net: None,
                            x: i as i32,
                            y: 0,
                        })
                        .collect(),
                }],
                usb: Vec::new(),
                height: 4,
            });
        }
    }

    // Nets now join board items; one that lost its other ends (skipped parts) is dropped.
    nets.retain_mut(|net| {
        let mut terms = Vec::new();
        for &(part, group) in &net.terms {
            let item = items.iter().position(|it| {
                it.part == part && it.variants[0].pads.iter().any(|p| p.group == group)
            });
            if let Some(i) = item {
                terms.push((i, group));
            }
        }
        net.terms = terms;
        net.terms.len() >= 2
    });
    let net_of: HashMap<(usize, usize), usize> = nets
        .iter()
        .enumerate()
        .flat_map(|(n, net)| net.terms.iter().map(move |t| (*t, n)))
        .collect();
    for (i, item) in items.iter_mut().enumerate() {
        for v in &mut item.variants {
            for pad in &mut v.pads {
                pad.net = net_of.get(&(i, pad.group)).copied();
            }
        }
    }
    Built {
        items,
        nets,
        errors,
        warnings,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perf::net;
    use crate::perf::testutil::{part, wire};

    fn probe() -> Part {
        part(
            "s",
            "sensor",
            50.0,
            50.0,
            &[("A", 0.0, 0.0), ("B", 9.6, 0.0), ("C", 19.2, 0.0)],
        )
    }

    fn built(board: Part, pins: &[&str]) -> Built {
        let parts = [board, probe()];
        let wires: Vec<_> = pins
            .iter()
            .zip(["A", "B", "C"])
            .map(|(p, s)| wire(&parts, &format!("b:{p}"), &format!("s:{s}"), "blue"))
            .collect();
        build(&parts, net::build(&parts, &wires), &Options::default())
    }

    /// Two rows of `n` pins `dx` px apart, the first at (x0, y0).
    fn rows(n: usize, x0: f64, dx: f64, y0: f64) -> Vec<(String, f64, f64)> {
        let row = |side: &'static str, x: f64| {
            (0..n).map(move |i| (format!("{side}{i}"), x, y0 + 9.6 * i as f64))
        };
        row("L", x0).chain(row("R", x0 + dx)).collect()
    }

    fn board(type_: &str, w: f64, h: f64, pins: &[(String, f64, f64)]) -> Part {
        let pins: Vec<(&str, f64, f64)> = pins.iter().map(|(n, x, y)| (&n[..], *x, *y)).collect();
        part("b", type_, w, h, &pins)
    }

    fn row_spacing(f: &Footprint) -> i32 {
        f.pads.iter().map(|p| p.x).max().unwrap()
    }

    #[test]
    fn rows_drawn_on_the_board_edge_give_the_header_spacing_and_a_warning() {
        // Waveshare ESP32-C3-Zero: 18 mm wide, pins at x = 0 and 18 mm
        let pins = rows(9, 0.0, 68.03, 12.06);
        let b = built(
            board("board-waveshare-esp32-c3-zero", 68.03, 94.87, &pins),
            &["L0", "R3"],
        );
        assert_eq!(b.items[0].mount, Mount::Socket);
        assert_eq!(row_spacing(&b.items[0].variants[0]), 6);
        assert_eq!(b.items[0].variants[0].pads.len(), 18);
        assert_eq!(b.warnings.len(), 1);
        assert!(b.warnings[0].contains("--pitch b=6"), "{}", b.warnings[0]);
    }

    #[test]
    fn pi_pico_rows_drawn_too_far_apart_stay_socketed() {
        let pins = rows(20, 2.8, 70.8, 12.5);
        let b = built(board("wokwi-pi-pico", 79.0, 200.0, &pins), &["L0", "R3"]);
        assert_eq!(b.items[0].mount, Mount::Socket);
        assert_eq!(row_spacing(&b.items[0].variants[0]), 7);
        assert!(b.warnings[0].contains("7.4 holes"), "{}", b.warnings[0]);
    }

    #[test]
    fn rp2040_zero_is_cabled_only_when_an_off_grid_pin_is_used() {
        let mut pins = rows(9, 5.22, 57.6, 5.29);
        pins.extend((0..5).map(|i| (format!("GP{}", 13 - i), 14.82 + 9.6 * i as f64, 87.12)));
        let zero = || board("board-waveshare-rp2040-zero", 68.03, 88.82, &pins);
        let b = built(zero(), &["L0", "R3"]);
        assert_eq!(b.items[0].mount, Mount::Socket);
        assert_eq!(b.items[0].variants[0].pads.len(), 18);
        let b = built(zero(), &["L0", "GP9"]);
        assert_eq!(b.items[0].mount, Mount::Cable);
        assert_eq!(b.items[0].id, "J1");
        assert!(b.warnings[0].contains("GP9"), "{}", b.warnings[0]);
    }

    #[test]
    fn an_unused_stray_pad_does_not_prevent_a_socket() {
        let mut pins = rows(20, 10.02, 57.44, 11.91);
        pins.push(("led".into(), 57.83, 41.2));
        let pill = || board("board-stm32-blackpill", 78.22, 200.79, &pins);
        assert_eq!(built(pill(), &["L0"]).items[0].mount, Mount::Socket);
        assert_eq!(built(pill(), &["led"]).items[0].mount, Mount::Cable);
    }

    #[test]
    fn a_custom_resistor_is_soldered_in_but_a_photoresistor_module_is_not() {
        let ends = [("B".to_string(), 60.0, 5.0), ("A".to_string(), 0.0, 5.0)];
        let b = built(board("board-resistor-47r", 60.0, 10.0, &ends), &["A", "B"]);
        assert_eq!(b.items[0].mount, Mount::Direct);
        assert_eq!(b.items[0].height, 1);
        let labels: Vec<&str> = b.items[0].variants[0]
            .pads
            .iter()
            .map(|p| p.label.as_str())
            .collect();
        assert_eq!(labels, ["A", "B"]);
        let b = built(
            board("wokwi-photoresistor-sensor", 60.0, 10.0, &ends),
            &["A", "B"],
        );
        assert_eq!(b.items[0].mount, Mount::Cable);
    }

    /// Header pads of `probe` wired by A and C only, in the order asked for.
    fn ordered(order: &[&str]) -> Result<Vec<(String, bool)>, String> {
        let parts = [probe(), {
            let mut o = probe();
            o.id = "t".into();
            o
        }];
        let wires = [
            wire(&parts, "s:A", "t:A", "red"),
            wire(&parts, "s:C", "t:C", "black"),
        ];
        let mut opts = Options::default();
        let list = order.iter().map(|s| s.to_string()).collect();
        opts.order.insert("s".into(), list);
        let b = build(&parts, net::build(&parts, &wires), &opts);
        if let Some(e) = b.errors.into_iter().next() {
            return Err(e);
        }
        let pads = &b.items[0].variants[0].pads;
        Ok(pads
            .iter()
            .map(|p| (p.label.clone(), p.net.is_some()))
            .collect())
    }

    #[test]
    fn a_header_takes_the_order_of_the_cable() {
        let pads = ordered(&["c", "B", "A"]).unwrap();
        let expect = [("C", true), ("B", false), ("A", true)];
        assert_eq!(pads, expect.map(|(l, n)| (l.to_string(), n)));
        assert!(ordered(&["C"]).unwrap_err().contains("A is wired"));
        assert!(ordered(&["C", "A", "X"]).unwrap_err().contains("no pin"));
        assert!(ordered(&["C", "A", "C"]).unwrap_err().contains("once"));
    }

    #[test]
    fn uno_is_cabled() {
        let pins = rows(6, 0.0, 96.0, 0.0);
        let b = built(
            board("wokwi-arduino-uno", 100.0, 60.0, &pins),
            &["L0", "R3"],
        );
        assert_eq!(b.items[0].mount, Mount::Cable);
        assert_eq!(b.items[0].variants[0].pads.len(), 2);
    }

    #[test]
    fn pitch_moves_the_pads_and_keeps_the_body_over_them() {
        let led = part(
            "b",
            "wokwi-led",
            40.0,
            50.0,
            &[("A", 25.0, 42.0), ("C", 15.0, 42.0)],
        );
        let parts = [led, probe()];
        let wires = [
            wire(&parts, "b:A", "s:A", "red"),
            wire(&parts, "b:C", "s:B", "black"),
        ];
        let mut opts = Options::default();
        opts.pitch.insert("b".into(), 2);
        let b = build(&parts, net::build(&parts, &wires), &opts);
        let f = &b.items[0].variants[0];
        assert_eq!(f.pads[1].x, 2);
        assert!((f.body.x1 + f.body.x2 - 2.0).abs() < 1e-9, "{:?}", f.body);
    }
}
