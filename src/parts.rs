// Part registry for the local Wokwi diagram renderer.
//
// Five sources of parts, tried in this order:
//   0. "custom"   - part files written by the user for modules nobody has drawn yet:
//                   `board-<name>` is read from `<name>/board.json` + `<name>/board.svg`
//                   (wokwi-boards format) in `boards/` next to the diagram, then in the
//                   per-user library (`user_boards_dir`). Checked first so a custom part can
//                   also replace any shipped drawing.
//   1. "builtin"  - parts drawn from SVGs shipped in assets/parts (MIT, from wokwi-docs)
//                   plus generated breadboards and wokwi-text
//   2. "element"  - Web Components from @wokwi/elements (MIT), rendered in the browser
//   3. "board"    - board.svg + board.json from the wokwi-boards cache
//                   (downloaded by `wokwi-diagram --setup-boards`)
//   4. "generic"  - a labelled placeholder module; pins come from KNOWN_PINS or from the
//                   connections that reference the part. Always reported as a warning.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context, Result, anyhow};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::setup::{boards_dir, user_boards_dir};
use crate::util::{esc, fmt_num as f, js_fixed, js_truthy, to_fixed};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pin {
    pub name: String,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Pt {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct BBox {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Custom,
    Builtin,
    Element,
    Board,
    Generic,
    Text,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Custom => "custom",
            Source::Builtin => "builtin",
            Source::Element => "element",
            Source::Board => "board",
            Source::Generic => "generic",
            Source::Text => "text",
        }
    }
}

pub struct PartDef {
    pub source: Source,
    pub w: Option<f64>,
    pub h: Option<f64>,
    pub pins: Vec<Pin>,
    pub svg: Option<String>,
    pub known: bool,
    /// Problems found in a custom part's files (reported as warnings).
    pub issues: Vec<String>,
    /// board.json names a microcontroller.
    pub mcu: bool,
    /// The `perfboard` key of board.json (`Null` when absent).
    pub perfboard: Value,
}

/// Size, pins and SVG of a drawing generated or shipped by this crate.
struct Drawing {
    w: f64,
    h: f64,
    pins: Vec<Pin>,
    svg: String,
}

impl Drawing {
    fn into_def(self, source: Source) -> PartDef {
        PartDef {
            source,
            w: Some(self.w),
            h: Some(self.h),
            pins: self.pins,
            svg: Some(self.svg),
            known: false,
            issues: Vec::new(),
            mcu: false,
            perfboard: Value::Null,
        }
    }
}

pub const MM: f64 = 96.0 / 25.4; // px per mm (CSS reference pixel)
fn mm(v: f64) -> f64 {
    to_fixed(v * MM, 2)
}

fn pin(name: impl Into<String>, x: f64, y: f64) -> Pin {
    Pin {
        name: name.into(),
        x,
        y,
    }
}

// ---------------------------------------------------------------- builtin SVG parts

struct Dip {
    top_y: f64,
    bottom_y: f64,
    x0: f64,
    pitch: f64,
}

fn dip(names: &[&str], g: &Dip) -> Vec<Pin> {
    // names: physical pin 1..N. Pin 1 is bottom-left (notch on the left), counting
    // left->right along the bottom, then right->left along the top.
    let n = names.len() / 2;
    let mut pins = Vec::with_capacity(names.len());
    for (i, name) in names[..n].iter().enumerate() {
        pins.push(pin(*name, mm(g.x0 + g.pitch * i as f64), mm(g.bottom_y)));
    }
    for i in 0..n {
        pins.push(pin(
            names[n + i],
            mm(g.x0 + g.pitch * (n - 1 - i) as f64),
            mm(g.top_y),
        ));
    }
    pins
}

const DIP16: Dip = Dip {
    top_y: 0.5,
    bottom_y: 7.85,
    x0: 1.1,
    pitch: 2.54,
};
// Pin geometry of the Pico drawing (px in its 79x200 frame), checked with an overlay render.
struct Pico {
    xl: f64,
    xr: f64,
    y0: f64,
    pitch: f64,
}
const PICO: Pico = Pico {
    xl: 2.8,
    xr: 73.6,
    y0: 12.5,
    pitch: 9.56,
};

const BUILTIN_SVG: [&str; 7] = [
    "wokwi-74hc595",
    "wokwi-74hc165",
    "wokwi-attiny85",
    "wokwi-relay-module",
    "wokwi-a4988",
    "wokwi-tm1637-7segment",
    "wokwi-pi-pico",
];

const SVG_74HC595: &str = include_str!("../assets/parts/wokwi-74hc595.svg");
const SVG_74HC165: &str = include_str!("../assets/parts/wokwi-74hc165.svg");
const SVG_ATTINY85: &str = include_str!("../assets/parts/wokwi-attiny85.svg");
const SVG_RELAY_MODULE: &str = include_str!("../assets/parts/wokwi-relay-module.svg");
const SVG_A4988: &str = include_str!("../assets/parts/wokwi-a4988.svg");
const SVG_TM1637: &str = include_str!("../assets/parts/wokwi-tm1637-7segment.svg");
const SVG_PI_PICO: &str = include_str!("../assets/parts/wokwi-pi-pico.svg");

fn builtin_svg(t: &str) -> Option<Drawing> {
    let (svg, w, h, pins) = match t {
        "wokwi-74hc595" => (
            SVG_74HC595,
            mm(19.812),
            mm(8.35),
            dip(
                &[
                    "Q1", "Q2", "Q3", "Q4", "Q5", "Q6", "Q7", "GND", "Q7S", "MR", "SHCP", "STCP",
                    "OE", "DS", "Q0", "VCC",
                ],
                &DIP16,
            ),
        ),
        "wokwi-74hc165" => (
            SVG_74HC165,
            mm(19.812),
            mm(8.35),
            dip(
                &[
                    "PL", "CP", "D4", "D5", "D6", "D7", "Q7_N", "GND", "Q7", "DS", "D0", "D1",
                    "D2", "D3", "CE", "VCC",
                ],
                &DIP16,
            ),
        ),
        "wokwi-attiny85" => {
            let xs = [0.949, 3.513, 5.864, 8.306];
            let b = ["PB5", "PB3", "PB4", "GND"];
            let t = ["VCC", "PB2", "PB1", "PB0"]; // left -> right along the top
            let mut pins: Vec<Pin> = b
                .iter()
                .enumerate()
                .map(|(i, n)| pin(*n, mm(xs[i]), mm(8.203)))
                .collect();
            pins.extend(
                t.iter()
                    .enumerate()
                    .map(|(i, n)| pin(*n, mm(xs[i]), mm(0.559))),
            );
            (SVG_ATTINY85, mm(9.2), mm(8.4), pins)
        }
        "wokwi-relay-module" => (
            SVG_RELAY_MODULE,
            128.0,
            58.24,
            vec![
                pin("VCC", 0.0, mm(4.95)),
                pin("GND", 0.0, mm(7.52)),
                pin("IN", 0.0, mm(10.1)),
                pin("NC", mm(30.09), mm(5.33)),
                pin("COM", mm(30.09), mm(7.87)),
                pin("NO", mm(30.19), mm(10.41)),
            ],
        ),
        "wokwi-a4988" => {
            let mut pins: Vec<Pin> = [
                "ENABLE", "MS1", "MS2", "MS3", "RESET", "SLEEP", "STEP", "DIR",
            ]
            .iter()
            .enumerate()
            .map(|(i, n)| pin(*n, mm(1.27), mm(1.27 + 2.54 * i as f64)))
            .collect();
            pins.extend(
                ["VMOT", "GND.1", "2B", "2A", "1A", "1B", "VDD", "GND.2"]
                    .iter()
                    .enumerate()
                    .map(|(i, n)| pin(*n, mm(13.93), mm(1.25 + 2.54 * i as f64))),
            );
            (SVG_A4988, mm(15.2), mm(20.3), pins)
        }
        "wokwi-tm1637-7segment" => (
            SVG_TM1637,
            mm(46.4),
            mm(23.1),
            ["CLK", "DIO", "VCC", "GND"]
                .iter()
                .enumerate()
                .map(|(i, n)| pin(*n, mm(46.2), mm(7.63 + 2.54 * i as f64)))
                .collect(),
        ),
        "wokwi-pi-pico" => {
            // Physical pins 1-20 down the left edge, 21-40 up the right edge.
            let left = [
                "GP0", "GP1", "GND.1", "GP2", "GP3", "GP4", "GP5", "GND.2", "GP6", "GP7", "GP8",
                "GP9", "GND.3", "GP10", "GP11", "GP12", "GP13", "GND.4", "GP14", "GP15",
            ];
            let right = [
                "GP16", "GP17", "GND.5", "GP18", "GP19", "GP20", "GP21", "GND.6", "GP22", "RUN",
                "GP26", "GP27", "GND.7", "GP28", "ADC_VREF", "3V3", "3V3_EN", "GND.8", "VSYS",
                "VBUS",
            ];
            let y = |i: usize| to_fixed(PICO.y0 + PICO.pitch * i as f64, 2);
            let mut pins: Vec<Pin> = left
                .iter()
                .enumerate()
                .map(|(i, n)| pin(*n, PICO.xl, y(i)))
                .collect();
            pins.extend(
                right
                    .iter()
                    .enumerate()
                    .map(|(i, n)| pin(*n, PICO.xr, y(19 - i))),
            );
            (SVG_PI_PICO, 79.0, 200.0, pins)
        }
        _ => return None,
    };
    Some(Drawing {
        w,
        h,
        pins,
        svg: svg.to_string(),
    })
}

