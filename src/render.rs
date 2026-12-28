// The three commands: render a diagram (with report and optional auto-routing), list a
// part's pins, list every drawable part type.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::Result;
use chromiumoxide::Page;
use regex::Regex;
use serde_json::{Value, json};

use crate::autoroute::autoroute;
use crate::browser::{
    DrawArgs, DrawBox, Measured, PageSpec, Session, confirmed_tags, draw_and_screenshot, open_page,
    place_parts,
};
use crate::parts::{BBox, PartDef, Pin, Pt, Source, custom_dirs, list_types, resolve_part};
use crate::route::{check_layout, part_box, pin_position, route_wire};
use crate::setup::user_boards_dir;
use crate::util::{
    esc, fmt_num as f, js_number_or_zero, js_round, js_string, js_truthy, num, round2,
};

pub struct Args {
    pub help: bool,
    pub out: Option<String>,
    pub scale: f64,
    pub padding: f64,
    pub bg: String,
    pub labels: bool,
    pub grid: bool,
    pub show_pins: bool,
    pub autoroute: bool,
    pub reroute: bool,
    pub check: bool,
    pub strict: bool,
    pub json: bool,
    pub list: bool,
    pub pins: Option<String>,
    pub attrs: Option<Value>,
    pub input: Option<String>,
    pub setup_boards: bool,
    pub setup_browser: bool,
}

/// A measured part.
pub struct Part {
    pub id: String,
    pub type_: String,
    pub attrs: Value,
    /// board.json names a microcontroller
    pub mcu: bool,
    /// the `perfboard` key of board.json (`Null` when absent)
    pub perfboard: Value,
    pub hide: bool,
    pub left: f64,
    pub top: f64,
    pub rotate: f64,
    pub source: Source,
    pub w: f64,
    pub h: f64,
    pub pins: Vec<Pin>,
    pub is_breadboard: bool,
    pub bbox: BBox,
    /// pin name -> index of the last pin with that name (JS `new Map(pins.map(...))`)
    pub pin_map: HashMap<String, usize>,
    /// distinct pin names in first-seen order (the Map's key order)
    pub pin_names: Vec<String>,
}

pub struct End {
    pub part: String,
    pub pin: String,
    pub key: String,
    pub pos: Pt,
    pub pin_def: Pin,
}

pub struct Wire {
    pub label: String,
    pub from: End,
    pub to: End,
    pub color: String,
    pub visible: bool,
    pub points: Vec<Pt>,
    pub steps: Vec<Value>,
    pub idx: usize,
}

/// A diagram with every part drawn in the page and measured, and every connection resolved.
pub struct Loaded {
    pub parts: Vec<Part>,
    pub wires: Vec<Wire>,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
}

/// Serialise like the Wokwi editor: one part / connection per line.
pub fn format_diagram(d: &Value) -> String {
    let Value::Object(map) = d else {
        return serde_json::to_string_pretty(d).unwrap() + "\n";
    };
    let mut lines = vec!["{".to_string()];
    let n = map.len();
    for (ki, (k, v)) in map.iter().enumerate() {
        let comma = if ki < n - 1 { "," } else { "" };
        match v {
            Value::Array(items) if k == "parts" || k == "connections" => {
                if items.is_empty() {
                    lines.push(format!("  \"{k}\": []{comma}"));
                    continue;
                }
                lines.push(format!("  \"{k}\": ["));
                for (i, item) in items.iter().enumerate() {
                    let t = serde_json::to_string(item).unwrap();
                    let t = if k == "connections" {
                        space_connection(&t)
                    } else {
                        space_part(&t)
                    };
                    lines.push(format!(
                        "    {t}{}",
                        if i < items.len() - 1 { "," } else { "" }
                    ));
                }
                lines.push(format!("  ]{comma}"));
            }
            _ => {
                let key = serde_json::to_string(k).unwrap();
                let val = serde_json::to_string_pretty(v)
                    .unwrap()
                    .replace('\n', "\n  ");
                lines.push(format!("  {key}: {val}{comma}"));
            }
        }
    }
    lines.push("}".to_string());
    lines.join("\n") + "\n"
}

/// `.replace(/^\{/, '{ ').replace(/\}$/, ' }').replace(/,"/g, ', "').replace(/":/g, '": ')`
fn space_part(t: &str) -> String {
    let t = match t.strip_prefix('{') {
        Some(r) => format!("{{ {r}"),
        None => t.to_string(),
    };
    let t = match t.strip_suffix('}') {
        Some(r) => format!("{r} }}"),
        None => t,
    };
    t.replace(",\"", ", \"").replace("\":", "\": ")
}

