# wokwi-diagram skill

> [!WARNING]
> This is a purely vibe-coded solution, built for personal use. It is not reviewed,
> tested or maintained to any production standard. Use it with consideration: check
> the generated diagrams against your actual hardware before wiring anything up.

An agent skill that draws hobbyist-style wiring diagrams (real-looking boards and parts
joined by coloured wires) for Arduino / ESP32 / Pi Pico projects. The agent writes a
Wokwi `diagram.json`; a local renderer turns it into a PNG. No Wokwi account, no upload,
no internet needed after setup.

![example](examples/esp32-weather/diagram.png)

## Install for omp (oh-my-pi)

The renderer is a single program, `wokwi-diagram`, with the Wokwi Elements drawings built
in. It drives an installed Chrome or Microsoft Edge in headless mode; nothing else is needed
at run time.

Install it one of two ways:

- **Windows, no Rust:** download `wokwi-diagram-x86_64-pc-windows-msvc.exe` from this
  repo's GitHub Releases page, rename it to `wokwi-diagram.exe` and put it in a folder on
  your PATH.
- **From source (any OS, needs Rust):** `cargo install --path /path/to/wokwi-diagram-skill-rs`

Keep this repo anywhere (e.g. `D:/projects/wokwi-diagram-skill-rs`) and link it into omp's
global skills folder, so every project sees it and edits here apply everywhere:

```bash
cd /path/to/wokwi-diagram-skill-rs
wokwi-diagram examples/blink-button/diagram.json -o blink.png   # smoke test

# link as a global skill (Linux/macOS)
mkdir -p ~/.omp/agent/skills && ln -s "$PWD" ~/.omp/agent/skills/wokwi-diagram
# Windows (PowerShell, no admin needed)
New-Item -ItemType Junction -Path "$env:USERPROFILE\.omp\agent\skills\wokwi-diagram" -Target (Get-Location)
```

Restart omp so it discovers the skill. For a single project instead of globally, link or
copy the folder to `<project>/.omp/skills/wokwi-diagram`.

No Chrome or Edge on the machine? Download a Chromium build once (~150 MB, stored in the
user cache folder, `%LOCALAPPDATA%\wokwi-diagram\chromium` on Windows):

```bash
wokwi-diagram --setup-browser
```

To use a specific browser instead, set `WOKWI_RENDER_CHROME=/path/to/chrome` (Chrome,
Chromium or Edge). The renderer tries that first, then the `--setup-browser` Chromium, then
the system Chrome/Edge.

Optional, for the real drawings of `board-*` parts (ESP32-DevKitC-V4, ESP32-S3, XIAO,
Pico W, SSD1306 OLED board, STM32 Blue Pill, ...):

```bash
wokwi-diagram --setup-boards   # downloads github.com/wokwi/wokwi-boards into the cache folder
```

That repository has no license file; it is downloaded for your own local use and is not
part of this skill.

## Use

Just ask the agent: "draw the wiring for an ESP32 with a DHT22 and an I2C LCD",
"make a wiring diagram for this sketch". It writes `diagram.json` + `diagram.png`.

Manually:

```bash
wokwi-diagram my/diagram.json --autoroute   # route wires with [] steps, save, render
wokwi-diagram my/diagram.json --labels      # render with pin names on wire ends
wokwi-diagram --pins wokwi-arduino-nano     # pin names + coordinates
wokwi-diagram --list                        # every drawable part type
wokwi-diagram --help
```

The same `diagram.json` opens on wokwi.com (paste it into the diagram.json tab) or in
Wokwi for VS Code if you want to simulate.

## What's inside

```
SKILL.md                 instructions the agent loads
references/parts.md      part types, pin names, attributes (generated)
src/                     renderer + validator + auto-router (Rust CLI `wokwi-diagram`)
assets/wokwi-elements/   @wokwi/elements bundle compiled into the binary (MIT)
assets/parts/            part drawings not in the Wokwi Elements library (MIT, from wokwi-docs)
examples/                two sample diagrams with rendered PNGs
.github/workflows/       Windows release build
```

How it renders: parts come from the open-source `@wokwi/elements` web components (the
same drawings wokwi.com uses), a few extra SVGs, generated breadboards, and optionally
Wokwi's board files. Headless Chromium lays them out, the renderer draws wires following
Wokwi's wire mini-language, and screenshots the result. It also checks pin names, part
overlaps, wires running across parts, and wires sharing a track.

Limitations: drawings for parts outside the Elements library (74HC595, ATtiny85, A4988,
relay module, TM1637, Pi Pico, breadboards) and generic modules are close approximations,
so a wire end may sit a few pixels differently on wokwi.com. Parts with no drawing at all
are rendered as labelled boxes.

See THIRD_PARTY.md for licenses.
