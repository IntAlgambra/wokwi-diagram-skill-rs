// Lay a finished Wokwi diagram.json out on a 2.54 mm prototype board: a picture of both
// sides, a build guide and a report. Run with --help for all options.

use std::path::Path;
use std::process::ExitCode;

use anyhow::Result;
use serde_json::{Value, json};
use wokwi_diagram::browser::{DrawArgs, DrawBox, draw_and_screenshot, launch, open_page};
use wokwi_diagram::perf::footprint::{Mount, Options};
use wokwi_diagram::perf::place::Pins;
use wokwi_diagram::perf::route::Link;
use wokwi_diagram::perf::{Board, Hole, Layout, check, draw, footprint, guide, net, place};
use wokwi_diagram::render::{Loaded, display_relative, load_diagram, read_diagram};
use wokwi_diagram::util::{fmt_num, num, round2};

const HELP: &str = r#"Usage:
  wokwi-perfboard <diagram.json> [options]   lay the circuit out on a 2.54 mm pad-per-hole board

Writes a picture (component side and solder side) and a build guide (.md), prints a report.
Dev boards are plugged into female headers, bare components are soldered in, every other
module gets a pin header at the board edge. The layout is the best one found by a seeded
search, not a proven optimum. Exits 0 only when the layout has no short, open or collision.

Options:
  -o, --out <file>          output PNG (default: <diagram>.perfboard.png); the guide is the
                            same path with .md
  --board <cols>x<rows>     hole grid of your board (default: smallest suitable stock size)
  --mount <id>=board|cable|skip          put a part on the board, on a cable, or leave it out
  --pitch <id>=<holes>      holes between the two pin rows, or between the pins of a single row
  --order <id>=<pin>,<pin>,...           pin order of a module's cable header
  --place <id>=<hole>[,<0|90|180|270>]   pin a part: hole of its first pad and rotation
                            (pin headers by their J<k> name)
  --effort <n>              number of search runs, default 32
  --seed <n>                seed of the search, default 1; the same seed gives the same layout
  --scale <n>               pixel density, default 2
  --json                    print the layout as JSON

--mount, --pitch, --order and --place can be repeated. Holes are named row letter + column: A1, C7.
"#;

struct Args {
    help: bool,
    input: Option<String>,
    out: Option<String>,
    board: Option<Board>,
    options: Options,
    /// id, hole, quarter turns
    place: Vec<(String, Hole, u8)>,
    effort: usize,
    seed: u64,
    scale: f64,
    json: bool,
}

/// Parse a number in a range; the message names the option.
fn number<T: std::str::FromStr + PartialOrd + std::fmt::Display>(
    option: &str,
    v: &str,
    min: T,
    max: T,
) -> Result<T, String> {
    v.parse()
        .ok()
        .filter(|n| *n >= min && *n <= max)
        .ok_or_else(|| format!("{option}: \"{v}\" must be a number from {min} to {max}"))
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut a = Args {
        help: false,
        input: None,
        out: None,
        board: None,
        options: Options::default(),
        place: Vec::new(),
        effort: 32,
        seed: 1,
        scale: 2.0,
        json: false,
    };
    let mut it = argv.iter();
    while let Some(k) = it.next() {
        let mut next = || it.next().cloned().ok_or(format!("{k} needs a value"));
        let pair = |v: String| {
            v.split_once('=')
                .map(|(id, v)| (id.to_string(), v.to_string()))
                .ok_or(format!("{k}: \"{v}\" must be <id>=<value>"))
        };
        match k.as_str() {
            "-h" | "--help" => a.help = true,
            "-o" | "--out" => a.out = Some(next()?),
            "--board" => {
                let v = next()?;
                let (cols, rows) = v
                    .split_once('x')
                    .ok_or(format!("{k}: \"{v}\" must be <cols>x<rows>"))?;
                a.board = Some(Board {
                    cols: number(k, cols, 2, 200)?,
                    rows: number(k, rows, 2, 200)?,
                });
            }
            "--mount" => {
                let (id, v) = pair(next()?)?;
                let m = match v.as_str() {
                    "board" => Mount::Direct,
                    "cable" => Mount::Cable,
                    "skip" => Mount::Skip,
                    _ => return Err(format!("{k}: \"{v}\" must be board, cable or skip")),
                };
                a.options.mount.insert(id, m);
            }
            "--pitch" => {
                let (id, v) = pair(next()?)?;
                a.options.pitch.insert(id, number(k, &v, 1, 60)?);
            }
            "--order" => {
                let (id, v) = pair(next()?)?;
                let pins = v.split(',').map(|p| p.trim().to_string()).collect();
                a.options.order.insert(id, pins);
            }
            "--place" => {
                let (id, v) = pair(next()?)?;
                let (hole, rot) = v.split_once(',').unwrap_or((&v, "0"));
                let h = Hole::parse(hole)
                    .ok_or(format!("{k}: \"{hole}\" is not a hole name like C7"))?;
                let rot = match rot {
                    "0" => 0,
                    "90" => 1,
                    "180" => 2,
                    "270" => 3,
                    _ => return Err(format!("{k}: rotation \"{rot}\" must be 0, 90, 180 or 270")),
                };
                a.place.push((id, h, rot));
            }
            "--effort" => a.effort = number(k, &next()?, 1, 100_000)?,
            "--seed" => a.seed = number(k, &next()?, 0, u64::MAX)?,
            "--scale" => a.scale = number(k, &next()?, 0.1, 10.0)?,
            "--json" => a.json = true,
            _ if k.starts_with('-') => return Err(format!("unknown option {k}")),
            _ => a.input = Some(k.clone()),
        }
    }
    Ok(a)
}

