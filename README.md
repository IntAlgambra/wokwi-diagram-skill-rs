# wokwi-diagram skill

> [!WARNING]
> This is a purely vibe-coded solution, built for personal use. It is not reviewed,
> tested or maintained to any production standard. Use it with consideration: check
> the generated diagrams against your actual hardware before wiring anything up.

An agent skill that draws hobbyist-style wiring diagrams (real-looking boards and parts
joined by coloured wires) for Arduino / ESP32 / Pi Pico projects. The agent writes a
Wokwi `diagram.json`; a local renderer turns it into a PNG. No Wokwi account, no upload,
no internet needed after setup. When you want to solder the circuit, a second program lays
it out on 2.54 mm perfboard.

![example](examples/esp32-weather/diagram.png)

## Install for omp (oh-my-pi)

The skill has these pieces:

- **`wokwi-diagram`**, a single program on your PATH that renders and checks diagrams. The
  Wokwi Elements drawings are built into it, and it runs an installed Chrome or Microsoft
  Edge in headless mode. It needs nothing else at run time.
- **`wokwi-perfboard`**, a second program of the same kind that turns a finished diagram into
  a perfboard assembly plan. Only needed for soldering.
- **The skill folder `wokwi-diagram/`**, holding `SKILL.md` (the instructions the agent
  loads) and `references/parts.md` (part types and pin names). The agent reads nothing else.

omp finds skills in `~/.omp/agent/skills/<name>/` (all projects) or
`<project>/.omp/skills/<name>/` (one project). Restart omp after installing so it discovers
the skill.

### Option 1: normal install

You don't need the source code. Install the program, then the two skill files.

**1. The program**, either way:

- **Prebuilt (Windows):** download `wokwi-diagram-x86_64-pc-windows-msvc.exe` from the
  [Releases page](https://github.com/IntAlgambra/wokwi-diagram-skill-rs/releases), rename it
  to `wokwi-diagram.exe` and put it in a folder on your PATH. Do the same with
  `wokwi-perfboard-x86_64-pc-windows-msvc.exe` (`wokwi-perfboard.exe`).
- **With Rust (any OS):**
  `cargo install --git https://github.com/IntAlgambra/wokwi-diagram-skill-rs` (installs both)

**2. The skill files.** Each release has `wokwi-diagram-skill.zip` with a `wokwi-diagram/`
folder in it. Extract it into the skills folder:

```bash
# Linux/macOS
mkdir -p ~/.omp/agent/skills && unzip wokwi-diagram-skill.zip -d ~/.omp/agent/skills
```

```powershell
# Windows (PowerShell)
Expand-Archive wokwi-diagram-skill.zip -DestinationPath "$env:USERPROFILE\.omp\agent\skills"
```

If you installed the program with `cargo install --git` (the latest `main`), get the skill
files from `main` too, so the two match:

```bash
d=~/.omp/agent/skills/wokwi-diagram; raw=https://raw.githubusercontent.com/IntAlgambra/wokwi-diagram-skill-rs/main
mkdir -p "$d/references" && curl -fsSL -o "$d/SKILL.md" "$raw/SKILL.md" && curl -fsSL -o "$d/references/parts.md" "$raw/references/parts.md"
```

Check it works: `wokwi-diagram --pins wokwi-led` should print the LED's pins. To update,
repeat both steps.

### Option 2: development install

To work on the skill itself, link the cloned repo as the skill folder. Edits to `SKILL.md`
and `references/` take effect at once. After changing `src/`, reinstall the program.

```bash
git clone https://github.com/IntAlgambra/wokwi-diagram-skill-rs
cd wokwi-diagram-skill-rs
cargo install --path .                                          # rerun after changing src/
wokwi-diagram examples/blink-button/diagram.json -o blink.png   # smoke test

# link as a global skill (Linux/macOS)
mkdir -p ~/.omp/agent/skills && ln -s "$PWD" ~/.omp/agent/skills/wokwi-diagram
```

```powershell
# Windows (PowerShell, no admin needed)
New-Item -ItemType Junction -Path "$env:USERPROFILE\.omp\agent\skills\wokwi-diagram" -Target (Get-Location)
```

The agent still uses only `SKILL.md` and `references/`; the rest of the repo is ignored.
When the part list changes, regenerate the names and sizes in `references/parts.md` from
`wokwi-diagram --pins all`.

### Browser and optional board drawings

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
wokwi-diagram --pins board-my-module my/diagram.json   # a custom part from my/boards/
wokwi-diagram --list                        # every drawable part type
wokwi-diagram --help

wokwi-perfboard my/diagram.json                 # perfboard layout: PNG + build guide
wokwi-perfboard my/diagram.json --board 24x18   # on a board of 24 x 18 holes
wokwi-perfboard --help
```

The same `diagram.json` opens on wokwi.com (paste it into the diagram.json tab) or in
Wokwi for VS Code if you want to simulate.

### Soldering it on perfboard

`wokwi-perfboard` writes `diagram.perfboard.png` (component side and mirrored solder side) and
`diagram.perfboard.md` (parts, soldering steps, cable tables, continuity checks). Dev boards
go into female headers, bare components are soldered in, other modules are cabled to pin
headers at the board edge. It searches for the layout with the least soldering work and
checks the result for shorts, opens and collisions; the layout is the best one found, not a
proven optimum. Component sizes are typical ones: compare them with your parts, measure the
pin-row spacing when it warns about it, and correct with `--pitch`, `--place` and `--mount`.
`--order mic=SCK,WS,SD,VDD,GND` puts the pins of a cable header in the order of your cable.

### Modules that no library has

Ask the agent to create the part ("draw the wiring for my Waveshare RP2040-Touch-LCD-1.28").
It researches the pinout and dimensions and writes a custom part in Wokwi's board format:

```
my-project/
  diagram.json                       uses "type": "board-<name>"
  boards/<name>/board.json           size and pin positions in mm
  boards/<name>/board.svg            the drawing
```

Custom parts are looked up in `boards/` next to the diagram, then in your per-user library
(`%APPDATA%\wokwi-diagram\boards` on Windows, `~/.config/wokwi-diagram/boards` on Linux,
`~/Library/Application Support/wokwi-diagram/boards` on macOS); copy a folder there to use the
part in every project. `--list` shows them under "custom"; the renderer warns about a
board.svg whose size does not match board.json and about pins outside the board.
`examples/rp2040-touch-lcd/` is a complete example.

## What's inside

```
SKILL.md                 instructions the agent loads              } the skill folder
references/parts.md      part types, pin names, attributes         } (wokwi-diagram-skill.zip)
src/                     renderer + validator + auto-router (Rust CLI `wokwi-diagram`)
src/perf/                perfboard placement, routing, checks, guide (CLI `wokwi-perfboard`)
assets/wokwi-elements/   @wokwi/elements bundle compiled into the binary (MIT)
assets/parts/            part drawings not in the Wokwi Elements library (MIT, from wokwi-docs)
examples/                sample diagrams with rendered PNGs (rp2040-touch-lcd: a custom part)
.github/workflows/       release build: Windows binary + skill zip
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