/// `.replace(/^\[/, '[ ').replace(/\]$/, ' ]').replace(/,(?=["\[])/g, ', ').replace(/\[(?=")/g, '[ ').replace(/"\]/g, '" ]')`
fn space_connection(t: &str) -> String {
    let t = match t.strip_prefix('[') {
        Some(r) => format!("[ {r}"),
        None => t.to_string(),
    };
    let t = match t.strip_suffix(']') {
        Some(r) => format!("{r} ]"),
        None => t,
    };
    let lookahead = |t: &str, c: char, next: &[char], with: &str| {
        let mut out = String::with_capacity(t.len() + 8);
        let mut it = t.chars().peekable();
        while let Some(ch) = it.next() {
            if ch == c && it.peek().is_some_and(|n| next.contains(n)) {
                out.push_str(with);
            } else {
                out.push(ch);
            }
        }
        out
    };
    let t = lookahead(&t, ',', &['"', '['], ", ");
    let t = lookahead(&t, '[', &['"'], "[ ");
    t.replace("\"]", "\" ]")
}

fn closest(name: &str, names: &[String], n: usize) -> Vec<String> {
    static NORM: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(gpio|gp|io|pin|d)([0-9])").unwrap());
    static ALNUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^a-z0-9]").unwrap());
    let lc = name.to_lowercase();
    let norm = |v: &str| NORM.replace(&v.to_lowercase(), "$2").into_owned();
    let score = |c: &str| -> f64 {
        let l = c.to_lowercase();
        if l == lc {
            return 0.0;
        }
        if norm(c) == norm(name) {
            return 0.5;
        }
        if l.starts_with(&lc) || lc.starts_with(&l) {
            return 1.0;
        }
        if ALNUM.replace_all(&l, "") == ALNUM.replace_all(&lc, "") {
            return 1.0;
        }
        if l.contains(&lc) || lc.contains(&l) {
            return 2.0;
        }
        3.0 + (l.encode_utf16().count() as f64 - lc.encode_utf16().count() as f64).abs()
    };
    let mut scored: Vec<(f64, &String)> = names.iter().map(|c| (score(c), c)).collect();
    scored.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    scored.into_iter().take(n).map(|(_, c)| c.clone()).collect()
}

struct Opts {
    grid: bool,
    show_pins: bool,
    labels: bool,
}