// ---------------------------------------------------------------- breadboards

// Pin naming follows Wokwi: "<col>t.<a-e>", "<col>b.<f-j>", rails "tp.N" (top +),
// "tn.N" (top -), "bn.N" (bottom -), "bp.N" (bottom +).
// Geometry is a close approximation of Wokwi's drawing (2.54 mm pitch); parts placed
// on it may need a small nudge when the diagram is opened on wokwi.com.
const BB_PITCH: f64 = 9.6;
const BB_TYPES: [(&str, usize, bool); 3] = [
    ("wokwi-breadboard", 63, true),
    ("wokwi-breadboard-half", 30, true),
    ("wokwi-breadboard-mini", 17, false),
];

fn breadboard(t: &str) -> Option<Drawing> {
    let &(_, cols, rails) = BB_TYPES.iter().find(|(n, _, _)| *n == t)?;
    let p = BB_PITCH;
    let x0 = 25.6;
    let y_a = if rails { 51.0 } else { 20.0 };
    // row y for a..j
    let rows = "abcdefghij";
    let row_y: Vec<f64> = (0..10)
        .map(|i| {
            if i < 5 {
                y_a + p * i as f64
            } else {
                y_a + p * 4.0 + 2.0 * p + p * (i - 5) as f64
            }
        })
        .collect();
    let ry = |r: char| row_y[rows.find(r).unwrap()];
    let y_j = ry('j');
    // tp, tn, bn, bp
    let rail_y = [12.6, 22.2, y_j + 28.8, y_j + 38.4];
    let w = to_fixed(x0 * 2.0 + (cols - 1) as f64 * p, 2);
    let h = to_fixed(
        if rails { rail_y[3] } else { y_j } + if rails { 12.6 } else { 20.0 },
        2,
    );
    let mut pins = Vec::new();
    for c in 1..=cols {
        let x = to_fixed(x0 + (c - 1) as f64 * p, 2);
        for r in "abcde".chars() {
            pins.push(pin(format!("{c}t.{r}"), x, to_fixed(ry(r), 2)));
        }
        for r in "fghij".chars() {
            pins.push(pin(format!("{c}b.{r}"), x, to_fixed(ry(r), 2)));
        }
    }
    let mut rail_holes = Vec::new();
    if rails {
        let groups = (cols - 1) / 6 + usize::from((cols - 1) % 6 >= 5);
        for (ri, rail) in ["tp", "tn", "bn", "bp"].iter().enumerate() {
            let mut n = 0;
            for g in 0..groups {
                for k in 0..5 {
                    n += 1;
                    let x = to_fixed(x0 + p / 2.0 + (g * 6 + k) as f64 * p, 2);
                    pins.push(pin(format!("{rail}.{n}"), x, to_fixed(rail_y[ri], 2)));
                    rail_holes.push((x, rail_y[ri]));
                }
            }
        }
    }
    // SVG drawing
    let hole = |x: f64, y: f64| {
        format!(
            r##"<rect x="{}" y="{}" width="3.6" height="3.6" rx="0.6" fill="#3a3a3a"/>"##,
            js_fixed(x - 1.8, 2),
            js_fixed(y - 1.8, 2)
        )
    };
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{0}" height="{1}" viewBox="0 0 {0} {1}">"#,
        f(w),
        f(h)
    );
    s += &format!(
        r##"<rect width="{}" height="{}" rx="5" fill="#f2f2ee" stroke="#d0d0c8"/>"##,
        f(w),
        f(h)
    );
    let ch_y = (ry('e') + ry('f')) / 2.0;
    s += &format!(
        r##"<rect x="4" y="{}" width="{}" height="6" fill="#dcdcd4"/>"##,
        f(ch_y - 3.0),
        f(w - 8.0)
    );
    if rails {
        for (y, color) in [
            (rail_y[0] - 7.0, "#d33"),
            (rail_y[1] + 7.0, "#36c"),
            (rail_y[2] - 7.0, "#36c"),
            (rail_y[3] + 7.0, "#d33"),
        ] {
            s += &format!(
                r#"<line x1="8" x2="{}" y1="{}" y2="{}" stroke="{}" stroke-width="1.2"/>"#,
                f(w - 8.0),
                f(y),
                f(y),
                color
            );
        }
        for &(x, y) in &rail_holes {
            s += &hole(x, y);
        }
    }
    static RAIL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(tp|tn|bn|bp)\.").unwrap());
    let rail_re = &*RAIL_RE;
    for pn in &pins {
        if !rail_re.is_match(&pn.name) {
            s += &hole(pn.x, pn.y);
        }
    }
    // column numbers every 5, row letters
    let font = r##"font-family="sans-serif" font-size="5.5" fill="#888" text-anchor="middle""##;
    for c in 1..=cols {
        if c == 1 || c % 5 == 0 {
            let x = x0 + (c - 1) as f64 * p;
            s += &format!(
                r#"<text {font} x="{0}" y="{1}">{c}</text><text {font} x="{0}" y="{2}">{c}</text>"#,
                f(x),
                f(ry('a') - 6.0),
                f(ry('j') + 10.0)
            );
        }
    }
    for r in rows.chars() {
        s += &format!(
            r#"<text {font} x="{}" y="{2}">{r}</text><text {font} x="{1}" y="{2}">{r}</text>"#,
            f(x0 - 12.0),
            f(w - x0 + 12.0),
            f(ry(r) + 2.0)
        );
    }
    s += "</svg>";
    Some(Drawing { w, h, pins, svg: s })
}

