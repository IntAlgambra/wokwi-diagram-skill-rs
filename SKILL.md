---
name: wokwi-diagram
description: Draw hobbyist-style wiring diagrams (pictures of real boards and parts joined by coloured wires, like Fritzing/Wokwi/YouTube tutorials) for Arduino, ESP32, Raspberry Pi Pico and similar projects. Writes a Wokwi diagram.json and renders it to PNG locally and offline. Use whenever the user wants a wiring diagram, breadboard view, "how do I connect X to Y" picture, or a diagram.json for Wokwi - not for conventional schematic symbols.
---

# Wokwi wiring diagrams

You produce two files: `diagram.json` (Wokwi format: the source of truth, also opens on
wokwi.com and in Wokwi for VS Code) and a PNG rendered from it by this skill's renderer.
Everything runs locally; nothing is uploaded.

## Paths

The skill folder (call it `SKILL_DIR`) is the folder containing this file, normally
`~/.omp/agent/skills/wokwi-diagram` (global) or `.omp/skills/wokwi-diagram` (project).
Its files are also readable as `skill://wokwi-diagram/<path>`. The renderer is the
`wokwi-diagram` command; run it from the user's project folder:

```bash
wokwi-diagram path/to/diagram.json [options]
```

If the command is not found, tell the user to install it with
`cargo install --path "$SKILL_DIR"` (needs Rust), or to download
`wokwi-diagram-x86_64-pc-windows-msvc.exe` from the project's GitHub Releases page, rename it
to `wokwi-diagram.exe` and put it on PATH. If it reports `Could not start a headless browser`,
run `wokwi-diagram --setup-browser` once (downloads Chromium), then retry.

## Workflow

1. **Pick parts.** Look up exact part types, pin names and attributes in
   `SKILL_DIR/references/parts.md`. Pin names are case-sensitive and board-specific:
   Uno pins are `13`, `A0`, `GND.1` (not `D13`); ESP32 devkit-v1 pins are `D21`, `3V3`;
   Pico pins are `GP15`. Get pin **coordinates** with `--pins <type>`.
   Prefer `source: element` parts; `builtin` parts are good; `generic` ones are drawn as
   labelled boxes. Board types (`board-esp32-devkit-c-v4`, `board-ssd1306`,
   `board-pi-pico-w`, ...) need `wokwi-diagram --setup-boards` once (ask the user before running it).
2. **Lay out parts** (rules below) and write `diagram.json` with every connection's steps
   as `[]`.
3. **Render with auto-routing:** `wokwi-diagram diagram.json --autoroute`.
   This computes tidy right-angle routes, **writes them into diagram.json**, and renders
   `diagram.png` next to it. It prints a report: part boxes, pin coordinates, every wire
   path, then `ERROR` / `WARNING` lines.
4. **Fix every ERROR** (bad pin or part names - the message lists close matches) and rerun.
5. **Look at the PNG** (open/read the image). Do not skip this. Check: wires don't run over
   parts or hide each other, nothing overlaps, every connection is visibly traceable, the
   whole thing reads left-to-right like a tutorial picture.
6. **Iterate on layout, not on wires.** Most ugliness comes from placement: move or rotate
   parts, then rerun with `--reroute` (recomputes all visible wires). Hand-edit a single
   wire's steps only for the final polish (see "Wire steps").
7. Stop when there are no ERRORs, no WARNINGs (or only ones you consciously accept) and the
   image looks clean. Deliver both files; mention the PNG path. Tell the user the
   `diagram.json` also opens on wokwi.com / Wokwi for VS Code.

