//! The build guide: what to solder where, in which order, and what to measure afterwards.

use std::collections::BTreeMap;

use super::check::{Piece, unplugged};
use super::footprint::{Item, Mount};
use super::route::Link;
use super::{HOLE_MM, Hole, Layout};
use crate::render::Part;

/// Insulation and ends to add to a jumper's hole distance.
const SPARE_MM: f64 = 10.0;

fn mm(holes: f64) -> f64 {
    (holes * HOLE_MM).round()
}

fn names(holes: &[Hole]) -> String {
    let n: Vec<String> = holes.iter().map(|h| h.name()).collect();
    n.join(" → ")
}

/// The ends and corners of a trace.
fn corners(holes: &[Hole]) -> Vec<Hole> {
    let mut out = vec![holes[0]];
    for w in holes.windows(3) {
        if w[0].col != w[2].col && w[0].row != w[2].row {
            out.push(w[1]);
        }
    }
    out.push(holes[holes.len() - 1]);
    out
}

/// One link in words; lengths are cut lengths where insulation has to come off.
pub fn describe(link: &Link) -> String {
    match link {
        Link::Trace(h) if h.len() == 2 => format!("solder bridge {}", names(h)),
        Link::Trace(h) => format!("bare wire {}, {} mm", names(&corners(h)), mm(link.length())),
        Link::Jumper(a, b) => format!("jumper {} → {}", a.name(), b.name()),
        Link::Under(a, b) => format!(
            "insulated wire on the solder side {} → {}, cut {} mm",
            a.name(),
            b.name(),
            mm(link.length()) + SPARE_MM
        ),
    }
}

/// Straight rows of a socketed board's pins: first hole, last hole, pin count.
fn header_rows(pads: &[Hole]) -> Vec<(Hole, Hole, usize)> {
    let group = |key: fn(&Hole) -> i32| {
        let mut m: BTreeMap<i32, Vec<Hole>> = BTreeMap::new();
        for h in pads {
            m.entry(key(h)).or_default().push(*h);
        }
        m
    };
    let (by_row, by_col) = (group(|h| h.row), group(|h| h.col));
    let rows = if by_row.len() <= by_col.len() {
        by_row
    } else {
        by_col
    };
    rows.into_values()
        .map(|mut r| {
            r.sort_unstable();
            (r[0], r[r.len() - 1], r.len())
        })
        .collect()
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|")
}