fn wire_svg(wires: &[Wire], bx: &DrawBox, opts: &Opts, parts: &[Part]) -> String {
    let (ww, hh) = (bx.x2 - bx.x1, bx.y2 - bx.y1);
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{0}" height="{1}" viewBox="{2} {3} {0} {1}" style="position:absolute;left:{2}px;top:{3}px;pointer-events:none;overflow:visible">"#,
        f(ww),
        f(hh),
        f(bx.x1),
        f(bx.y1)
    );
    if opts.grid {
        let step = 50.0;
        let mut x = (bx.x1 / step).ceil() * step;
        while x <= bx.x2 {
            let axis = x == 0.0;
            s += &format!(
                r#"<line x1="{0}" x2="{0}" y1="{1}" y2="{2}" stroke="{3}" stroke-width="{4}"/>"#,
                f(x),
                f(bx.y1),
                f(bx.y2),
                if axis { "#e66" } else { "#9cf" },
                if axis { "0.8" } else { "0.4" }
            );
            s += &format!(
                r##"<text x="{}" y="{}" font-size="8" fill="#48a">{}</text>"##,
                f(x + 2.0),
                f(bx.y1 + 9.0),
                f(x)
            );
            x += step;
        }
        let mut y = (bx.y1 / step).ceil() * step;
        while y <= bx.y2 {
            let axis = y == 0.0;
            s += &format!(
                r#"<line y1="{0}" y2="{0}" x1="{1}" x2="{2}" stroke="{3}" stroke-width="{4}"/>"#,
                f(y),
                f(bx.x1),
                f(bx.x2),
                if axis { "#e66" } else { "#9cf" },
                if axis { "0.8" } else { "0.4" }
            );
            s += &format!(
                r##"<text y="{}" x="{}" font-size="8" fill="#48a">{}</text>"##,
                f(y - 2.0),
                f(bx.x1 + 2.0),
                f(y)
            );
            y += step;
        }
    }
    for w in wires.iter().filter(|w| w.visible) {
        let d = format!(
            "M{}",
            w.points
                .iter()
                .map(|p| format!("{} {}", f(p.x), f(p.y)))
                .collect::<Vec<_>>()
                .join("L")
        );
        s += &format!(
            r#"<path d="{d}" fill="none" stroke="rgba(0,0,0,0.35)" stroke-width="4.2" stroke-linejoin="round" stroke-linecap="round"/>"#
        );
        s += &format!(
            r#"<path d="{d}" fill="none" stroke="{}" stroke-width="3" stroke-linejoin="round" stroke-linecap="round"/>"#,
            w.color
        );
    }
    for w in wires.iter().filter(|w| w.visible) {
        for p in [w.points[0], w.points[w.points.len() - 1]] {
            s += &format!(
                r#"<circle cx="{}" cy="{}" r="2.4" fill="{}" stroke="rgba(0,0,0,0.45)" stroke-width="0.8"/>"#,
                f(p.x),
                f(p.y),
                w.color
            );
        }
    }
    if opts.show_pins {
        for p in parts.iter().filter(|p| !p.hide) {
            for pin in &p.pins {
                let q = pin_position(p, pin.x, pin.y);
                s += &format!(
                    r##"<circle cx="{}" cy="{}" r="1.6" fill="#f0f" stroke="#fff" stroke-width="0.5"/>"##,
                    f(q.x),
                    f(q.y)
                );
                if !p.is_breadboard {
                    s += &format!(
                        r##"<text x="{}" y="{}" font-size="5" font-family="Arial" fill="#a0a" stroke="#fff" stroke-width="1.5" paint-order="stroke">{}</text>"##,
                        f(q.x + 2.5),
                        f(q.y - 2.5),
                        esc(&pin.name)
                    );
                }
            }
        }
    }
    if opts.labels {
        // Each label sits on its own wire, starting a few px from the pin, so labels of
        // neighbouring header pins never collide.
        let mut seen = HashSet::new();
        let t = r##"font-size="7" font-family="Arial" fill="#111" stroke="#fff" stroke-width="2.6" paint-order="stroke" dominant-baseline="central""##;
        for w in wires.iter().filter(|w| w.visible) {
            let n = w.points.len();
            let ends = [
                (&w.from, w.points[0], w.points.get(1)),
                (
                    &w.to,
                    w.points[n - 1],
                    n.checked_sub(2).map(|i| &w.points[i]),
                ),
            ];
            for (end, p, q) in ends {
                let Some(q) = q else { continue };
                if seen.contains(&end.key) {
                    continue;
                }
                seen.insert(end.key.clone());
                let sign = |v: f64| {
                    if v > 0.0 {
                        1.0
                    } else if v < 0.0 {
                        -1.0
                    } else {
                        0.0
                    }
                };
                let (dx, dy) = (sign(q.x - p.x), sign(q.y - p.y));
                if dx != 0.0 {
                    s += &format!(
                        r#"<text x="{}" y="{}" text-anchor="{}" {t}>{}</text>"#,
                        f(p.x + dx * 5.0),
                        f(p.y),
                        if dx > 0.0 { "start" } else { "end" },
                        esc(&end.pin)
                    );
                } else {
                    let y = p.y + dy * 5.0;
                    s += &format!(
                        r#"<text x="{0}" y="{1}" transform="rotate(-90 {0} {1})" text-anchor="{2}" {t}>{3}</text>"#,
                        f(p.x),
                        f(y),
                        if dy < 0.0 { "start" } else { "end" },
                        esc(&end.pin)
                    );
                }
            }
        }
    }
    s + "</svg>"
}

/// A part at the origin, unrotated, for `--pins`.
fn page_spec<'a>(t: &'a str, def: &'a PartDef, attrs: &'a Value) -> PageSpec<'a> {
    PageSpec {
        id: "p",
        type_: t,
        attrs,
        hide: false,
        left: 0.0,
        top: 0.0,
        rotate: 0.0,
        source: def.source,
        svg: def.svg.as_deref(),
        w: def.w,
        h: def.h,
    }
}

/// The folder whose `boards/` holds the project's custom parts: the diagram's folder when a
/// diagram is given, else the current directory.
pub fn project_dir(input: Option<&str>) -> PathBuf {
    input
        .map(Path::new)
        .and_then(Path::parent)
        .unwrap_or(Path::new(""))
        .to_path_buf()
}