// ---------------------------------------------------------------- generated drawings

// Waveshare ESP32-C6-Pico (21 x 51 mm, Raspberry Pi Pico footprint). Drawn as on the
// Waveshare pinout image: USB-C at the top, header pin 40 (VBUS) top-left, header pin 1
// (GPIO16/TXD) top-right. GPIO pins are named by GPIO number, like Wokwi's ESP32-C6 boards.
fn esp32c6_pico() -> Drawing {
    let w = mm(21.0);
    let h = mm(51.0);
    let xl = mm(1.61);
    let xr = to_fixed(w - xl, 2);
    let y = |i: usize| mm(1.37 + 2.54 * i as f64);
    // [pin name, silkscreen label]; left column = header pins 40..21, right = 1..20.
    let left = [
        ("VBUS", "VBUS"),
        ("VSYS", "VSYS"),
        ("GND.1", "GND"),
        ("3V3_EN", "3V3_EN"),
        ("3V3", "3V3"),
        ("0", "GP0"),
        ("1", "GP1"),
        ("GND.2", "GND"),
        ("2", "GP2"),
        ("3", "GP3"),
        ("RUN", "RUN"),
        ("EXIO1", "EXIO1"),
        ("GND.3", "GND"),
        ("23", "GP23"),
        ("22", "GP22"),
        ("EXIO2", "EXIO2"),
        ("EXIO3", "EXIO3"),
        ("GND.4", "GND"),
        ("EXIO4", "EXIO4"),
        ("EXIO5", "EXIO5"),
    ];
    let right = [
        ("16", "GP16"),
        ("17", "GP17"),
        ("GND.5", "GND"),
        ("4", "GP4"),
        ("5", "GP5"),
        ("6", "GP6"),
        ("7", "GP7"),
        ("GND.6", "GND"),
        ("14", "GP14"),
        ("15", "GP15"),
        ("8", "GP8"),
        ("9", "GP9"),
        ("GND.7", "GND"),
        ("18", "GP18"),
        ("19", "GP19"),
        ("20", "GP20"),
        ("21", "GP21"),
        ("GND.8", "GND"),
        ("EXIO6", "EXIO6"),
        ("EXIO7", "EXIO7"),
    ];
    let mut pins: Vec<Pin> = left
        .iter()
        .enumerate()
        .map(|(i, (n, _))| pin(*n, xl, y(i)))
        .collect();
    pins.extend(
        right
            .iter()
            .enumerate()
            .map(|(i, (n, _))| pin(*n, xr, y(i))),
    );
    let font = r##"font-family="Arial, sans-serif" fill="#f4f4f4""##;
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{0}" height="{1}" viewBox="0 0 {0} {1}">"#,
        f(w),
        f(h)
    );
    s += &format!(
        r##"<rect x="0.3" y="0.3" width="{}" height="{}" rx="3" fill="#202124" stroke="#0c0c0c" stroke-width="0.6"/>"##,
        f(w - 0.6),
        f(h - 0.6)
    );
    for (x, col) in [(xl, &left), (xr, &right)] {
        for (i, (name, label)) in col.iter().enumerate() {
            let py = y(i);
            let edge = if x < w / 2.0 { 0.0 } else { w - 3.2 };
            s += &format!(
                r##"<rect x="{}" y="{}" width="3.2" height="5.2" fill="#d4af37"/>"##,
                f(edge),
                f(py - 2.6)
            );
            s += &format!(
                r##"<circle cx="{0}" cy="{1}" r="2.9" fill="#d4af37"/><circle cx="{0}" cy="{1}" r="1.5" fill="#111"/>"##,
                f(x),
                f(py)
            );
            let gnd = name.starts_with("GND");
            let lx = if x < w / 2.0 { x + 4.6 } else { x - 4.6 };
            let anchor = if x < w / 2.0 { "start" } else { "end" };
            s += &format!(
                r#"<text x="{}" y="{}" font-size="4.2" text-anchor="{}" {}{}>{}</text>"#,
                f(lx),
                f(py + 1.5),
                anchor,
                font,
                if gnd { r#" fill-opacity="0.7""# } else { "" },
                esc(label)
            );
        }
    }
    // USB-C receptacle, BOOT / RESET keys, RGB LED (GPIO8)
    let cx = w / 2.0;
    s += &format!(
        r##"<rect x="{}" y="-1.5" width="22" height="12" rx="3" fill="#b9bcc0" stroke="#7d8084" stroke-width="0.6"/>"##,
        f(cx - 11.0)
    );
    s += &format!(
        r##"<rect x="{}" y="2.5" width="16" height="4" rx="2" fill="#4a4d52"/>"##,
        f(cx - 8.0)
    );
    for (kx, kl) in [(cx - 9.5, "BOOT"), (cx + 9.5, "RESET")] {
        s += &format!(
            r##"<rect x="{}" y="16" width="9" height="7" rx="1" fill="#d9d9d9"/><circle cx="{}" cy="19.5" r="2.2" fill="#8a8a8a"/>"##,
            f(kx - 4.5),
            f(kx)
        );
        s += &format!(
            r#"<text x="{}" y="28" font-size="3" text-anchor="middle" {font}>{kl}</text>"#,
            f(kx)
        );
    }
    s += &format!(
        r##"<rect x="{}" y="33" width="6" height="6" rx="0.8" fill="#f0f0f0" stroke="#999" stroke-width="0.4"/><circle cx="{}" cy="36" r="1.8" fill="#fde9a6"/>"##,
        f(cx - 3.0),
        f(cx)
    );
    s += &format!(
        r#"<text x="{}" y="43.5" font-size="2.8" text-anchor="middle" {font}>RGB</text>"#,
        f(cx)
    );
    // board name, vertical
    s += &format!(
        r#"<text transform="translate({} 70) rotate(90)" font-size="6" font-weight="bold" {font}>ESP32-C6-Pico</text>"#,
        f(cx + 2.0)
    );
    // ESP32-C6-MINI-1 module with antenna area at the bottom
    let mx = cx - 12.0;
    s += &format!(
        r##"<rect x="{}" y="124" width="24" height="58" rx="1" fill="#c3c6ca" stroke="#8b8e92" stroke-width="0.6"/>"##,
        f(mx)
    );
    s += &format!(
        r##"<rect x="{}" y="168" width="24" height="14" fill="#2a2a2a"/>"##,
        f(mx)
    );
    s += &format!(
        r##"<path d="M {} 178 h 3 v -7 h 3 v 7 h 3 v -7 h 3 v 7 h 3 v -7 h 3" fill="none" stroke="#c9a24a" stroke-width="0.9"/>"##,
        f(mx + 3.0)
    );
    s += &format!(
        r##"<text transform="translate({} 129) rotate(90)" font-size="4" font-family="Arial, sans-serif" fill="#3b3e42">ESP32-C6-MINI-1</text>"##,
        f(cx + 1.6)
    );
    s += "</svg>";
    Drawing { w, h, pins, svg: s }
}