/// The command as typed, quoted where a shell would need it.
fn command_line(argv: &[String]) -> String {
    let quoted = argv.iter().map(|a| {
        let plain = |c: char| c.is_alphanumeric() || "-_=./\\:,+".contains(c);
        if !a.is_empty() && a.chars().all(plain) {
            a.clone()
        } else {
            format!("\"{a}\"")
        }
    });
    let mut out = "wokwi-perfboard".to_string();
    for a in quoted {
        out += " ";
        out += &a;
    }
    out
}

fn fail(errors: &[String], json: bool) -> i32 {
    if json {
        let report = json!({ "ok": false, "errors": errors });
        println!("{report:#}");
    } else {
        for e in errors {
            eprintln!("ERROR: {e}");
        }
    }
    1
}

fn json_report(l: &Layout, out: &Path, guide: &Path, messages: [&[String]; 3]) -> Value {
    let [errors, warnings, notes] = messages;
    let parts: Vec<Value> = l
        .placed
        .iter()
        .map(|p| {
            let it = &l.items[p.item];
            let pads: Vec<Value> = p
                .pads(&l.items)
                .map(|(h, q)| {
                    let net = q.net.map(|n| &l.nets[n].name);
                    json!({ "label": q.label, "hole": h.name(), "net": net })
                })
                .collect();
            json!({
                "id": it.id, "module": it.module, "mount": it.mount.as_str(),
                "hole": p.hole().name(), "rotate": u32::from(p.rot) * 90, "pads": pads,
            })
        })
        .collect();
    let nets: Vec<Value> = l
        .nets
        .iter()
        .enumerate()
        .map(|(n, net)| {
            let links: Vec<Value> = l
                .routing
                .links
                .iter()
                .filter(|(m, _)| *m == n)
                .map(|(_, k)| {
                    let (kind, holes) = match k {
                        Link::Trace(h) => ("trace", h.clone()),
                        Link::Jumper(a, b) => ("jumper", vec![*a, *b]),
                        Link::Under(a, b) => ("under", vec![*a, *b]),
                    };
                    let holes: Vec<String> = holes.iter().map(|h| h.name()).collect();
                    json!({ "kind": kind, "holes": holes })
                })
                .collect();
            json!({ "name": net.name, "color": net.color, "links": links })
        })
        .collect();
    json!({
        "ok": errors.is_empty(),
        "output": out.display().to_string(),
        "guide": guide.display().to_string(),
        "board": { "cols": l.board.cols, "rows": l.board.rows },
        "parts": parts,
        "nets": nets,
        "work": num(round2(l.routing.work)),
        "errors": errors,
        "warnings": warnings,
        "notes": notes,
    })
}

