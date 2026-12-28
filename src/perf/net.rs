//! Nets: which pins of which parts must be electrically joined.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use crate::render::{Part, Wire};

/// Pins of one part that are joined inside it (`GND.1` = `GND.2`, button `1.l` = `1.r`).
pub struct Group {
    /// Pin name without the suffix, uppercased.
    pub base: String,
    /// Indices into `Part::pins`.
    pub pins: Vec<usize>,
}

pub struct Net {
    pub name: String,
    pub color: String,
    /// The things to join, as (owner, group of the owner): parts here, board items after
    /// `footprint::build`.
    pub terms: Vec<(usize, usize)>,
    /// The connected pins as (part, pin index), in connection order.
    pub pins: Vec<(usize, usize)>,
}

pub struct Netlist {
    /// Groups per part.
    pub groups: Vec<Vec<Group>>,
    pub nets: Vec<Net>,
}

/// The pin name without its `.<digits>`, `.l` or `.r` suffix.
pub fn strip_suffix(pin: &str) -> &str {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(.+)\.(\d+|L|R)$").unwrap());
    let pin = pin.trim();
    RE.captures(pin).map_or(pin, |c| c.get(1).unwrap().as_str())
}

fn is_ground(base: &str) -> bool {
    base.starts_with("GND") || base.starts_with("VSS")
}

impl Net {
    pub fn is_ground(&self) -> bool {
        is_ground(&self.name)
    }

    /// GND, or named after a supply pin.
    pub fn is_supply(&self) -> bool {
        self.is_ground() || is_rail(self.name.split(" (").next().unwrap_or_default())
    }
}

fn is_rail(base: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(5V|3V3|3\.3V|VCC|VDD|VIN|VBUS|VSYS|VM|VMOT|V\+)$").unwrap()
    });
    RE.is_match(base)
}

fn groups(part: &Part) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for (i, p) in part.pins.iter().enumerate() {
        // A breadboard joins its holes by strip: the text before the dot (`14t`, `tp`).
        let base = if part.is_breadboard {
            p.name.split('.').next().unwrap_or_default().to_string()
        } else {
            strip_suffix(&p.name).to_uppercase()
        };
        let g = *index.entry(base.clone()).or_insert_with(|| {
            out.push(Group {
                base,
                pins: Vec::new(),
            });
            out.len() - 1
        });
        out[g].pins.push(i);
    }
    out
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