// Single-pole N-position rotary switch (`rotary-switch-1p<N>t`): common C plus positions
// 1..N, legs on the top edge (place it below the board it is wired to).
fn rotary_switch(n: usize) -> Drawing {
    let p = 9.6;
    let w = f64::max(84.0, p * n as f64 + 20.0);
    let body_r = 30.0;
    let legs = 18.0;
    let cx = w / 2.0;
    let cy = legs + body_r - 2.0;
    let h = cy + body_r + 1.0;
    let mut names = vec!["C".to_string()];
    names.extend((0..n).map(|i| (i + 1).to_string()));
    let x0 = cx - (p * (names.len() - 1) as f64) / 2.0;
    let pins: Vec<Pin> = names
        .iter()
        .enumerate()
        .map(|(i, nm)| pin(nm.clone(), to_fixed(x0 + p * i as f64, 2), 0.0))
        .collect();
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{0}" height="{1}" viewBox="0 0 {0} {1}">"#,
        f(w),
        f(h)
    );
    for pn in &pins {
        s += &format!(
            r##"<rect x="{}" y="0" width="2.8" height="{}" fill="#c9c9c9" stroke="#8d8d8d" stroke-width="0.4"/>"##,
            f(pn.x - 1.4),
            f(legs + 4.0)
        );
        s += &format!(
            r##"<text x="{}" y="{}" font-size="5" text-anchor="middle" font-family="Arial, sans-serif" font-weight="bold" fill="#333" stroke="#fff" stroke-width="1.6" paint-order="stroke">{}</text>"##,
            f(pn.x),
            f(legs - 6.0),
            esc(&pn.name)
        );
    }
    s += &format!(
        r##"<circle cx="{}" cy="{}" r="{}" fill="#5c5f63" stroke="#2f3134" stroke-width="1"/>"##,
        f(cx),
        f(cy),
        f(body_r)
    );
    // detent marks 1..N, 30 degrees apart, on an arc centred on the top
    let angle = |i: usize| {
        ((-90.0 - 15.0 * (n as f64 - 1.0) + 30.0 * i as f64) * std::f64::consts::PI) / 180.0
    };
    for i in 0..n {
        let a = angle(i);
        let r1 = body_r - 3.0;
        let r2 = body_r - 8.0;
        let tr = body_r - 13.0;
        s += &format!(
            r##"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="#fff" stroke-width="1.4"/>"##,
            f(cx + r1 * a.cos()),
            f(cy + r1 * a.sin()),
            f(cx + r2 * a.cos()),
            f(cy + r2 * a.sin())
        );
        s += &format!(
            r##"<text x="{}" y="{}" font-size="5.5" text-anchor="middle" font-family="Arial, sans-serif" fill="#fff">{}</text>"##,
            f(cx + tr * a.cos()),
            f(cy + tr * a.sin() + 2.0),
            i + 1
        );
    }
    let ka = angle(0);
    s += &format!(
        r##"<circle cx="{}" cy="{}" r="11" fill="#1b1b1b" stroke="#000" stroke-width="0.8"/>"##,
        f(cx),
        f(cy)
    );
    s += &format!(
        r##"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="#f2f2f2" stroke-width="2" stroke-linecap="round"/>"##,
        f(cx),
        f(cy),
        f(cx + 10.0 * ka.cos()),
        f(cy + 10.0 * ka.sin())
    );
    s += "</svg>";
    Drawing { w, h, pins, svg: s }
}

// 1xN wire-to-wire / wire-to-header connector (`connector-1x<N>`), contacts 2.54 mm apart
// vertically. Contact i has a cable-side pin `<i>.l` on the left edge and a mating-side pin
// `<i>.r` on the right edge (the same net, like wokwi-pushbutton's `1.l` / `1.r`). Pin 1 is
// marked with a triangle.
fn connector(n: usize) -> Drawing {
    let p = 9.6;
    let w = 26.0;
    let pad = 4.8;
    let h = to_fixed(p * (n as f64 - 1.0) + 2.0 * pad, 2);
    let y = |i: usize| to_fixed(pad + p * i as f64, 2);
    let mut pins = Vec::new();
    for i in 0..n {
        pins.push(pin(format!("{}.l", i + 1), 0.0, y(i)));
        pins.push(pin(format!("{}.r", i + 1), w, y(i)));
    }
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{0}" height="{1}" viewBox="0 0 {0} {1}">"#,
        f(w),
        f(h)
    );
    s += &format!(
        r##"<rect x="5" y="1" width="{}" height="{}" rx="1.5" fill="#2b2b2b" stroke="#000" stroke-width="0.6"/>"##,
        f(w - 10.0),
        f(h - 2.0)
    );
    for i in 0..n {
        let py = y(i);
        s += &format!(
            r##"<rect x="0" y="{}" width="{}" height="1.4" fill="#c9c9c9"/>"##,
            f(py - 0.7),
            f(w)
        );
        s += &format!(
            r##"<rect x="{}" y="{}" width="6.4" height="6.4" fill="#d4af37" stroke="#8a6d1a" stroke-width="0.4"/>"##,
            f(w / 2.0 - 3.2),
            f(py - 3.2)
        );
        s += &format!(
            r##"<text x="{}" y="{}" font-size="5" text-anchor="middle" font-family="Arial, sans-serif" font-weight="bold" fill="#222">{}</text>"##,
            f(w / 2.0),
            f(py + 1.8),
            i + 1
        );
    }
    s += &format!(
        r##"<path d="M 6 {} l 3 2.5 l -3 2.5 z" fill="#fff"/>"##,
        f(y(0) - 2.5)
    );
    s += "</svg>";
    Drawing { w, h, pins, svg: s }
}