pub async fn cmd_pins(session: &Session, t: &str, attrs: &Value, project: &Path) -> Result<()> {
    let custom = custom_dirs(project);
    let page = open_page(session, 1.0).await?;
    let tags = confirmed_tags(&page).await?;
    let spec = page_spec;
    let size = |def: &PartDef, m: &Measured| {
        (
            def.w.filter(|v| *v != 0.0).unwrap_or(m.w),
            def.h.filter(|v| *v != 0.0).unwrap_or(m.h),
        )
    };
    if t == "all" {
        // Compact reference of every type: name, size and pin names (used to build references/parts.md)
        let empty = json!({});
        for it in list_types(&tags, &custom) {
            let def = resolve_part(&it.type_, &[], &tags, &custom)?;
            let m = place_parts(&page, &[spec(&it.type_, &def, &empty)])
                .await?
                .remove(0);
            let pins = if def.source == Source::Element {
                m.pins.clone().unwrap_or_default()
            } else {
                def.pins.clone()
            };
            let (w, h) = size(&def, &m);
            let mut names: Vec<String> = pins.iter().map(|p| p.name.clone()).collect();
            if it.type_.contains("breadboard") {
                let rails = names.iter().any(|n| n.starts_with("tp."));
                names = vec!["<col>t.a..e".into(), "<col>b.f..j".into()];
                if rails {
                    names.extend(["tp.N", "tn.N", "bn.N", "bp.N"].map(String::from));
                }
            }
            let list = if names.is_empty() {
                "(none)".to_string()
            } else {
                names.join(", ")
            };
            println!(
                "### {}\nsource: {} | size: {} x {} px\npins: {}\n",
                it.type_,
                it.source.as_str(),
                f(js_round(w)),
                f(js_round(h)),
                list
            );
        }
        page.close().await?;
        return Ok(());
    }
    let def = resolve_part(t, &[], &tags, &custom)?;
    let m = place_parts(&page, &[spec(t, &def, attrs)]).await?.remove(0);
    let pins = if def.source == Source::Element {
        m.pins.clone().unwrap_or_default()
    } else {
        def.pins.clone()
    };
    let (w, h) = size(&def, &m);
    println!(
        "{t}  [source: {}]  size {} x {} px  (pin coordinates relative to the part's top-left, unrotated)",
        def.source.as_str(),
        f(round2(w)),
        f(round2(h))
    );
    if def.source == Source::Generic {
        println!(
            "{}",
            if def.known {
                "  (drawn as a generic labelled module - pin names are from the Wokwi docs)"
            } else {
                "  (unknown type - drawn as a placeholder whose pins are whatever the connections use)"
            }
        );
    }
    for issue in &def.issues {
        println!("  WARNING: {issue}");
    }
    if pins.is_empty() {
        println!("  no pins");
    }
    let lines: Vec<String> = pins
        .iter()
        .map(|p| format!("{} ({},{})", p.name, f(round2(p.x)), f(round2(p.y))))
        .collect();
    for chunk in lines.chunks(4) {
        println!(
            "  {}",
            chunk.iter().map(|l| format!("{l:<24}")).collect::<String>()
        );
    }
    page.close().await?;
    Ok(())
}

pub async fn cmd_list(session: &Session, project: &Path) -> Result<()> {
    let page = open_page(session, 1.0).await?;
    let tags = confirmed_tags(&page).await?;
    page.close().await?;
    let items = list_types(&tags, &custom_dirs(project));
    let mut by: HashMap<Source, Vec<&str>> = HashMap::new();
    for it in &items {
        by.entry(it.source).or_default().push(&it.type_);
    }
    let titles = [
        (Source::Custom, "custom (your part files)"),
        (Source::Element, "element (Wokwi Elements library)"),
        (Source::Builtin, "builtin (shipped drawings, breadboards)"),
        (Source::Board, "board (from wokwi-boards cache)"),
        (Source::Text, "text label"),
        (
            Source::Generic,
            "generic (labelled module, known pin names)",
        ),
    ];
    for (k, title) in titles {
        let Some(list) = by.get(&k) else { continue };
        println!("\n{title}:");
        println!("  {}", list.join("\n  "));
    }
    if !by.contains_key(&Source::Board) {
        println!(
            "\n(board-* types such as board-esp32-devkit-c-v4: run \"wokwi-diagram --setup-boards\" to enable)"
        );
    }
    println!(
        "\n(custom parts: board-<name> is read from <name>/board.json + board.svg in {} or {})",
        project.join("boards").display(),
        user_boards_dir().map_or_else(|| "-".to_string(), |d| d.display().to_string())
    );
    Ok(())
}

fn conn_end(v: &Value) -> Option<(String, String)> {
    let s = v.as_str()?;
    let i = s.find(':')?;
    Some((s[..i].to_string(), s[i + 1..].to_string()))
}