pub fn build(parts: &[Part], wires: &[Wire]) -> Netlist {
    let groups: Vec<Vec<Group>> = parts.iter().map(groups).collect();
    // Union-find nodes: every group of every part, numbered part by part.
    let mut first = Vec::with_capacity(parts.len());
    let mut group_of: Vec<Vec<usize>> = Vec::with_capacity(parts.len());
    let mut n = 0;
    for (part, gs) in parts.iter().zip(&groups) {
        first.push(n);
        n += gs.len();
        let mut of = vec![0; part.pins.len()];
        for (gi, g) in gs.iter().enumerate() {
            for &p in &g.pins {
                of[p] = gi;
            }
        }
        group_of.push(of);
    }
    let by_id: HashMap<&str, usize> = parts
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id.as_str(), i))
        .collect();
    let ends: Vec<[(usize, usize); 2]> = wires
        .iter()
        .map(|w| {
            [&w.from, &w.to].map(|e| {
                let part = by_id[e.part.as_str()];
                (part, parts[part].pin_map[&e.pin])
            })
        })
        .collect();
    let mut parent: Vec<usize> = (0..n).collect();
    let node = |(part, pin): (usize, usize)| first[part] + group_of[part][pin];
    for [a, b] in &ends {
        let (a, b) = (find(&mut parent, node(*a)), find(&mut parent, node(*b)));
        parent[a] = b;
    }

    let mut nets: Vec<Net> = Vec::new();
    let mut by_root: HashMap<usize, usize> = HashMap::new();
    for (w, ends) in wires.iter().zip(&ends) {
        let root = find(&mut parent, node(ends[0]));
        let i = *by_root.entry(root).or_insert_with(|| {
            nets.push(Net {
                name: String::new(),
                color: String::new(),
                terms: Vec::new(),
                pins: Vec::new(),
            });
            nets.len() - 1
        });
        let net = &mut nets[i];
        if net.color.is_empty() && w.visible {
            net.color = w.color.clone();
        }
        for &(part, pin) in ends {
            if parts[part].is_breadboard {
                continue;
            }
            let term = (part, group_of[part][pin]);
            if !net.terms.contains(&term) {
                net.terms.push(term);
            }
            if !net.pins.contains(&(part, pin)) {
                net.pins.push((part, pin));
            }
        }
    }
    nets.retain(|n| n.terms.len() >= 2);

    let mut seen: HashMap<String, usize> = HashMap::new();
    for net in &mut nets {
        let bases = || net.terms.iter().map(|&(p, g)| groups[p][g].base.as_str());
        let ground = bases().any(is_ground);
        let name = if ground {
            "GND".to_string()
        } else if let Some(b) = bases().find(|b| is_rail(b)) {
            b.to_string()
        } else {
            let (part, pin) = net.pins[0];
            format!("{}:{}", parts[part].id, parts[part].pins[pin].name)
        };
        if ground {
            net.color = "#222222".into();
        } else if net.color.is_empty() {
            net.color = "#888888".into();
        }
        let count = seen.entry(name.clone()).or_insert(0);
        *count += 1;
        net.name = if *count == 1 {
            name
        } else {
            format!("{name} ({count})")
        };
    }
    Netlist { groups, nets }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perf::testutil::{part, wire};

    #[test]
    fn pins_joined_inside_a_board_are_one_terminal() {
        let parts = [
            part(
                "b",
                "board-x",
                50.0,
                50.0,
                &[
                    ("GND.1", 0.0, 0.0),
                    ("GND.2", 0.0, 9.6),
                    ("3.3V", 0.0, 19.2),
                ],
            ),
            part(
                "s",
                "sensor",
                50.0,
                50.0,
                &[("GND", 0.0, 0.0), ("SHIELD", 9.6, 0.0), ("VCC", 19.2, 0.0)],
            ),
        ];
        let wires = [
            wire(&parts, "b:GND.1", "s:GND", "black"),
            wire(&parts, "b:GND.2", "s:SHIELD", "black"),
            wire(&parts, "b:3.3V", "s:VCC", "red"),
        ];
        let list = build(&parts, &wires);
        assert_eq!(list.nets.len(), 2);
        assert_eq!(list.nets[0].name, "GND");
        assert_eq!(list.nets[0].terms.len(), 3);
        assert_eq!(list.nets[1].name, "3.3V");
        assert_eq!(list.nets[1].color, "red");
    }

    #[test]
    fn a_breadboard_strip_joins_two_parts() {
        let holes = [("1t.a", 0.0, 0.0), ("1t.b", 0.0, 9.6), ("1b.f", 0.0, 30.0)];
        let parts = [
            part("bb", "wokwi-breadboard", 50.0, 50.0, &holes),
            part("a", "x", 10.0, 10.0, &[("1", 0.0, 0.0)]),
            part("b", "x", 10.0, 10.0, &[("1", 0.0, 0.0)]),
            part("c", "x", 10.0, 10.0, &[("1", 0.0, 0.0)]),
        ];
        let wires = [
            wire(&parts, "a:1", "bb:1t.a", ""),
            wire(&parts, "bb:1t.b", "b:1", "blue"),
            wire(&parts, "c:1", "bb:1b.f", ""),
        ];
        let list = build(&parts, &wires);
        assert_eq!(list.nets.len(), 1, "c sits alone on the bottom strip");
        assert_eq!(list.nets[0].terms, [(1, 0), (2, 0)]);
        assert_eq!(list.nets[0].color, "blue");
    }
}
