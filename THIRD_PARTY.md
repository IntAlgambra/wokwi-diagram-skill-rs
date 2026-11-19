# Third-party material

- **@wokwi/elements** 1.9.2 - bundled at `assets/wokwi-elements/` and compiled into the
  binary. MIT License, Copyright (c) 2020 Uri Shaked, full text in
  `assets/wokwi-elements/LICENSE`. https://github.com/wokwi/wokwi-elements
  The bundle contains **Lit** (BSD-3-Clause, Copyright Google LLC); its license notices are
  kept inside the bundle.
- **assets/parts/*.svg** - part illustrations copied from the Wokwi documentation
  (https://github.com/wokwi/wokwi-docs), MIT License, Copyright (c) 2021-2024 CodeMagic LTD.
  Full text in `assets/parts/LICENSE-wokwi-docs.txt`. Pin coordinates for these drawings were
  added by this skill.
- **references/parts.md** - attribute names, defaults and short descriptions extracted from
  the same Wokwi documentation (MIT).
- **chromiumoxide** (Rust crate, compiled into the binary) - MIT OR Apache-2.0.
- **wokwi-boards** - only present if you run `wokwi-diagram --setup-boards`; downloaded from
  https://github.com/wokwi/wokwi-boards into the cache folder
  (`%LOCALAPPDATA%\wokwi-diagram\wokwi-boards` on Windows). That repository does not include
  a license file. Not distributed with this skill.

Wokwi is a trademark of CodeMagic LTD. This skill is not affiliated with Wokwi.