/// The absolute path and the content of a diagram file.
pub fn read_diagram(input: &str) -> std::result::Result<(PathBuf, Value), String> {
    let fail = |e: String| format!("cannot read {input}: {e}");
    let path = std::path::absolute(input).map_err(|e| fail(e.to_string()))?;
    let text = std::fs::read_to_string(&path).map_err(|e| fail(e.to_string()))?;
    let diagram = serde_json::from_str(&text).map_err(|e| fail(e.to_string()))?;
    Ok((path, diagram))
}

/// Resolve, place and measure every part of `diagram` in `page`, and resolve its connections.
/// `project` is the folder whose `boards/` holds custom parts.
pub async fn load_diagram(page: &Page, diagram: &Value, project: &Path) -> Result<Loaded> {
    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let empty = Vec::new();
    let parts_in = diagram
        .get("parts")
        .and_then(Value::as_array)
        .unwrap_or(&empty)
        .clone();
    let conns_in = diagram
        .get("connections")
        .and_then(Value::as_array)
        .unwrap_or(&empty)
        .clone();
    if parts_in.is_empty() {
        errors.push("diagram has no parts".into());
    }

    // pins referenced per part (used for unknown part placeholders)
    let mut referenced: HashMap<String, Vec<String>> = HashMap::new();
    for c in &conns_in {
        let Some(c) = c.as_array() else { continue };
        for end in c.iter().take(2) {
            if let Some((part, pin)) = conn_end(end) {
                referenced.entry(part).or_default().push(pin);
            }
        }
    }

    let custom = custom_dirs(project);
    let tags = confirmed_tags(page).await?;

    struct Spec {
        id: String,
        type_: String,
        attrs: Value,
        hide: bool,
        left: f64,
        top: f64,
        rotate: f64,
        def: crate::parts::PartDef,
    }
    let mut ids = HashSet::new();
    let mut specs: Vec<Spec> = Vec::new();
    for p in &parts_in {
        if !(p.is_object() || p.is_array()) {
            errors.push("part entry is not an object".into());
            continue;
        }
        let (id, ty) = (
            p.get("id").unwrap_or(&Value::Null),
            p.get("type").unwrap_or(&Value::Null),
        );
        if !js_truthy(id) || !js_truthy(ty) {
            errors.push(format!(
                r#"part {} needs "id" and "type""#,
                serde_json::to_string(p)?
            ));
            continue;
        }
        let (id, ty) = (js_string(id), js_string(ty));
        if !ids.insert(id.clone()) {
            errors.push(format!(r#"duplicate part id "{id}""#));
        }
        let def = resolve_part(
            &ty,
            referenced.get(&id).map_or(&[][..], |v| v),
            &tags,
            &custom,
        )?;
        for issue in &def.issues {
            warnings.push(format!("{id} ({ty}): {issue}"));
        }
        if def.source == Source::Generic {
            if def.known {
                notes.push(format!(
                    "{id} ({ty}) has no detailed drawing here; rendered as a labelled module"
                ));
            } else {
                warnings.push(format!(r#"unknown part type "{ty}" ({id}): rendered as a placeholder. Check the type name, or run --list"#));
            }
        }
        let attrs = p
            .get("attrs")
            .filter(|a| js_truthy(a))
            .cloned()
            .unwrap_or_else(|| json!({}));
        specs.push(Spec {
            id,
            type_: ty,
            attrs,
            hide: p.get("hide").is_some_and(js_truthy),
            left: js_number_or_zero(p.get("left")),
            top: js_number_or_zero(p.get("top")),
            rotate: js_number_or_zero(p.get("rotate")),
            def,
        });
    }

    let page_specs: Vec<PageSpec> = specs
        .iter()
        .map(|s| PageSpec {
            id: &s.id,
            type_: &s.type_,
            attrs: &s.attrs,
            hide: s.hide,
            left: s.left,
            top: s.top,
            rotate: s.rotate,
            source: s.def.source,
            svg: s.def.svg.as_deref(),
            w: s.def.w,
            h: s.def.h,
        })
        .collect();
    let measured = place_parts(page, &page_specs).await?;
    drop(page_specs);
    let parts: Vec<Part> = specs
        .into_iter()
        .zip(measured)
        .map(|(s, m)| {
            let from_page = matches!(s.def.source, Source::Element | Source::Text);
            let w = if from_page {
                m.w
            } else {
                s.def.w.unwrap_or(f64::NAN)
            };
            let h = if from_page {
                m.h
            } else {
                s.def.h.unwrap_or(f64::NAN)
            };
            let pins = if s.def.source == Source::Element {
                m.pins.unwrap_or_default()
            } else {
                s.def.pins
            };
            let mut pin_map = HashMap::new();
            let mut pin_names = Vec::new();
            for (i, p) in pins.iter().enumerate() {
                if pin_map.insert(p.name.clone(), i).is_none() {
                    pin_names.push(p.name.clone());
                }
            }
            Part {
                is_breadboard: s.type_.contains("breadboard"),
                bbox: part_box(s.left, s.top, w, h, s.rotate),
                id: s.id,
                type_: s.type_,
                attrs: s.attrs,
                mcu: s.def.mcu,
                perfboard: s.def.perfboard,
                hide: s.hide,
                left: s.left,
                top: s.top,
                rotate: s.rotate,
                source: s.def.source,
                w,
                h,
                pins,
                pin_map,
                pin_names,
            }
        })
        .collect();
    let by_id: HashMap<&str, usize> = parts
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id.as_str(), i))
        .collect();

    let mut wires: Vec<Wire> = Vec::new();
    'conns: for (idx, c) in conns_in.iter().enumerate() {
        let Some(c) = c.as_array().filter(|c| c.len() >= 2) else {
            errors.push(format!(
                r#"connection #{} must be ["part:pin", "part:pin", "color", [steps]]"#,
                idx + 1
            ));
            continue;
        };
        let (a, b) = (js_string(&c[0]), js_string(&c[1]));
        let color = c.get(2);
        if a.starts_with('$') || b.starts_with('$') {
            continue; // serial monitor etc.
        }
        let mut ends = Vec::with_capacity(2);
        for e in [&a, &b] {
            let Some(i) = e.find(':') else {
                errors.push(format!(
                    r#"connection #{}: "{e}" must be "partId:pinName""#,
                    idx + 1
                ));
                continue 'conns;
            };
            let (part_id, pin) = (&e[..i], &e[i + 1..]);
            let Some(&pi) = by_id.get(part_id) else {
                errors.push(format!(
                    r#"connection #{}: no part with id "{part_id}" (in "{e}")"#,
                    idx + 1
                ));
                continue 'conns;
            };
            let part = &parts[pi];
            let Some(&pin_idx) = part.pin_map.get(pin) else {
                let close = closest(pin, &part.pin_names, 6).join(", ");
                errors.push(format!(
                    r#"connection #{}: {} "{part_id}" has no pin "{pin}". Close matches: {}"#,
                    idx + 1,
                    part.type_,
                    if close.is_empty() {
                        "(part has no pins)"
                    } else {
                        &close
                    }
                ));
                continue 'conns;
            };
            let pdef = part.pins[pin_idx].clone();
            ends.push(End {
                part: part_id.to_string(),
                pin: pin.to_string(),
                key: format!("{part_id}:{pin}"),
                pos: pin_position(part, pdef.x, pdef.y),
                pin_def: pdef,
            });
        }
        let steps = match c.get(3) {
            None => Vec::new(),
            Some(Value::Array(s)) => s.clone(),
            Some(_) => {
                errors.push(format!(
                    "connection #{}: 4th item must be an array of steps",
                    idx + 1
                ));
                continue;
            }
        };
        let [from, to]: [End; 2] = ends.try_into().unwrap_or_else(|_| unreachable!());
        let (points, errs) = route_wire(from.pos, to.pos, &steps);
        for e in errs {
            errors.push(format!("connection #{} ({a} -> {b}): {e}", idx + 1));
        }
        let visible = color.is_some_and(js_truthy);
        wires.push(Wire {
            label: format!("{a}->{b}"),
            from,
            to,
            color: if visible {
                js_string(color.unwrap())
            } else {
                "transparent".into()
            },
            visible,
            points,
            steps,
            idx,
        });
    }
    Ok(Loaded {
        parts,
        wires,
        errors,
        warnings,
        notes,
    })
}

pub async fn cmd_render(session: &Session, args: &Args) -> Result<i32> {
    let (input, mut diagram) = match read_diagram(args.input.as_deref().unwrap_or_default()) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return Ok(1);
        }
    };
    let page = open_page(session, args.scale).await?;
    let project = input.parent().unwrap_or(Path::new(""));
    let Loaded {
        parts,
        mut wires,
        mut errors,
        mut warnings,
        mut notes,
    } = load_diagram(&page, &diagram, project).await?;
    let by_id: HashMap<&str, usize> = parts
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id.as_str(), i))
        .collect();

    if args.autoroute && errors.is_empty() {
        let visible: Vec<usize> = (0..wires.len()).filter(|&i| wires[i].visible).collect();
        let todo: Vec<usize> = visible
            .iter()
            .copied()
            .filter(|&i| args.reroute || wires[i].steps.is_empty())
            .collect();
        let fixed: Vec<usize> = visible
            .iter()
            .copied()
            .filter(|i| !todo.contains(i))
            .collect();
        if !todo.is_empty() {
            let routes = autoroute(&parts, &wires, &todo, &fixed);
            let conns = diagram["connections"]
                .as_array_mut()
                .expect("connections were read as an array");
            for (wi, steps) in routes {
                let w = &mut wires[wi];
                let steps: Vec<Value> = steps.into_iter().map(Value::from).collect();
                w.points = route_wire(w.from.pos, w.to.pos, &steps).0;
                let c = conns[w.idx]
                    .as_array_mut()
                    .expect("connection was read as an array");
                if c.len() > 3 {
                    c[3] = Value::Array(steps.clone());
                } else {
                    c.resize(3, Value::Null);
                    c.push(Value::Array(steps.clone()));
                }
                w.steps = steps;
            }
            std::fs::write(&input, format_diagram(&diagram))?;
            let name = input
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            notes.push(format!(
                "autoroute: wrote steps for {} connection(s) into {name}",
                todo.len()
            ));
        } else {
            notes.push(
                "autoroute: every visible wire already has steps (use --reroute to redo them)"
                    .into(),
            );
        }
    } else if args.autoroute {
        notes.push("autoroute skipped because of errors".into());
    }

    // breadboard plug-in check: hidden wires between a part pin and a breadboard hole
    for w in wires.iter().filter(|w| !w.visible) {
        if ![&w.from, &w.to]
            .iter()
            .any(|e| parts[by_id[e.part.as_str()]].is_breadboard)
        {
            continue;
        }
        let d = (w.from.pos.x - w.to.pos.x).hypot(w.from.pos.y - w.to.pos.y);
        if d > 3.0 {
            warnings.push(format!(
                "{}: pin is {}px away from the breadboard hole it is plugged into",
                w.label,
                f(js_round(d))
            ));
        }
    }

    warnings.extend(check_layout(&parts, &wires));

    // overall bounding box
    let mut bx = DrawBox {
        x1: f64::INFINITY,
        y1: f64::INFINITY,
        x2: f64::NEG_INFINITY,
        y2: f64::NEG_INFINITY,
    };
    let mut grow = |x1: f64, y1: f64, x2: f64, y2: f64| {
        bx.x1 = bx.x1.min(x1);
        bx.y1 = bx.y1.min(y1);
        bx.x2 = bx.x2.max(x2);
        bx.y2 = bx.y2.max(y2);
    };
    for p in parts.iter().filter(|p| !p.hide) {
        grow(p.bbox.x1, p.bbox.y1, p.bbox.x2, p.bbox.y2);
    }
    for w in wires.iter().filter(|w| w.visible) {
        for pt in &w.points {
            grow(pt.x - 3.0, pt.y - 3.0, pt.x + 3.0, pt.y + 3.0);
        }
    }
    if !bx.x1.is_finite() {
        bx = DrawBox {
            x1: 0.0,
            y1: 0.0,
            x2: 100.0,
            y2: 100.0,
        };
    }
    let pad = args.padding + if args.labels { 20.0 } else { 0.0 };
    bx = DrawBox {
        x1: (bx.x1 - pad).floor(),
        y1: (bx.y1 - pad).floor(),
        x2: (bx.x2 + pad).ceil(),
        y2: (bx.y2 + pad).ceil(),
    };
    let (ww, hh) = (bx.x2 - bx.x1, bx.y2 - bx.y1);

    let mut out_file: Option<PathBuf> = None;
    if !args.check {
        let out = match &args.out {
            Some(o) => std::path::absolute(o)?,
            None => {
                static EXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.json$").unwrap());
                std::path::absolute(
                    EXT.replace(&input.to_string_lossy(), "").into_owned() + ".png",
                )?
            }
        };
        if ww * hh * args.scale * args.scale > 16000.0 * 16000.0 {
            errors.push(format!(
                "drawing is too large ({}x{}px); check for parts placed very far apart",
                f(ww),
                f(hh)
            ));
        } else {
            let opts = Opts {
                grid: args.grid,
                show_pins: args.show_pins,
                labels: args.labels,
            };
            let draw = DrawArgs {
                rotations: parts
                    .iter()
                    .map(|p| (p.id.as_str(), p.rotate, p.w, p.h))
                    .collect(),
                svg: wire_svg(&wires, &bx, &opts, &parts),
                bbox: bx,
                bg: &args.bg,
                scale: args.scale,
            };
            draw_and_screenshot(&page, &draw, &out).await?;
        }
        out_file = Some(out);
    }
    page.close().await?;

    let box_json = |b: &BBox| json!({ "x1": num(round2(b.x1)), "y1": num(round2(b.y1)), "x2": num(round2(b.x2)), "y2": num(round2(b.y2)) });
    let pt_json = |p: &Pt| json!({ "x": num(p.x), "y": num(p.y) });
    let ok = errors.is_empty();
    if args.json {
        let report = json!({
            "ok": ok,
            "output": out_file.as_ref().map(|p| p.display().to_string()),
            "size": { "width": num(ww), "height": num(hh), "scale": num(args.scale) },
            "errors": errors,
            "warnings": warnings,
            "notes": notes,
            "parts": parts.iter().map(|p| json!({
                "id": p.id, "type": p.type_, "source": p.source, "rotate": num(p.rotate), "box": box_json(&p.bbox),
            })).collect::<Vec<_>>(),
            "wires": wires.iter().map(|w| json!({
                "from": w.from.key, "to": w.to.key, "color": if w.visible { w.color.as_str() } else { "" },
                "fromPos": pt_json(&w.from.pos), "toPos": pt_json(&w.to.pos),
                "points": w.points.iter().map(pt_json).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        let mut lines = Vec::new();
        let shown = out_file.as_ref().map(|o| display_relative(o));
        let mut head = format!(
            "{}  {}  {}x{} diagram px",
            if ok { "OK" } else { "ERRORS" },
            shown.as_deref().unwrap_or("(check only)"),
            f(ww),
            f(hh)
        );
        if out_file.is_some() {
            head += &format!(
                " ({}x{} image px)",
                f(js_round(ww * args.scale)),
                f(js_round(hh * args.scale))
            );
        }
        lines.push(head);
        lines.push("parts (diagram coordinates after rotation):".to_string());
        for p in &parts {
            let rot = if p.rotate != 0.0 {
                format!("  rot {}", f(p.rotate))
            } else {
                String::new()
            };
            lines.push(format!(
                "  {:<10} {:<26} x {}..{}  y {}..{}{rot}",
                p.id,
                p.type_,
                f(round2(p.bbox.x1)),
                f(round2(p.bbox.x2)),
                f(round2(p.bbox.y1)),
                f(round2(p.bbox.y2))
            ));
        }
        if !wires.is_empty() {
            lines.push("wires (pin coordinates):".to_string());
        }
        for w in &wires {
            let path = w
                .points
                .iter()
                .map(|p| format!("{},{}", f(p.x), f(p.y)))
                .collect::<Vec<_>>()
                .join(" ");
            lines.push(format!(
                "  {} ({},{}) -> {} ({},{})  {}  path {path}",
                w.from.key,
                f(w.from.pos.x),
                f(w.from.pos.y),
                w.to.key,
                f(w.to.pos.x),
                f(w.to.pos.y),
                if w.visible { &w.color } else { "(hidden)" }
            ));
        }
        lines.extend(errors.iter().map(|e| format!("ERROR: {e}")));
        lines.extend(warnings.iter().map(|w| format!("WARNING: {w}")));
        lines.extend(notes.iter().map(|n| format!("note: {n}")));
        if errors.is_empty() && warnings.is_empty() {
            lines.push("no layout problems found".to_string());
        }
        println!("{}", lines.join("\n"));
    }
    Ok(if !errors.is_empty() {
        1
    } else if args.strict && !warnings.is_empty() {
        2
    } else {
        0
    })
}

/// The output path relative to the current directory when it is inside it.
pub fn display_relative(p: &Path) -> String {
    std::env::current_dir()
        .ok()
        .and_then(|cwd| p.strip_prefix(cwd).ok().map(|r| r.display().to_string()))
        .unwrap_or_else(|| p.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_diagram_round_trips_examples() {
        for text in [
            include_str!("../examples/blink-button/diagram.json"),
            include_str!("../examples/esp32-weather/diagram.json"),
            include_str!("../examples/rp2040-touch-lcd/diagram.json"),
        ] {
            let text = text.replace("\r\n", "\n");
            let d: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(format_diagram(&d), text);
        }
    }

    #[test]
    fn closest_prefers_normalised_names() {
        let names: Vec<String> = ["GND.1", "13", "12", "A0", "2"].map(String::from).to_vec();
        assert_eq!(closest("D13", &names, 6)[0], "13");
    }
}
