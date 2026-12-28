// Headless Chrome / Chromium / Edge over CDP (chromiumoxide). Tries, in order:
// $WOKWI_RENDER_CHROME, the Chromium installed by `--setup-browser`, then a system
// Chrome / Edge install.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use chromiumoxide::cdp::browser_protocol::emulation::SetDeviceMetricsOverrideParams;
use chromiumoxide::cdp::browser_protocol::page::{CaptureScreenshotFormat, Viewport};
use chromiumoxide::detection::{DetectionOptions, default_executable};
use chromiumoxide::page::ScreenshotParams;
use chromiumoxide::{Browser, BrowserConfig, Page};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::parts::{ELEMENTS_BUNDLE, Pin, Source, element_tag_candidates};
use crate::setup::cache_root;

pub struct Session {
    pub browser: Browser,
    handler: tokio::task::JoinHandle<()>,
    _profile: tempfile::TempDir,
}

fn candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(p) = std::env::var_os("WOKWI_RENDER_CHROME") {
        out.push(PathBuf::from(p));
    }
    if let Ok(root) = cache_root()
        && let Ok(text) = std::fs::read_to_string(root.join("chromium").join("executable.txt"))
    {
        let p = PathBuf::from(text.trim());
        if p.exists() {
            out.push(p);
        }
    }
    if let Ok(p) = default_executable(DetectionOptions {
        msedge: true,
        unstable: false,
    }) {
        out.push(p);
    }
    out
}

async fn try_launch(exe: &Path) -> Result<Session> {
    // A private profile per process: the default chromiumoxide profile dir is shared, so
    // two concurrent renders would collide.
    let profile = tempfile::Builder::new()
        .prefix("wokwi-diagram-")
        .tempdir()?;
    let cfg = BrowserConfig::builder()
        .chrome_executable(exe)
        .new_headless_mode()
        .user_data_dir(profile.path())
        .launch_timeout(Duration::from_secs(30))
        .viewport(None)
        .build()
        .map_err(|e| anyhow!(e))?;
    let (browser, mut handler) = Browser::launch(cfg).await?;
    let handler = tokio::spawn(async move {
        while let Some(ev) = handler.next().await {
            if ev.is_err() {
                break;
            }
        }
    });
    Ok(Session {
        browser,
        handler,
        _profile: profile,
    })
}

pub async fn launch() -> Result<Session> {
    let exes = candidates();
    let mut errors = Vec::new();
    for exe in &exes {
        match try_launch(exe).await {
            Ok(s) => return Ok(s),
            Err(e) => errors.push(format!(
                "{}: {}",
                exe.display(),
                e.to_string().lines().next().unwrap_or("")
            )),
        }
    }
    if exes.is_empty() {
        errors.push("no Chrome, Chromium or Edge executable found".to_string());
    }
    Err(anyhow!(
        "Could not start a headless browser.\n  Fix: run \"wokwi-diagram --setup-browser\" (downloads Chromium, one time),\n  or set WOKWI_RENDER_CHROME to the path of a Chrome/Chromium/Edge executable.\n{}",
        errors
            .iter()
            .map(|e| format!("  - {e}"))
            .collect::<Vec<_>>()
            .join("\n")
    ))
}

impl Session {
    /// Close the browser, then drop the temporary profile.
    pub async fn close(mut self) {
        let _ = self.browser.close().await;
        // Edge can take several seconds to exit after Browser.close; the profile is throwaway,
        // so after a short grace period the process is killed instead of waited for.
        if tokio::time::timeout(Duration::from_secs(1), self.browser.wait())
            .await
            .is_err()
        {
            let _ = self.browser.kill().await;
            let _ = self.browser.wait().await;
        }
        self.handler.abort();
    }
}

const PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><style>
html,body{margin:0;padding:0;background:transparent}
body{font-family:Arial,Helvetica,sans-serif}
#world{position:absolute;left:0;top:0;transform-origin:0 0}
.part{position:absolute;transform-origin:50% 50%}
.part>*{display:block}
.wokwi-text{white-space:pre;font:16px Arial,Helvetica,sans-serif;color:#222;line-height:1.2}
</style></head><body><div id="world"></div></body></html>"#;

pub async fn open_page(s: &Session, scale: f64) -> Result<Page> {
    let page = s.browser.new_page("about:blank").await?;
    page.execute(SetDeviceMetricsOverrideParams::new(
        1600, 1200, scale, false,
    ))
    .await?;
    page.set_content(PAGE).await?;
    page.evaluate_expression(format!("{ELEMENTS_BUNDLE}\n;void 0"))
        .await
        .context("loading the Wokwi Elements bundle")?;
    Ok(page)
}

pub async fn confirmed_tags(page: &Page) -> Result<HashSet<String>> {
    let names = serde_json::to_string(element_tag_candidates())?;
    let tags: Vec<String> = page
        .evaluate_expression(format!("({names}).filter((n) => !!customElements.get(n))"))
        .await?
        .into_value()?;
    Ok(tags.into_iter().collect())
}

#[derive(Serialize)]
pub struct PageSpec<'a> {
    pub id: &'a str,
    #[serde(rename = "type")]
    pub type_: &'a str,
    pub attrs: &'a Value,
    pub hide: bool,
    pub left: f64,
    pub top: f64,
    pub rotate: f64,
    pub source: Source,
    pub svg: Option<&'a str>,
    pub w: Option<f64>,
    pub h: Option<f64>,
}

#[derive(Deserialize)]
pub struct Measured {
    #[allow(dead_code)]
    pub id: String,
    pub w: f64,
    pub h: f64,
    pub pins: Option<Vec<Pin>>,
}

