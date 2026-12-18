//! MacSlide — an iPadOS-style "slide to power off" menu with a macOS-inspired
//! frosted glass look, for Windows laptops.
//!
//! Run it once and it parks itself in the notification area; press the global
//! hotkey (default Ctrl+Alt+P) or click the tray icon to bring up the menu.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod blur;
mod capture;
mod config;
mod hotkey;
mod log;
mod platform;
mod ui;

use std::path::PathBuf;

use app::{Demo, MacSlideApp, Options};
use ui::Action;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn print_help() {
    println!(
        "MacSlide {VERSION} — iPadOS-style slide-to-power-off menu for Windows

USAGE:
    MacSlide.exe [OPTIONS]

OPTIONS:
    --show             Open the power menu right away (or tell a running
                       instance to open it) and exit only when it closes.
    --exit             Ask a running instance to quit.
    --autostart        Used by the Windows startup entry; same as plain start.
    --dry-run          Play the slider/acting animations but never run the real
                       shutdown or restart command.
    --shot <file.png>  Dev: render the overlay, capture the screen to <file>,
                       then exit. Implies --dry-run and runs standalone.
    --demo <state>     Dev: freeze a visual state for --shot. One of:
                       shutdown=<0..1>, restart=<0..1>, hover-shutdown,
                       hover-restart, hover-close, busy-shutdown, busy-restart
    --log <file>       Append diagnostics to <file>.
    -h, --help         Show this help.
    -V, --version      Show the version.

Run the app once and it stays in the notification area. Ctrl+Alt+P (or the
tray icon) opens the menu; slide the knob to shut down or restart, Esc or the
round X button closes it. The hotkey can be changed in
%APPDATA%\\MacSlide\\config.json, e.g. {{ \"hotkey\": \"Ctrl+Alt+Shift+Q\" }}."
    );
}

fn parse_demo(token: &str, demo: &mut Demo) -> bool {
    let t = token.trim().to_ascii_lowercase();
    if let Some((name, value)) = t.split_once('=') {
        let idx = match name {
            "shutdown" | "drag-shutdown" => 0,
            "restart" | "drag-restart" => 1,
            _ => return false,
        };
        let Ok(progress) = value.parse::<f32>() else {
            return false;
        };
        demo.progress[idx] = progress.clamp(0.0, 1.0);
        demo.active = true;
        return true;
    }
    match t.as_str() {
        "hover-shutdown" => {
            demo.hover_knob[0] = 1.0;
            demo.active = true;
        }
        "hover-restart" => {
            demo.hover_knob[1] = 1.0;
            demo.active = true;
        }
        "hover-close" => {
            demo.hover_close = 1.0;
            demo.active = true;
        }
        "busy-shutdown" => {
            demo.busy = Some(Action::Shutdown);
            demo.active = true;
        }
        "busy-restart" => {
            demo.busy = Some(Action::Restart);
            demo.active = true;
        }
        _ => return false,
    }
    true
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut opts = Options::default();
    let mut demo = Demo::default();
    let mut show = false;
    let mut exit = false;
    let mut log_path: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--show" => show = true,
            "--dry-run" => opts.dry_run = true,
            "--autostart" => {} // written by the Run key; a plain hidden start
            "--exit" | "--quit" => exit = true,
            "--shot" => {
                i += 1;
                match args.get(i) {
                    Some(path) => {
                        opts.shot = Some(PathBuf::from(path));
                        opts.standalone = true;
                        opts.dry_run = true;
                        show = true;
                    }
                    None => {
                        eprintln!("--shot needs an output path");
                        std::process::exit(2);
                    }
                }
            }
            "--demo" => {
                i += 1;
                let spec = args.get(i).map(String::as_str).unwrap_or("");
                if !parse_demo(spec, &mut demo) {
                    eprintln!("bad --demo value: {spec}");
                    std::process::exit(2);
                }
            }
            "--log" => {
                i += 1;
                log_path = args.get(i).map(PathBuf::from);
            }
            "--help" | "-h" => {
                print_help();
                return;
            }
            "--version" | "-V" => {
                println!("MacSlide {VERSION}");
                return;
            }
            other => {
                eprintln!("unknown argument: {other} (try --help)");
                std::process::exit(2);
            }
        }
        i += 1;
    }

    log::init(log_path.as_deref());

    if exit {
        let forwarded = platform::notify_existing(false, true);
        logline!("exit request forwarded: {forwarded}");
        return;
    }

    // Single instance: hand `--show` to a running copy and get out of the way.
    if !opts.standalone && platform::notify_existing(show, false) {
        logline!("forwarded show request to the running instance");
        return;
    }

    platform::set_dpi_aware();

    let hotkey = config::load_hotkey();
    logline!(
        "MacSlide {VERSION} starting (standalone={}, show={}, dry_run={}, hotkey={})",
        opts.standalone,
        show,
        opts.dry_run,
        hotkey.label
    );

    let shared = platform::Shared::new();
    opts.show_on_start = show;
    opts.demo = demo;
    opts.hotkey = Some(hotkey);

    if show {
        shared.request_show();
    }

    // The overlay window lives off-screen (and tiny) while idle; begin_show()
    // moves it over the primary monitor when the menu is requested.
    let viewport = eframe::egui::ViewportBuilder::default()
        .with_title(platform::OVERLAY_TITLE)
        .with_decorations(false)
        .with_resizable(false)
        .with_taskbar(false)
        .with_active(false)
        .with_window_level(eframe::egui::WindowLevel::AlwaysOnTop)
        .with_transparent(false)
        .with_inner_size([8.0, 8.0])
        .with_position([-32000.0, -32000.0]);

    let native_options = eframe::NativeOptions {
        viewport,
        vsync: true,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    let result = eframe::run_native(
        "MacSlide",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(MacSlideApp::new(cc, shared, opts)) as Box<dyn eframe::App>)
        }),
    );
    if let Err(err) = result {
        logline!("eframe failed to start: {err}");
        eprintln!("MacSlide: failed to start: {err}");
        std::process::exit(1);
    }
    logline!("main loop exited");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_tokens_parse() {
        let mut demo = Demo::default();
        assert!(!demo.active);
        assert!(parse_demo("shutdown=0.6", &mut demo));
        assert!(demo.active);
        assert!((demo.progress[0] - 0.6).abs() < 1e-6);
        assert!(parse_demo("restart=2.0", &mut demo)); // clamped to 1.0
        assert!((demo.progress[1] - 1.0).abs() < 1e-6);
        assert!(parse_demo("hover-close", &mut demo));
        assert!((demo.hover_close - 1.0).abs() < 1e-6);
        assert!(parse_demo("hover-restart", &mut demo));
        assert!((demo.hover_knob[1] - 1.0).abs() < 1e-6);
        assert!(parse_demo("busy-shutdown", &mut demo));
        assert_eq!(demo.busy, Some(Action::Shutdown));
        assert!(!parse_demo("nonsense", &mut demo));
        assert!(!parse_demo("shutdown=abc", &mut demo));
        assert!(!parse_demo("volume=1", &mut demo));
    }
}