fn text_report(l: &Layout, out: &Path, guide: &Path, messages: [&[String]; 3]) -> String {
    let [errors, warnings, notes] = messages;
    let mut lines = vec![
        format!(
            "{}  {}  {}",
            if errors.is_empty() { "OK" } else { "ERRORS" },
            display_relative(out),
            l.board.label()
        ),
        format!("guide: {}", display_relative(guide)),
        "parts (hole of the first pad, reusable as --place <id>=<hole>,<rot>):".into(),
    ];
    for p in &l.placed {
        let it = &l.items[p.item];
        let what = match it.mount {
            Mount::Cable => format!("header for {} ({})", it.module, it.title),
            Mount::Socket => format!("{}, socketed", it.title),
            _ => it.title.clone(),
        };
        let spacing = if it.variants.len() > 1 {
            let pads = &it.variants[p.variant].pads;
            format!(", leads {} holes apart", pads[pads.len() - 1].x)
        } else {
            String::new()
        };
        lines.push(format!(
            "  {:<8} {:<4} rot {:<3}  {what}{spacing}",
            it.id,
            p.hole().name(),
            u32::from(p.rot) * 90
        ));
    }
    lines.push("nets:".into());
    for (n, net) in l.nets.iter().enumerate() {
        lines.push(format!("  {}", net.name));
        for (_, k) in l.routing.links.iter().filter(|(m, _)| *m == n) {
            lines.push(format!("    {}", guide::describe(k)));
        }
    }
    let c = draw::counts(l);
    lines.push(format!(
        "work {}: {} trace holes, {} bends, {} jumpers, {} under-wires",
        fmt_num(round2(l.routing.work)),
        c.trace_holes,
        c.bends,
        c.jumpers,
        c.under
    ));
    lines.extend(errors.iter().map(|e| format!("ERROR: {e}")));
    lines.extend(warnings.iter().map(|w| format!("WARNING: {w}")));
    lines.extend(notes.iter().map(|n| format!("note: {n}")));
    lines.join("\n")
}