/// Place every part in the page (unrotated) and measure size + pins.
const PLACE_PARTS_JS: &str = r#"async (specs) => {
    const world = document.getElementById('world');
    world.innerHTML = '';
    const out = [];
    for (const s of specs) {
      const wrap = document.createElement('div');
      wrap.className = 'part';
      wrap.dataset.id = s.id;
      wrap.style.left = s.left + 'px';
      wrap.style.top = s.top + 'px';
      if (s.hide) wrap.style.visibility = 'hidden';
      let el;
      if (s.source === 'element') {
        el = document.createElement(s.type);
        for (const [k, v] of Object.entries(s.attrs || {})) {
          try { el.setAttribute(k, typeof v === 'string' ? v : JSON.stringify(v)); } catch {}
        }
        wrap.appendChild(el);
      } else if (s.source === 'text') {
        el = document.createElement('div');
        el.className = 'wokwi-text';
        el.textContent = (s.attrs && s.attrs.text) || '';
        wrap.appendChild(el);
      } else {
        wrap.innerHTML = s.svg;
        el = wrap.firstElementChild;
        el.style.width = s.w + 'px';
        el.style.height = s.h + 'px';
      }
      world.appendChild(wrap);
      s._wrap = wrap;
      s._el = el;
    }
    for (const s of specs) {
      if (s._el && s._el.updateComplete) {
        try { await s._el.updateComplete; } catch {}
      }
    }
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    for (const s of specs) {
      let r = s._el.getBoundingClientRect();
      if (s._el.shadowRoot) {
        // The host box can include line-box slack below an inline <svg>; measure the content.
        const kids = [...s._el.shadowRoot.children].filter((k) => !['STYLE', 'SCRIPT'].includes(k.tagName));
        const rs = kids.map((k) => k.getBoundingClientRect()).filter((k) => k.width > 0 && k.height > 0);
        if (rs.length) {
          const x1 = Math.min(r.left, ...rs.map((k) => k.left)), y1 = Math.min(r.top, ...rs.map((k) => k.top));
          const x2 = Math.max(...rs.map((k) => k.right)), y2 = Math.max(...rs.map((k) => k.bottom));
          r = { width: x2 - x1, height: y2 - y1 };
        }
      }
      const rec = { id: s.id, w: Math.round(r.width * 100) / 100, h: Math.round(r.height * 100) / 100 };
      if (s.source === 'element') {
        rec.pins = (s._el.pinInfo || []).map((p) => ({ name: p.name, x: Math.round(p.x * 100) / 100, y: Math.round(p.y * 100) / 100 }));
        // Pins count from the top of the drawing. A drawing lower than a line of text (the
        // resistor) is set on the text baseline, away from its pins; move it back.
        const svg = s._el.shadowRoot && [...s._el.shadowRoot.children].find((k) => k.tagName === 'svg');
        const drop = svg ? svg.getBoundingClientRect().top - s._el.getBoundingClientRect().top : 0;
        if (drop > 0.5) svg.style.transform = `translateY(${-drop}px)`;
      }
      out.push(rec);
    }
    return out;
  }"#;

pub async fn place_parts(page: &Page, specs: &[PageSpec<'_>]) -> Result<Vec<Measured>> {
    let expr = format!("({PLACE_PARTS_JS})({})", serde_json::to_string(specs)?);
    Ok(page.evaluate_expression(expr).await?.into_value()?)
}

const DRAW_JS: &str = r#"({ rotations, svg, box, bg }) => {
        document.body.style.background = bg;
        const world = document.getElementById('world');
        world.style.transform = `translate(${-box.x1}px, ${-box.y1}px)`;
        for (const [id, deg, w, h] of rotations) {
          const el = world.querySelector(`.part[data-id="${CSS.escape(id)}"]`);
          if (!el) continue;
          el.style.width = w + 'px';
          el.style.height = h + 'px';
          if (deg) el.style.transform = `rotate(${deg}deg)`;
        }
        world.insertAdjacentHTML('beforeend', svg);
      }"#;

#[derive(Serialize)]
pub struct DrawBox {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

#[derive(Serialize)]
pub struct DrawArgs<'a> {
    /// `[id, rotate, w, h]` per part
    pub rotations: Vec<(&'a str, f64, f64, f64)>,
    pub svg: String,
    #[serde(rename = "box")]
    pub bbox: DrawBox,
    pub bg: &'a str,
    #[serde(skip)]
    pub scale: f64,
}

pub async fn draw_and_screenshot(page: &Page, args: &DrawArgs<'_>, out: &Path) -> Result<()> {
    let w = args.bbox.x2 - args.bbox.x1;
    let h = args.bbox.y2 - args.bbox.y1;
    page.execute(SetDeviceMetricsOverrideParams::new(
        w.ceil().max(1.0) as i64,
        h.ceil().max(1.0) as i64,
        args.scale,
        false,
    ))
    .await?;
    page.evaluate_expression(format!("({DRAW_JS})({})", serde_json::to_string(args)?))
        .await?;
    let shot = ScreenshotParams::builder()
        .format(CaptureScreenshotFormat::Png)
        .clip(Viewport {
            x: 0.0,
            y: 0.0,
            width: w,
            height: h,
            scale: 1.0,
        })
        .omit_background(args.bg == "transparent")
        .build();
    let bytes = page.screenshot(shot).await?;
    std::fs::write(out, bytes).with_context(|| format!("cannot write {}", out.display()))?;
    Ok(())
}