// Waveshare RP2040-Zero (18 x 23.5 mm), top view with USB-C up, as on Waveshare's pinout
// image. Left header 5V..GP14, right header GP0..GP8, castellated bottom edge GP13..GP9.
// Labels are the silkscreen numbers. The ten underside pads (GND, GP17..GP25) are not drawn.
fn rp2040_zero() -> Drawing {
    let w = mm(18.0);
    let h = mm(23.5);
    let p = mm(2.54);
    let xl = mm(1.38);
    let xr = to_fixed(xl + 6.0 * p, 2);
    let y = |i: usize| to_fixed(mm(1.4) + p * i as f64, 2);
    let yb = to_fixed(h - mm(0.45), 2);
    let left = [
        ("5V", "5V"),
        ("GND", "GND"),
        ("3V3", "3V3"),
        ("GP29", "29"),
        ("GP28", "28"),
        ("GP27", "27"),
        ("GP26", "26"),
        ("GP15", "15"),
        ("GP14", "14"),
    ];
    let right: Vec<(String, String)> = (0..9).map(|i| (format!("GP{i}"), i.to_string())).collect();
    let bottom: Vec<(String, String, f64)> = [13, 12, 11, 10, 9]
        .iter()
        .enumerate()
        .map(|(i, n)| {
            (
                format!("GP{n}"),
                n.to_string(),
                to_fixed(xl + p * (i + 1) as f64, 2),
            )
        })
        .collect();
    let mut pins: Vec<Pin> = left
        .iter()
        .enumerate()
        .map(|(i, (n, _))| pin(*n, xl, y(i)))
        .collect();
    pins.extend(
        right
            .iter()
            .enumerate()
            .map(|(i, (n, _))| pin(n.clone(), xr, y(i))),
    );
    pins.extend(bottom.iter().map(|(n, _, x)| pin(n.clone(), *x, yb)));
    let font = r##"font-family="Arial, sans-serif" fill="#f4f4f4""##;
    let pad = |x: f64, py: f64, edge: char| {
        let mut p = if edge == 'b' {
            format!(
                r##"<rect x="{}" y="{}" width="5.2" height="{}" fill="#d4af37"/>"##,
                f(x - 2.6),
                f(py),
                f(h - py)
            )
        } else {
            format!(
                r##"<rect x="{}" y="{}" width="{}" height="5.2" fill="#d4af37"/>"##,
                f(if edge == 'l' { 0.0 } else { x }),
                f(py - 2.6),
                f(if edge == 'l' { x } else { w - x })
            )
        };
        p += &format!(
            r##"<circle cx="{0}" cy="{1}" r="2.8" fill="#d4af37"/><circle cx="{0}" cy="{1}" r="1.4" fill="#111"/>"##,
            f(x),
            f(py)
        );
        p
    };
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{0}" height="{1}" viewBox="0 0 {0} {1}">"#,
        f(w),
        f(h)
    );
    s += &format!(
        r##"<rect x="0.3" y="0.3" width="{}" height="{}" rx="2.5" fill="#2560b8" stroke="#163d78" stroke-width="0.6"/>"##,
        f(w - 0.6),
        f(h - 0.6)
    );
    for (i, (_, label)) in left.iter().enumerate() {
        s += &pad(xl, y(i), 'l');
        s += &format!(
            r#"<text x="{}" y="{}" font-size="3.6" {font}>{}</text>"#,
            f(xl + 4.2),
            f(y(i) + 1.3),
            esc(label)
        );
    }
    for (i, (_, label)) in right.iter().enumerate() {
        s += &pad(xr, y(i), 'r');
        s += &format!(
            r#"<text x="{}" y="{}" font-size="3.6" text-anchor="end" {font}>{}</text>"#,
            f(xr - 4.2),
            f(y(i) + 1.3),
            esc(label)
        );
    }
    for (_, label, x) in &bottom {
        s += &pad(*x, yb, 'b');
        s += &format!(
            r#"<text x="{}" y="{}" font-size="3.2" text-anchor="middle" {font}>{}</text>"#,
            f(*x),
            f(yb - 7.5),
            esc(label)
        );
    }
    // USB-C receptacle, BOOT / RESET keys, WS2812 RGB LED (GP16)
    let cx = w / 2.0;
    s += &format!(
        r##"<rect x="{}" y="-1.5" width="32" height="13" rx="3" fill="#b9bcc0" stroke="#7d8084" stroke-width="0.6"/>"##,
        f(cx - 16.0)
    );
    s += &format!(
        r##"<rect x="{}" y="3" width="24" height="4" rx="2" fill="#4a4d52"/>"##,
        f(cx - 12.0)
    );
    for (kx, kl) in [(cx - 8.0, "BOOT"), (cx + 8.0, "RESET")] {
        s += &format!(
            r#"<text x="{}" y="21" font-size="2.8" text-anchor="middle" {font}>{kl}</text>"#,
            f(kx)
        );
        s += &format!(
            r##"<rect x="{}" y="23" width="8" height="8" rx="1" fill="#d9d9d9"/><circle cx="{}" cy="27" r="2.2" fill="#8a8a8a"/>"##,
            f(kx - 4.0),
            f(kx)
        );
    }
    s += &format!(
        r##"<rect x="{}" y="36" width="6" height="6" rx="0.8" fill="#f0f0f0" stroke="#999" stroke-width="0.4"/><circle cx="{}" cy="39" r="1.8" fill="#fde9a6"/>"##,
        f(cx - 3.0),
        f(cx)
    );
    s += &format!(
        r#"<text x="{}" y="46" font-size="2.6" text-anchor="middle" {font}>RGB 16</text>"#,
        f(cx)
    );
    s += &format!(
        r#"<text x="{}" y="56" font-size="4.6" font-weight="bold" text-anchor="middle" {font}>RP2040</text>"#,
        f(cx)
    );
    s += &format!(
        r#"<text x="{}" y="62" font-size="4.6" font-weight="bold" text-anchor="middle" {font}>-Zero</text>"#,
        f(cx)
    );
    s += "</svg>";
    Drawing { w, h, pins, svg: s }
}

// BIGTREETECH TMC2209 V1.3 StepStick driver (15.24 x 20.32 mm), top view as on BTT's pinout
// image (potentiometer next to VM). Same footprint and pin positions as wokwi-a4988; pin
// names follow the BTT silkscreen: J1 = EN..DIR (left), J2 = VM..GND (right).
fn tmc2209() -> Drawing {
    let p = mm(2.54);
    let w = mm(15.24);
    let h = mm(20.32);
    let xl = p / 2.0;
    let xr = to_fixed(w - p / 2.0, 2);
    let y = |i: usize| to_fixed(p / 2.0 + p * i as f64, 2);
    let left = [
        ("EN", "EN"),
        ("MS1", "MS1"),
        ("MS2", "MS2"),
        ("PDN", "PDN"),
        ("PDN.2", "PDN"),
        ("CLK", "CLK"),
        ("STEP", "STEP"),
        ("DIR", "DIR"),
    ];
    let right = [
        ("VM", "VM"),
        ("GND.1", "GND"),
        ("A2", "A2"),
        ("A1", "A1"),
        ("B1", "B1"),
        ("B2", "B2"),
        ("VDD", "VDD"),
        ("GND.2", "GND"),
    ];
    let mut pins: Vec<Pin> = left
        .iter()
        .enumerate()
        .map(|(i, (n, _))| pin(*n, xl, y(i)))
        .collect();
    pins.extend(
        right
            .iter()
            .enumerate()
            .map(|(i, (n, _))| pin(*n, xr, y(i))),
    );
    let font = r##"font-family="Arial, sans-serif" fill="#f4f4f4""##;
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{0}" height="{1}" viewBox="0 0 {0} {1}">"#,
        f(w),
        f(h)
    );
    s += &format!(
        r##"<rect x="0.3" y="0.3" width="{}" height="{}" rx="1.5" fill="#161616" stroke="#000" stroke-width="0.6"/>"##,
        f(w - 0.6),
        f(h - 0.6)
    );
    // exposed thermal pad and potentiometer
    s += r##"<rect x="19.5" y="20" width="18.6" height="40" rx="1" fill="#e0aa22"/>"##;
    s += r##"<rect x="27" y="1.5" width="12" height="12" fill="#d4af37"/><rect x="28.5" y="3" width="9" height="9" fill="#f2f2f2"/>"##;
    s += r##"<circle cx="33" cy="7.5" r="3" fill="none" stroke="#555" stroke-width="0.7"/><path d="M 31 7.5 h 4 M 33 5.5 v 4" stroke="#555" stroke-width="0.7"/>"##;
    for (x, col, anchor, dx) in [(xl, &left, "start", 3.9), (xr, &right, "end", -3.9)] {
        for (i, (name, label)) in col.iter().enumerate() {
            let py = y(i);
            s += &if *name == "EN" || *name == "VM" {
                format!(
                    r##"<rect x="{}" y="{}" width="6" height="6" fill="#d4af37"/>"##,
                    f(x - 3.0),
                    f(py - 3.0)
                )
            } else {
                format!(
                    r##"<circle cx="{}" cy="{}" r="3" fill="#d4af37"/>"##,
                    f(x),
                    f(py)
                )
            };
            s += &format!(
                r##"<circle cx="{}" cy="{}" r="1.5" fill="#111"/>"##,
                f(x),
                f(py)
            );
            s += &format!(
                r#"<text x="{}" y="{}" font-size="3.8" text-anchor="{anchor}" {font}>{}</text>"#,
                f(x + dx),
                f(py + 1.4),
                esc(label)
            );
        }
    }
    s += &format!(
        r#"<text x="{}" y="66" font-size="2.1" text-anchor="middle" {font}>BIGTREETECH</text>"#,
        f(w / 2.0 + 0.2)
    );
    s += &format!(
        r#"<text x="{}" y="71.5" font-size="3.3" font-weight="bold" text-anchor="middle" {font}>TMC2209</text>"#,
        f(w / 2.0 + 0.2)
    );
    s += "</svg>";
    Drawing { w, h, pins, svg: s }
}