Useful options: `-o out.png`, `--labels` (pin names on every wire end - use when the boards'
silkscreen doesn't make pins obvious), `--scale 3` (sharper PNG), `--check` (validate only),
`--grid` and `--show-pins` (debug overlays, never for the final image), `--json` (report as JSON),
`--strict` (exit 2 on warnings). `--list` shows every drawable type.

## Layout rules

Coordinates are pixels: `left` grows right, `top` grows down, negative is fine.
`rotate` (degrees, use 0/90/180/270) turns a part about its centre.

- Put the microcontroller in the middle or left. Put each peripheral **on the side of the
  board where its pins connect** (I2C display next to the SDA/SCL pins, etc.), so wires are
  short and don't cross the board.
- **Rotate parts so their pins face the board.** A part whose pins are on its bottom edge,
  placed above the board, connects with straight drops.
- Leave **40-80 px** between parts; wires need room to pass. The renderer warns when parts
  are closer than 12 px.
- Align pins where you can (same y for a horizontal hop, same x for a vertical drop) - an
  aligned pair gets a perfectly straight wire.
- Chain series parts in a line (pin -> resistor -> LED -> GND) instead of scattering them.
- Several wires may end on the same pin (e.g. two parts to `GND.1`), but spreading grounds
  over `GND.1` / `GND.2` keeps the picture lighter.
- No breadboard unless the user asks for one: direct wiring is easier to read. If they do,
  see "Breadboards".
- Add a title with a `wokwi-text` part above the drawing (`attrs.text`) when it helps.

## Wire colours

Fixed: **red** = supply (5V, 3V3, VIN, VCC), **black** = GND. Signals get distinct colours,
consistent per role across the diagram: `green`, `blue`, `orange`, `gold`, `purple`,
`#8f4814` (brown), `gray`, `violet`. I2C: SDA `blue`, SCL `gold`. SPI: MOSI `green`,
MISO `orange`, SCK `gold`, CS `purple`. Avoid `white`/`yellow` on the white background.
An empty colour `""` hides the wire (only for parts plugged into a breadboard).

## diagram.json format

```json
{
  "version": 1, "author": "...", "editor": "wokwi",
  "parts": [
    { "type": "wokwi-arduino-uno", "id": "uno", "top": 0, "left": 0, "attrs": {} },
    { "type": "wokwi-resistor", "id": "r1", "top": -90, "left": 200, "rotate": 0, "attrs": { "value": "220" } }
  ],
  "connections": [
    [ "uno:13", "r1:1", "green", [ "v-93.35" ] ]
  ],
  "dependencies": {}
}
```

Each connection: `[ "partId:pin", "partId:pin", "colour", [steps] ]`. Part ids must be
unique. Attribute values are strings (`"220"`, `"1"`).

## Wire steps

Steps are `"h<px>"` (move right, negative = left) and `"v<px>"` (move down, negative = up).
Steps before an optional `"*"` walk from the first pin; steps after `"*"` walk back from the
second pin (applied in reverse). The renderer then joins the two loose ends with one
horizontal + one vertical segment. Example: `[ "v-20", "h60", "*", "v15" ]` leaves the first
pin 20 px up, goes 60 px right, and arrives at the second pin from 15 px below it.

To hand-tune a wire, read its pin coordinates from the report (`uno:13 (125,9)`), compute the
deltas, and make the first step leave the pin perpendicular to the part edge (straight up out
of a top header, left out of a left header). Keep parallel wires 7+ px apart.

## Breadboards

Types `wokwi-breadboard`, `wokwi-breadboard-half`, `wokwi-breadboard-mini`. Holes are
`<col>t.<a-e>` (top half), `<col>b.<f-j>` (bottom half), rails `tp.N` (+) / `tn.N` (-) on top,
`bp.N` / `bn.N` at the bottom. To plug a part in: position it so its pins sit on holes (get
hole coordinates with `--pins wokwi-breadboard-half`, part pins with `--pins <type>`) and add
a hidden connection per pin: `[ "led1:A", "bb1:14t.a", "", [] ]`. The renderer warns if a pin
is more than 3 px from its hole. Jumper wires go hole to hole with normal colours.

## Gotchas

- Pin names: check `references/parts.md`; the error message suggests the closest names.
- `wokwi-lcd1602` / `wokwi-lcd2004` with `"pins": "i2c"` expose only `GND, VCC, SDA, SCL`.
- `builtin` drawings (74HC595, ATtiny85, A4988, relay module, TM1637, Pi Pico, breadboards)
  and `generic` modules are approximations: pin names match Wokwi, but on wokwi.com a wire
  end may need a small nudge.
- Unknown types render as a plain blue placeholder box with a WARNING - fix the type name.
- Get the electronics right too: LEDs need a series resistor, 3.3 V boards must not get
  5 V signals, I2C needs SDA/SCL on the board's I2C pins, pins must match the user's code.
