// One-time downloads into the per-user cache folder:
//   --setup-boards   Wokwi's board definitions (board.svg + board.json) so "board-*" part types
//                    such as board-esp32-devkit-c-v4, board-ssd1306 or board-pi-pico-w render
//                    with their real drawings. Downloaded from https://github.com/wokwi/wokwi-boards.
//                    That repository has no license file; it is fetched for your local use only
//                    and is not part of this skill.
//   --setup-browser  a Chromium build, for machines without Chrome or Edge.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use chromiumoxide::{BrowserFetcher, BrowserFetcherOptions};

const BOARDS_ZIP: &str = "https://codeload.github.com/wokwi/wokwi-boards/zip/refs/heads/main";

/// `%LOCALAPPDATA%\wokwi-diagram` on Windows, the platform cache dir elsewhere.
pub fn cache_root() -> Result<PathBuf> {
    let dirs = directories::BaseDirs::new()
        .ok_or_else(|| anyhow!("cannot determine a cache directory"))?;
    Ok(dirs.cache_dir().join("wokwi-diagram"))
}

/// The per-user library of custom parts (`board-<name>` = `<dir>/<name>/board.json + board.svg`):
/// `%APPDATA%\wokwi-diagram\boards` on Windows, the platform config dir elsewhere. Kept out
/// of the cache folder because these are user-written files.
pub fn user_boards_dir() -> Option<PathBuf> {
    let dirs = directories::BaseDirs::new()?;
    Some(dirs.config_dir().join("wokwi-diagram").join("boards"))
}

/// The downloaded `boards` folder, if `--setup-boards` has been run.
pub fn boards_dir() -> Option<PathBuf> {
    let dir = cache_root().ok()?.join("wokwi-boards").join("boards");
    dir.exists().then_some(dir)
}

pub async fn setup_boards() -> i32 {
    match download_boards().await {
        Ok(n) => {
            println!("Done: {n} boards available as \"board-<name>\" part types.");
            0
        }
        Err(e) => {
            eprintln!("Failed: {e:#}\n(github.com must be reachable)");
            1
        }
    }
}

async fn download_boards() -> Result<usize> {
    let root = cache_root()?;
    let dest = root.join("wokwi-boards");
    let tmp = root.join("wokwi-boards.tmp");
    println!("Downloading wokwi-boards into {}", dest.display());
    let resp = reqwest::get(BOARDS_ZIP).await?;
    if !resp.status().is_success() {
        bail!("GET {BOARDS_ZIP}: HTTP {}", resp.status());
    }
    let bytes = resp.bytes().await?;
    if tmp.exists() {
        std::fs::remove_dir_all(&tmp)
            .with_context(|| format!("cannot remove {}", tmp.display()))?;
    }
    extract_boards(&bytes, &tmp)?;
    if dest.exists() {
        std::fs::remove_dir_all(&dest)
            .with_context(|| format!("cannot remove {}", dest.display()))?;
    }
    std::fs::rename(&tmp, &dest)
        .with_context(|| format!("cannot rename {} to {}", tmp.display(), dest.display()))?;
    let n = std::fs::read_dir(dest.join("boards"))?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .count();
    Ok(n)
}

/// Unpack `<repo>-main/boards/**` from the GitHub archive into `out/boards/**`.
fn extract_boards(bytes: &[u8], out: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).context("invalid zip archive")?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let rel: PathBuf = name.components().skip(1).collect();
        if !rel.starts_with("boards") {
            continue;
        }
        let path = out.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&path)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::File::create(&path)
            .with_context(|| format!("cannot create {}", path.display()))?;
        std::io::copy(&mut entry, &mut file)?;
    }
    if !out.join("boards").is_dir() {
        bail!("the archive has no boards/ folder");
    }
    Ok(())
}

pub async fn setup_browser() -> i32 {
    match fetch_browser().await {
        Ok(path) => {
            println!("Chromium installed: {}", path.display());
            0
        }
        Err(e) => {
            eprintln!("Failed: {e:#}");
            1
        }
    }
}

async fn fetch_browser() -> Result<PathBuf> {
    let dir = cache_root()?.join("chromium");
    std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let fetcher = BrowserFetcher::new(BrowserFetcherOptions::builder().with_path(&dir).build()?);
    let installation = fetcher.fetch().await?;
    let exe = installation.executable_path;
    std::fs::write(dir.join("executable.txt"), exe.display().to_string())?;
    Ok(exe)
}
