// Render a Wokwi diagram.json to a PNG entirely locally.
//
//   wokwi-diagram diagram.json [-o out.png] [options]
//   wokwi-diagram --pins <part-type> [--attrs '{"pins":"i2c"}']
//   wokwi-diagram --list
//
// Run with --help for all options.

mod autoroute;
mod browser;
mod parts;
mod render;
mod route;
mod setup;
mod util;

use std::process::ExitCode;

use render::Args;
use util::js_parse_float;

const HELP: &str = r#"Usage:
  wokwi-diagram <diagram.json> [options]    render diagram to PNG and print a layout report
  wokwi-diagram --pins <type> [--attrs JSON] [diagram.json]
                                             list a part's pins with coordinates ("all" = every type)
  wokwi-diagram --list [diagram.json]        list all part types this renderer can draw
  wokwi-diagram --setup-browser              download Chromium for rendering (only if no Chrome/Edge is installed)
  wokwi-diagram --setup-boards               download Wokwi board drawings (board-* part types)

Options:
  -o, --out <file>     output PNG (default: <diagram>.png next to the input)
  --scale <n>          pixel density, default 2
  --padding <px>       margin around the drawing, default 30
  --bg <color>         background colour, default #ffffff ("transparent" allowed)
  --labels             print pin names at both ends of every wire
  --grid               overlay a coordinate grid (diagram px) - for debugging layout
  --show-pins          mark every pin of every part with its name - for debugging
  --autoroute          compute steps for wires whose steps are [] and SAVE them into the file
  --reroute            with --autoroute: recompute steps for every visible wire
  --check              validate and report only, do not write a PNG
  --strict             exit with code 2 when there are layout warnings
  --json               print the report as JSON

Custom parts (modules missing from every library):
  board-<name> is drawn from <name>/board.json + <name>/board.svg (wokwi-boards format,
  sizes and pin positions in mm), looked up in boards/ next to the diagram (or the current
  folder for --pins/--list without a diagram), then in the per-user library
  (%APPDATA%\wokwi-diagram\boards on Windows, ~/.config/wokwi-diagram/boards on Linux).
"#;

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut a = Args {
        help: false,
        out: None,
        scale: 2.0,
        padding: 30.0,
        bg: "#ffffff".to_string(),
        labels: false,
        grid: false,
        show_pins: false,
        autoroute: false,
        reroute: false,
        check: false,
        strict: false,
        json: false,
        list: false,
        pins: None,
        attrs: None,
        input: None,
        setup_boards: false,
        setup_browser: false,
    };
    let mut it = argv.iter();
    while let Some(k) = it.next() {
        let mut next = || it.next().cloned();
        match k.as_str() {
            "-h" | "--help" => a.help = true,
            "-o" | "--out" => a.out = next(),
            "--scale" => a.scale = next().map_or(f64::NAN, |v| js_parse_float(&v)),
            "--padding" => a.padding = next().map_or(f64::NAN, |v| js_parse_float(&v)),
            "--bg" => a.bg = next().unwrap_or_else(|| "undefined".to_string()),
            "--labels" => a.labels = true,
            "--grid" => a.grid = true,
            "--show-pins" => a.show_pins = true,
            "--autoroute" => a.autoroute = true,
            "--reroute" => {
                a.autoroute = true;
                a.reroute = true;
            }
            "--check" => a.check = true,
            "--strict" => a.strict = true,
            "--json" => a.json = true,
            "--list" => a.list = true,
            "--pins" => a.pins = next(),
            "--attrs" => {
                let v = next().ok_or("--attrs needs a JSON value")?;
                a.attrs = Some(serde_json::from_str(&v).map_err(|e| e.to_string())?);
            }
            "--setup-boards" => a.setup_boards = true,
            "--setup-browser" => a.setup_browser = true,
            _ if k.starts_with('-') => return Err(format!("unknown option {k}")),
            _ => a.input = Some(k.clone()),
        }
    }
    Ok(a)
}

async fn run(args: &Args) -> anyhow::Result<i32> {
    let session = match browser::launch().await {
        Ok(s) => s,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return Ok(1);
        }
    };
    let project = render::project_dir(args.input.as_deref());
    let result = if args.list {
        render::cmd_list(&session, &project).await.map(|()| 0)
    } else if let Some(t) = &args.pins {
        let attrs = args.attrs.clone().unwrap_or_else(|| serde_json::json!({}));
        render::cmd_pins(&session, t, &attrs, &project)
            .await
            .map(|()| 0)
    } else {
        render::cmd_render(&session, args).await
    };
    session.close().await;
    result
}

fn main() -> ExitCode {
    // Edge relaunches itself as a detached process when started under a Windows compatibility
    // layer (inherited through __COMPAT_LAYER); the launcher then exits and the CDP connection
    // can never be made. Removed before the runtime starts, while this is the only thread.
    unsafe { std::env::remove_var("__COMPAT_LAYER") };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("cannot start the async runtime");
    rt.block_on(async_main())
}

async fn async_main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse_args(&argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}\n\n{HELP}");
            return ExitCode::from(1);
        }
    };
    let setup = args.setup_browser || args.setup_boards;
    if args.help || (args.input.is_none() && !args.list && args.pins.is_none() && !setup) {
        println!("{HELP}");
        return ExitCode::from(if args.help { 0 } else { 1 });
    }
    if setup {
        let mut code = 0;
        if args.setup_browser {
            code = setup::setup_browser().await;
        }
        if args.setup_boards && code == 0 {
            code = setup::setup_boards().await;
        }
        return ExitCode::from(code as u8);
    }
    match run(&args).await {
        Ok(code) => ExitCode::from(code as u8),
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::from(1)
        }
    }
}