/// Load the diagram, search, check, and write the files. Returns the exit code.
async fn run(
    session: &wokwi_diagram::browser::Session,
    args: &Args,
    input: &str,
    command: &str,
) -> Result<i32> {
    let (path, diagram) = match read_diagram(input) {
        Ok(d) => d,
        Err(e) => return Ok(fail(&[e], args.json)),
    };
    let page = open_page(session, 1.0).await?;
    let loaded = load_diagram(&page, &diagram, path.parent().unwrap_or(Path::new(""))).await?;
    page.close().await?;
    let Loaded {
        parts,
        wires,
        errors,
        mut warnings,
        mut notes,
    } = loaded;
    if !errors.is_empty() {
        return Ok(fail(&errors, args.json));
    }

    let mut errors = Vec::new();
    let known: Vec<&str> = parts
        .iter()
        .filter(|p| !p.is_breadboard && p.type_ != "wokwi-text")
        .map(|p| p.id.as_str())
        .collect();
    let mut asked: Vec<(&str, &String)> = args
        .options
        .mount
        .keys()
        .map(|id| ("--mount", id))
        .collect();
    asked.extend(args.options.pitch.keys().map(|id| ("--pitch", id)));
    asked.extend(args.options.order.keys().map(|id| ("--order", id)));
    asked.sort_unstable();
    for (option, id) in asked {
        if !known.contains(&id.as_str()) {
            errors.push(format!(
                "{option}: no part with id \"{id}\". Parts: {}",
                known.join(", ")
            ));
        }
    }
    let built = footprint::build(&parts, net::build(&parts, &wires), &args.options);
    errors.extend(built.errors);
    warnings.extend(built.warnings);
    notes.extend(built.notes);
    let (items, nets) = (built.items, built.nets);
    let mut pins = Pins::new();
    for (id, hole, rot) in &args.place {
        match items.iter().position(|it| it.id == *id) {
            Some(i) => {
                pins.insert(i, (*hole, *rot));
            }
            None => {
                let ids: Vec<&str> = items.iter().map(|it| it.id.as_str()).collect();
                errors.push(format!(
                    "--place: nothing on the board is called \"{id}\". Placed: {}",
                    ids.join(", ")
                ));
            }
        }
    }
    if nets.is_empty() {
        errors.push("nothing to wire".into());
    }
    if !errors.is_empty() {
        return Ok(fail(&errors, args.json));
    }

    let board = match args.board {
        Some(b) => {
            let bad = place::pin_errors(b, &items, &nets, &pins);
            if !bad.is_empty() {
                return Ok(fail(&bad, args.json));
            }
            Some(b)
        }
        None => place::choose_board(&items, &nets, &pins, args.seed),
    };
    let found = board.and_then(|b| {
        place::search(b, &items, &nets, &pins, args.effort, args.seed).map(|found| (b, found))
    });
    let Some((board, found)) = found else {
        let e = match board {
            Some(b) => format!(
                "the parts do not fit {}x{}; use a larger --board",
                b.cols, b.rows
            ),
            None => {
                let (largest, _) = wokwi_diagram::perf::STOCK[wokwi_diagram::perf::STOCK.len() - 1];
                let bad = place::pin_errors(largest, &items, &nets, &pins);
                if !bad.is_empty() {
                    return Ok(fail(&bad, args.json));
                }
                "the parts do not fit an 8x12 cm board (42x30 holes); pass --board <cols>x<rows>"
                    .into()
            }
        };
        return Ok(fail(&[e], args.json));
    };
    let errors = check::verify(board, &items, &found.placed, &nets, &found.routing);
    for p in &found.placed {
        let before: Vec<&str> = p
            .usb_blockers(&items, &found.placed, board)
            .into_iter()
            .map(|i| items[i].id.as_str())
            .collect();
        if !before.is_empty() {
            warnings.push(format!(
                "{}: {} is in the way of its USB plug; move one of them with --place",
                items[p.item].id,
                before.join(", ")
            ));
        }
    }
    let layout = Layout {
        board,
        items,
        nets,
        placed: found.placed,
        routing: found.routing,
    };

    let out = match &args.out {
        Some(o) => std::path::absolute(o)?,
        None => path.with_extension("perfboard.png"),
    };
    let guide_file = out.with_extension("md");
    let (svg, w, h) = draw::sheet(&layout, &parts);
    let page = open_page(session, args.scale).await?;
    let sheet = DrawArgs {
        rotations: Vec::new(),
        svg,
        bbox: DrawBox {
            x1: 0.0,
            y1: 0.0,
            x2: w,
            y2: h,
        },
        bg: "#ffffff",
        scale: args.scale,
    };
    draw_and_screenshot(&page, &sheet, &out).await?;
    page.close().await?;
    let file_name = |p: &Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let text = guide::write(
        &layout,
        &parts,
        &file_name(&path),
        command,
        &file_name(&out),
        &warnings,
    );
    std::fs::write(&guide_file, text)?;

    let messages: [&[String]; 3] = [&errors, &warnings, &notes];
    if args.json {
        println!("{:#}", json_report(&layout, &out, &guide_file, messages));
    } else {
        println!("{}", text_report(&layout, &out, &guide_file, messages));
    }
    Ok(i32::from(!errors.is_empty()))
}

async fn async_main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse_args(&argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("ERROR: {e}\n\n{HELP}");
            return ExitCode::from(1);
        }
    };
    let Some(input) = args.input.as_deref().filter(|_| !args.help) else {
        println!("{HELP}");
        return ExitCode::from(u8::from(!args.help));
    };
    let session = match launch().await {
        Ok(s) => s,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return ExitCode::from(1);
        }
    };
    let result = run(&session, &args, input, &command_line(&argv)).await;
    session.close().await;
    match result {
        Ok(code) => ExitCode::from(code as u8),
        Err(e) => {
            eprintln!("ERROR: {e:#}");
            ExitCode::from(1)
        }
    }
}

fn main() -> ExitCode {
    wokwi_diagram::block_on(async_main())
}