// AS5600 magnetic encoder breakout (common square module, ~23 x 23 mm), top view with the
// silkscreen of the usual blue/white board: VCC/OUT/GND on the left, DIR/SCL/SDA/GPO on the
// right (GPO is the chip's PGO pin). Header positions are simplified to the board edges.
// The dashed circle marks where the diametric magnet sits above the chip.
fn as5600() -> Drawing {
    let p = mm(2.54);
    let w = mm(23.0);
    let h = mm(23.0);
    let xl = mm(3.2);
    let xr = to_fixed(w - xl, 2);
    let c = h / 2.0;
    let left: Vec<(&str, f64)> = ["VCC", "OUT", "GND"]
        .iter()
        .enumerate()
        .map(|(i, n)| (*n, to_fixed(c + p * (i as f64 - 1.0), 2)))
        .collect();
    let right: Vec<(&str, f64)> = ["DIR", "SCL", "SDA", "GPO"]
        .iter()
        .enumerate()
        .map(|(i, n)| (*n, to_fixed(c + p * (i as f64 - 1.5), 2)))
        .collect();
    let mut pins: Vec<Pin> = left.iter().map(|(n, y)| pin(*n, xl, *y)).collect();
    pins.extend(right.iter().map(|(n, y)| pin(*n, xr, *y)));
    let font = r##"font-family="Arial, sans-serif" fill="#2b2f36""##;
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{0}" height="{1}" viewBox="0 0 {0} {1}">"#,
        f(w),
        f(h)
    );
    s += &format!(
        r##"<rect x="0.3" y="0.3" width="{}" height="{}" rx="5" fill="#e8eef7" stroke="#8a96a8" stroke-width="0.7"/>"##,
        f(w - 0.6),
        f(h - 0.6)
    );
    for hx in [mm(3.4), w - mm(3.4)] {
        for hy in [mm(3.4), h - mm(3.4)] {
            s += &format!(
                r##"<circle cx="{}" cy="{}" r="{}" fill="#fff" stroke="#b8c0cc" stroke-width="1.2"/>"##,
                f(hx),
                f(hy),
                f(mm(1.6))
            );
        }
    }
    // SOIC-8 chip with its leads, small passives, magnet outline
    let cx = w / 2.0;
    for i in 0..4 {
        let ly = c - 5.4 + 3.6 * i as f64;
        s += &format!(
            r##"<rect x="{0}" y="{1}" width="3.5" height="1.4" fill="#b0b0b0"/><rect x="{2}" y="{1}" width="3.5" height="1.4" fill="#b0b0b0"/>"##,
            f(cx - 12.5),
            f(ly - 0.7),
            f(cx + 9.0)
        );
    }
    s += &format!(
        r##"<rect x="{}" y="{}" width="18" height="15" rx="0.8" fill="#1e1e1e"/>"##,
        f(cx - 9.0),
        f(c - 7.5)
    );
    s += &format!(
        r##"<text x="{}" y="{}" font-size="3.2" text-anchor="middle" font-family="Arial, sans-serif" fill="#cfcfcf">AS5600</text>"##,
        f(cx),
        f(c + 1.0)
    );
    for (px, py) in [
        (cx - 9.0, 13.0),
        (cx, 13.0),
        (cx + 9.0, 13.0),
        (cx - 9.0, h - 13.0),
        (cx, h - 13.0),
        (cx + 9.0, h - 13.0),
    ] {
        s += &format!(
            r##"<rect x="{}" y="{}" width="4" height="7" fill="#c8a165" stroke="#7a6038" stroke-width="0.4"/>"##,
            f(px - 2.0),
            f(py - 3.5)
        );
    }
    s += &format!(
        r##"<circle cx="{}" cy="{}" r="{}" fill="none" stroke="#7a8597" stroke-width="0.6" stroke-dasharray="1.6 1.2"/>"##,
        f(cx),
        f(c),
        f(mm(3.0))
    );
    for (x, col, anchor, dx) in [(xl, &left, "start", 4.2), (xr, &right, "end", -4.2)] {
        for (i, (label, py)) in col.iter().enumerate() {
            let py = *py;
            s += &if i == 0 {
                format!(
                    r##"<rect x="{}" y="{}" width="6" height="6" fill="#d4af37"/>"##,
                    f(x - 3.0),
                    f(py - 3.0)
                )
            } else {
                format!(
                    r##"<circle cx="{}" cy="{}" r="3" fill="#d4af37"/>"##,
                    f(x),
                    f(py)
                )
            };
            s += &format!(
                r##"<circle cx="{}" cy="{}" r="1.5" fill="#fff"/>"##,
                f(x),
                f(py)
            );
            s += &format!(
                r#"<text x="{}" y="{}" font-size="3.8" font-weight="bold" text-anchor="{anchor}" {font}>{label}</text>"#,
                f(x + dx),
                f(py + 1.4)
            );
        }
    }
    s += "</svg>";
    Drawing { w, h, pins, svg: s }
}

type Generator = fn() -> Drawing;
const GENERATED: [(&str, Generator); 4] = [
    ("board-waveshare-esp32-c6-pico", esp32c6_pico),
    ("board-waveshare-rp2040-zero", rp2040_zero),
    ("board-bigtreetech-tmc2209", tmc2209),
    ("board-as5600", as5600),
];

// Families of generated parts with a size in the type name. `example` is what --list and
// --pins all show for the family.
struct Parametric {
    re: &'static str,
    min: usize,
    max: usize,
    make: fn(usize) -> Drawing,
    example: &'static str,
}

const PARAMETRIC: [Parametric; 2] = [
    Parametric {
        re: r"^rotary-switch-1p(\d+)t$",
        min: 2,
        max: 12,
        make: rotary_switch,
        example: "rotary-switch-1p6t",
    },
    Parametric {
        re: r"^connector-1x(\d+)$",
        min: 1,
        max: 20,
        make: connector,
        example: "connector-1x4",
    },
];

fn generated(t: &str) -> Option<Drawing> {
    if let Some((_, make)) = GENERATED.iter().find(|(n, _)| *n == t) {
        return Some(make());
    }
    static RES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        PARAMETRIC
            .iter()
            .map(|p| Regex::new(p.re).unwrap())
            .collect()
    });
    for (p, re) in PARAMETRIC.iter().zip(RES.iter()) {
        let Some(m) = re.captures(t) else { continue };
        // JS `+m[1]`: digits only, so a failed parse can only mean overflow (out of range).
        let Ok(n) = m[1].parse::<usize>() else {
            continue;
        };
        if n >= p.min && n <= p.max {
            return Some((p.make)(n));
        }
    }
    None
}