pub fn write(
    l: &Layout,
    parts: &[Part],
    title: &str,
    command: &str,
    picture: &str,
    warnings: &[String],
) -> String {
    let mut s = format!("# Perfboard build guide: {title}\n\n");
    let mut line = |t: String| {
        s += &t;
        s.push('\n');
    };
    line(format!("Made with:\n\n```\n{command}\n```\n"));
    line(format!("![layout]({picture})\n"));
    line(format!(
        "Board: {}, 2.54 mm pitch, one pad per hole. Holes are named row letter + column number, seen from the component side.\n",
        l.board.label()
    ));
    if !warnings.is_empty() {
        line("**Check before you solder:**\n".into());
        for w in warnings {
            line(format!("- {w}"));
        }
        line(String::new());
    }

    line("## Parts\n".into());
    line("| id | what | first pad | rotation | pads |\n|---|---|---|---|---|".into());
    for p in &l.placed {
        let it = &l.items[p.item];
        let what = match it.mount {
            Mount::Cable => format!("pin header for {} ({})", it.module, it.title),
            Mount::Socket => format!("{} in female headers", it.title),
            _ => it.title.clone(),
        };
        let pads: Vec<String> = p
            .pads(&l.items)
            .map(|(h, q)| format!("{} = {}", cell(&q.label), h.name()))
            .collect();
        line(format!(
            "| {} | {} | {} | {}° | {} |",
            cell(&it.id),
            cell(&what),
            p.hole().name(),
            u32::from(p.rot) * 90,
            pads.join(", ")
        ));
    }

    let mut step = 0;
    let mut head = |t: &str| {
        step += 1;
        format!("\n## Step {step}: {t}\n")
    };

    let jumpers: Vec<_> = l
        .routing
        .links
        .iter()
        .filter(|(_, k)| matches!(k, Link::Jumper(..)))
        .collect();
    if !jumpers.is_empty() {
        line(head("jumpers, component side"));
        line("Insulated wire, laid flat on the board; the ends are soldered from below. Some run under a socketed board, so they go in first.\n".into());
        line("| from | to | net | colour | cut length |\n|---|---|---|---|---|".into());
        for (net, k) in jumpers {
            if let Link::Jumper(a, b) = k {
                line(format!(
                    "| {} | {} | {} | {} | {} mm |",
                    a.name(),
                    b.name(),
                    cell(&l.nets[*net].name),
                    cell(&l.nets[*net].color),
                    mm(k.length()) + SPARE_MM
                ));
            }
        }
    }

    let item = |p: &super::Placed| -> &Item { &l.items[p.item] };
    let mut order: Vec<_> = l
        .placed
        .iter()
        .filter(|p| item(p).mount != Mount::Socket)
        .collect();
    order.sort_by_key(|p| item(p).height);
    if !order.is_empty() {
        line(head("parts, lowest first"));
        for p in order {
            let it = item(p);
            let pads: Vec<String> = p
                .pads(&l.items)
                .map(|(h, q)| format!("{} in {}", q.label, h.name()))
                .collect();
            let what = if it.mount == Mount::Cable {
                format!("{}-pin male header for {}", pads.len(), it.module)
            } else {
                it.title.clone()
            };
            line(format!("- **{}** ({what}): {}", it.id, pads.join(", ")));
        }
    }

    let sockets: Vec<_> = l
        .placed
        .iter()
        .filter(|p| item(p).mount == Mount::Socket)
        .collect();
    if !sockets.is_empty() {
        line(head("female headers"));
        line(
            "Push the headers onto the board's pins while soldering, so they stay straight.\n"
                .into(),
        );
        for p in sockets {
            let pads: Vec<_> = p.pads(&l.items).collect();
            let holes: Vec<Hole> = pads.iter().map(|(h, _)| *h).collect();
            let rows: Vec<String> = header_rows(&holes)
                .iter()
                .map(|(a, b, n)| format!("{n} pins from {} to {}", a.name(), b.name()))
                .collect();
            line(format!(
                "- **{}** ({}): {}. Pin {} goes to {}.",
                item(p).id,
                item(p).title,
                rows.join("; "),
                pads[0].1.label,
                pads[0].0.name()
            ));
        }
    }

    let under = |k: &Link| matches!(k, Link::Under(..));
    let solder: Vec<_> = l
        .routing
        .links
        .iter()
        .filter(|(_, k)| !matches!(k, Link::Jumper(..)))
        .collect();
    if !solder.is_empty() {
        line(head("wiring, solder side"));
        line("Hole names are the component-side ones; the lower half of the picture shows the board turned over. Solder every hole a bare wire passes that holds a pin or a jumper end.\n".into());
        for (n, net) in l.nets.iter().enumerate() {
            let links: Vec<String> = solder
                .iter()
                .filter(|(m, k)| *m == n && !under(k))
                .map(|(_, k)| describe(k))
                .collect();
            if !links.is_empty() {
                line(format!("- **{}**: {}", net.name, links.join("; ")));
            }
        }
        for (n, k) in solder.iter().filter(|(_, k)| under(k)) {
            line(format!("- **{}**, last: {}", l.nets[*n].name, describe(k)));
        }
    }

    let cables: Vec<_> = l
        .placed
        .iter()
        .filter(|p| item(p).mount == Mount::Cable)
        .collect();
    if !cables.is_empty() {
        line(head("cables"));
        line("| header pin | hole | module pin | net |\n|---|---|---|---|".into());
        for p in cables {
            let it = item(p);
            for (i, (h, q)) in p.pads(&l.items).enumerate() {
                let net = q.net.map_or("-", |n| &l.nets[n].name);
                line(format!(
                    "| {}.{} | {} | {}:{} | {} |",
                    it.id,
                    i + 1,
                    h.name(),
                    cell(&parts[it.part].id),
                    cell(&q.label),
                    cell(net)
                ));
            }
        }
    }

    line("\n## Before you connect power\n".into());
    line("Unplug the boards and modules, use a multimeter in continuity mode.\n".into());
    line("Must beep:\n".into());
    let pieces = unplugged(&l.items, &l.placed, &l.routing);
    for p in &pieces {
        let pads: Vec<String> = p
            .pads
            .iter()
            .map(|(h, name)| format!("{} ({name})", h.name()))
            .collect();
        line(format!(
            "- **{}**: {} to {}",
            l.nets[p.net].name,
            pads[0],
            pads[1..].join(", ")
        ));
    }
    let supply: Vec<&Piece> = pieces
        .iter()
        .filter(|p| l.nets[p.net].is_supply())
        .collect();
    let mut apart = Vec::new();
    for (i, a) in supply.iter().enumerate() {
        for b in supply[i + 1..].iter().filter(|b| b.net != a.net) {
            let end = |p: &Piece| {
                let (h, name) = &p.pads[0];
                format!("{} {} ({name})", l.nets[p.net].name, h.name())
            };
            apart.push(format!("- {} to {}", end(a), end(b)));
        }
    }
    if !apart.is_empty() {
        line("\nMust **not** beep:\n".into());
        apart.into_iter().for_each(line);
    }
    s
}
