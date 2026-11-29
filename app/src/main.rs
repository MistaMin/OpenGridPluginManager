//! OpenGrid Plugin Manager.
//!
//! ogpm-gui                         the window, checking the catalogue on GitHub
//! ogpm-gui --demo                  the window with fixed data, no network
//! ogpm-gui --render FILE [SCALE]   one frame of the demo data, written as PPM
//! ogpm-gui --smoke MS              the live window, exits 0 after MS if a frame was drawn
//! --dry-run (or OGPM_DRY_RUN=1)    installers are printed, not started
//!
//! OGPM_SELF_REPO overrides the manager's own repository for update checks.

// A window app on Windows: no console window opens beside it.
#![cfg_attr(windows, windows_subsystem = "windows")]

use ogpm_app::app::{self, GuiApp, Options, HEIGHT, WIDTH};
use ogpm_app::{demo, model};
use goodlookindri_shell::render_offscreen;
#[cfg(not(any(target_os = "linux", feature = "x11")))]
use goodlookindri_shell::run;
// The shell has no Linux window, so Linux (and macOS with the x11 feature) uses the app's own.
#[cfg(any(target_os = "linux", feature = "x11"))]
use ogpm_app::x11::run;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dry_run = args.iter().any(|a| a == "--dry-run");
    let demo = args.iter().any(|a| a == "--demo");

    if let Some(i) = args.iter().position(|a| a == "--render") {
        let path = args.get(i + 1).cloned().unwrap_or_else(|| "ogpm.ppm".into());
        let scale = args.get(i + 2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
        let mut app = GuiApp::demo(demo::plugins(), demo::manager(), true);
        let frame = render_offscreen(&mut app, WIDTH, HEIGHT, scale);
        return match std::fs::write(&path, frame.to_ppm()) {
            Ok(()) => {
                println!("wrote {path} ({}x{})", frame.width, frame.height);
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{path}: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let smoke_ms = args.iter().position(|a| a == "--smoke").map(|i| args.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(800));
    let config = app::config(smoke_ms);
    let code = if demo {
        run(config, Box::new(GuiApp::demo(demo::plugins(), demo::manager(), dry_run)))
    } else {
        let catalog = match model::parse_catalog(include_str!("../../catalog.json")) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("ogpm-gui: {e}");
                return ExitCode::FAILURE;
            }
        };
        let options = Options::from_env(dry_run);
        let app = GuiApp::live(&catalog, &options);
        run(config, Box::new(app))
    };
    ExitCode::from(code as u8)
}