// ---------------------------------------------------------------- generic modules

// Pin lists (from the Wokwi docs) for parts we cannot draw faithfully. They are rendered
// as labelled modules so the wiring is still readable and the pin names stay valid.
pub const KNOWN_PINS: [(&str, &[&str]); 12] = [
    ("board-ssd1306", &["GND", "VCC", "SCL", "SDA"]),
    ("board-bmp180", &["VCC", "GND", "SCL", "SDA"]),
    (
        "board-mfrc522",
        &["SDA", "SCK", "MOSI", "MISO", "IRQ", "GND", "RST", "3.3V"],
    ),
    ("board-grove-oled-sh1107", &["GND", "VCC", "SDA", "SCL"]),
    (
        "wokwi-max7219-matrix",
        &["VCC", "GND", "DIN", "CS", "CLK", "DOUT"],
    ),
    (
        "wokwi-led-strip",
        &["VDD", "DIN", "VSS", "VDD.2", "DOUT", "VSS.2"],
    ),
    ("wokwi-led-matrix", &["VDD", "DIN", "VSS", "DOUT"]),
    ("wokwi-ds18b20", &["GND", "DQ", "VCC"]),
    (
        "wokwi-nlsf595",
        &[
            "SI", "SCK", "RCK", "OE", "QA", "QB", "QC", "QD", "QE", "QF", "QG", "QH", "SQH",
            "SCLR", "GND", "VCC",
        ],
    ),
    ("wokwi-clock-generator", &["CLK"]),
    (
        "wokwi-logic-analyzer",
        &["D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7", "GND"],
    ),
    (
        "wokwi-nokia-5110-screen",
        &["RST", "CE", "DC", "DIN", "CLK", "VCC", "BL", "GND"],
    ),
];

fn known_pins(t: &str) -> Option<&'static [&'static str]> {
    KNOWN_PINS.iter().find(|(n, _)| *n == t).map(|(_, p)| *p)
}

pub fn generic_module(t: &str, pin_names: &[String]) -> (f64, f64, Vec<Pin>, String) {
    static PREFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(wokwi|board)-").unwrap());
    let label = PREFIX.replace(t, "").into_owned();
    let n = pin_names.len().max(1) as f64;
    let p = 9.6;
    let w = (n * p + 16.0)
        .max(label.encode_utf16().count() as f64 * 7.0 + 20.0)
        .max(70.0);
    let h = 62.0;
    let x0 = (w - (n - 1.0) * p) / 2.0;
    let pins: Vec<Pin> = pin_names
        .iter()
        .enumerate()
        .map(|(i, name)| pin(name.clone(), to_fixed(x0 + i as f64 * p, 2), 3.0))
        .collect();
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{0}" height="{1}" viewBox="0 0 {0} {1}">"#,
        f(w),
        f(h)
    );
    s += &format!(
        r##"<rect x="0.5" y="6" width="{}" height="{}" rx="4" fill="#1d5fa8" stroke="#123c6b"/>"##,
        f(w - 1.0),
        f(h - 6.5)
    );
    for pn in &pins {
        s += &format!(
            r##"<rect x="{}" y="0" width="2" height="8" fill="#c9c9c9"/>"##,
            f(pn.x - 1.0)
        );
        s += &format!(
            r##"<rect x="{}" y="6" width="7.2" height="7.2" fill="#222"/>"##,
            f(pn.x - 3.6)
        );
        s += &format!(
            r##"<text x="{0}" y="16" transform="rotate(90 {0} 16)" font-family="sans-serif" font-size="5.5" fill="#fff">{1}</text>"##,
            f(pn.x),
            esc(&pn.name)
        );
    }
    s += &format!(
        r##"<text x="{}" y="{}" text-anchor="middle" font-family="sans-serif" font-size="9" font-weight="bold" fill="#fff">{}</text>"##,
        f(w / 2.0),
        f(h - 8.0),
        esc(&label)
    );
    s += "</svg>";
    (w, h, pins, s)
}

// ---------------------------------------------------------------- boards (wokwi-boards cache)

fn read_json_loose(file: &Path) -> Result<serde_json::Value> {
    static RES: LazyLock<[Regex; 3]> = LazyLock::new(|| {
        [
            Regex::new(r"(?s)/\*.*?\*/").unwrap(),
            Regex::new(r#"(?m)(^|[^:"'])//[^\n]*"#).unwrap(),
            Regex::new(r",(\s*[}\]])").unwrap(),
        ]
    });
    let [block, line, trailing] = &*RES;
    let t =
        std::fs::read_to_string(file).with_context(|| format!("cannot read {}", file.display()))?;
    let t = block.replace_all(&t, "");
    let t = line.replace_all(&t, "$1");
    let t = trailing.replace_all(&t, "$1");
    serde_json::from_str(&t).with_context(|| format!("invalid JSON in {}", file.display()))
}

const BOARD_ALIASES: [(&str, &str); 3] = [
    ("wokwi-pi-pico-w", "pi-pico-w"),
    ("wokwi-ds18b20", "ds18b20"),
    ("wokwi-nokia-5110-screen", "nokia-5110"),
];

fn board_dir_for(t: &str) -> Option<PathBuf> {
    let boards = boards_dir()?;
    let name = BOARD_ALIASES
        .iter()
        .find(|(a, _)| *a == t)
        .map(|(_, n)| *n)
        .or_else(|| t.strip_prefix("board-"))?;
    let dir = boards.join(name);
    (dir.join("board.json").exists() && dir.join("board.svg").exists()).then_some(dir)
}

/// Folders holding custom part files, in priority order: `boards/` in `project` (the
/// diagram's folder), then the per-user library. Only existing folders are returned.
pub fn custom_dirs(project: &Path) -> Vec<PathBuf> {
    [Some(project.join("boards")), user_boards_dir()]
        .into_iter()
        .flatten()
        .filter(|d| d.is_dir())
        .collect()
}

/// The custom part folder for `board-<name>`. A folder with a board.json is taken even
/// without board.svg, so the missing file is reported instead of silently ignored.
fn custom_dir_for(t: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let name = t.strip_prefix("board-")?;
    dirs.iter()
        .map(|d| d.join(name))
        .find(|d| d.join("board.json").is_file())
}

/// A part read from board.json + board.svg.
struct Board {
    drawing: Drawing,
    mcu: bool,
    perfboard: Value,
}

impl Board {
    fn into_def(self, source: Source) -> PartDef {
        PartDef {
            mcu: self.mcu,
            perfboard: self.perfboard,
            ..self.drawing.into_def(source)
        }
    }
}

fn board(dir: &Path) -> Result<Board> {
    let json = dir.join("board.json");
    let def = read_json_loose(&json)?;
    let svg = std::fs::read_to_string(dir.join("board.svg"))
        .with_context(|| format!("cannot read {}", dir.join("board.svg").display()))?;
    let length = |v: Option<&serde_json::Value>, what: &str| {
        v.and_then(serde_json::Value::as_f64)
            .map(mm)
            .ok_or_else(|| anyhow!("{}: {what} must be a number (mm)", json.display()))
    };
    let pins = match def.get("pins") {
        Some(serde_json::Value::Object(m)) => m
            .iter()
            .map(|(name, p)| {
                Ok(pin(
                    name.clone(),
                    length(p.get("x"), &format!("pins.{name}.x"))?,
                    length(p.get("y"), &format!("pins.{name}.y"))?,
                ))
            })
            .collect::<Result<_>>()?,
        _ => Vec::new(),
    };
    Ok(Board {
        drawing: Drawing {
            w: length(def.get("width"), "width")?,
            h: length(def.get("height"), "height")?,
            pins,
            svg,
        },
        mcu: def.get("mcu").is_some_and(js_truthy),
        perfboard: def.get("perfboard").cloned().unwrap_or(Value::Null),
    })
}

/// Authoring mistakes in a custom part that would make it render wrongly.
fn custom_issues(dir: &Path, d: &Drawing) -> Vec<String> {
    static ROOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<svg\b[^>]*>").unwrap());
    static ATTR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?:^|\s)(width|height|viewBox)\s*=\s*["']([^"']*)["']"#).unwrap()
    });
    let svg_file = dir.join("board.svg");
    let mut out = Vec::new();
    match ROOT.find(&d.svg) {
        None => out.push(format!("{} has no <svg> root element", svg_file.display())),
        Some(root) => {
            let mut view_box = false;
            let mut mm_size = 0;
            for c in ATTR.captures_iter(root.as_str()) {
                let (attr, value) = (&c[1], c[2].trim());
                if attr == "viewBox" {
                    view_box = true;
                    continue;
                }
                let Some(v) = value
                    .strip_suffix("mm")
                    .and_then(|v| v.trim().parse::<f64>().ok())
                else {
                    continue;
                };
                mm_size += 1;
                let (json_px, key) = if attr == "width" {
                    (d.w, "width")
                } else {
                    (d.h, "height")
                };
                if (mm(v) - json_px).abs() > 0.5 {
                    out.push(format!(
                        r#"{} {key}="{value}" does not match board.json {key} {} mm"#,
                        svg_file.display(),
                        to_fixed(json_px / MM, 2)
                    ));
                }
            }
            if !view_box && mm_size < 2 {
                out.push(format!(
                    "{} needs a viewBox (or width and height in mm), otherwise the drawing is not scaled to the board size",
                    svg_file.display()
                ));
            }
        }
    }
    if d.pins.is_empty() {
        out.push(format!(
            "{} defines no pins",
            dir.join("board.json").display()
        ));
    }
    for p in &d.pins {
        if p.x < -0.5 || p.y < -0.5 || p.x > d.w + 0.5 || p.y > d.h + 0.5 {
            out.push(format!(
                "pin {} at ({}, {}) mm lies outside the {} x {} mm board",
                p.name,
                to_fixed(p.x / MM, 2),
                to_fixed(p.y / MM, 2),
                to_fixed(d.w / MM, 2),
                to_fixed(d.h / MM, 2)
            ));
        }
    }
    out
}

// ---------------------------------------------------------------- lookup

pub const ELEMENTS_BUNDLE: &str = include_str!("../assets/wokwi-elements/wokwi-elements.bundle.js");

/// Candidate custom-element names found in the bundle; the browser confirms which are real.
pub fn element_tag_candidates() -> &'static [String] {
    static TAGS: LazyLock<Vec<String>> = LazyLock::new(|| {
        let re = Regex::new(r#"["'`](wokwi-[a-z0-9-]+)["'`]"#).unwrap();
        let mut seen = HashSet::new();
        re.captures_iter(ELEMENTS_BUNDLE)
            .map(|c| c[1].to_string())
            .filter(|t| seen.insert(t.clone()))
            .collect()
    });
    &TAGS
}

/// Resolve a part type to a renderable definition.
/// For "element" parts, size and pins are measured in the browser.
pub fn resolve_part(
    t: &str,
    referenced_pins: &[String],
    element_tags: &HashSet<String>,
    custom: &[PathBuf],
) -> Result<PartDef> {
    if t == "wokwi-text" {
        return Ok(PartDef {
            source: Source::Text,
            w: None,
            h: None,
            pins: Vec::new(),
            svg: None,
            known: false,
            issues: Vec::new(),
            mcu: false,
            perfboard: Value::Null,
        });
    }
    if let Some(dir) = custom_dir_for(t, custom) {
        let d = board(&dir)?;
        let issues = custom_issues(&dir, &d.drawing);
        let mut def = d.into_def(Source::Custom);
        def.issues = issues;
        return Ok(def);
    }
    if let Some(d) = breadboard(t) {
        return Ok(d.into_def(Source::Builtin));
    }
    if let Some(d) = builtin_svg(t) {
        return Ok(d.into_def(Source::Builtin));
    }
    if let Some(d) = generated(t) {
        return Ok(d.into_def(Source::Builtin));
    }
    if element_tags.contains(t) {
        return Ok(PartDef {
            source: Source::Element,
            w: None,
            h: None,
            pins: Vec::new(),
            svg: None,
            known: false,
            issues: Vec::new(),
            mcu: false,
            perfboard: Value::Null,
        });
    }
    if let Some(dir) = board_dir_for(t) {
        return Ok(board(&dir)?.into_def(Source::Board));
    }
    let known = known_pins(t);
    let names: Vec<String> = match known {
        Some(k) => k.iter().map(|s| s.to_string()).collect(),
        None => {
            let mut seen = HashSet::new();
            referenced_pins
                .iter()
                .filter(|p| seen.insert(p.as_str()))
                .cloned()
                .collect()
        }
    };
    let (w, h, pins, svg) = generic_module(t, &names);
    Ok(PartDef {
        source: Source::Generic,
        w: Some(w),
        h: Some(h),
        pins,
        svg: Some(svg),
        known: known.is_some(),
        issues: Vec::new(),
        mcu: false,
        perfboard: Value::Null,
    })
}

pub struct TypeInfo {
    pub type_: String,
    pub source: Source,
}

/// Every drawable type. A name is listed once, with the source `resolve_part` uses for it.
pub fn list_types(element_tags: &HashSet<String>, custom: &[PathBuf]) -> Vec<TypeInfo> {
    let mut out: Vec<TypeInfo> = Vec::new();
    let mut push = |t: &str, source: Source| {
        if !out.iter().any(|o| o.type_ == t) {
            out.push(TypeInfo {
                type_: t.to_string(),
                source,
            })
        }
    };
    for dir in custom {
        let Ok(rd) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut names: Vec<String> = rd
            .filter_map(|e| e.ok())
            .filter(|e| e.path().join("board.json").is_file())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for d in names {
            push(&format!("board-{d}"), Source::Custom);
        }
    }
    for (t, _, _) in BB_TYPES {
        push(t, Source::Builtin);
    }
    for t in BUILTIN_SVG
        .iter()
        .copied()
        .chain(GENERATED.iter().map(|(n, _)| *n))
        .chain(PARAMETRIC.iter().map(|p| p.example))
    {
        push(t, Source::Builtin);
    }
    push("wokwi-text", Source::Text);
    // Keep the bundle's order for determinism before the stable sort.
    for t in element_tag_candidates()
        .iter()
        .filter(|t| element_tags.contains(*t))
    {
        push(t, Source::Element);
    }
    if let Some(dir) = boards_dir()
        && let Ok(rd) = std::fs::read_dir(&dir)
    {
        let mut names: Vec<String> = rd
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for d in names {
            if dir.join(&d).join("board.json").exists() {
                push(&format!("board-{d}"), Source::Board);
            }
        }
    }
    for (t, _) in KNOWN_PINS {
        push(t, Source::Generic);
    }
    out.sort_by(|a, b| a.type_.cmp(&b.type_));
    out
}
