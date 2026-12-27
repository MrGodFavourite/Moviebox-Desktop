#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod embedded;
mod engine;
mod livetv;
mod media;
mod platform;
mod prefs;
mod services;
mod state;
mod ui;

use app::{LaunchOptions, MovieBoxApp};

fn load_app_icon() -> Option<egui::IconData> {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).ok()
}

/// Initializes desktop DNS/DoH environment flags once at single-threaded startup
/// so `moviebox_tui::net` uses public DNS primary and honors saved DoH settings.
fn init_desktop_network_env() {
    let saved_prefs = prefs::DesktopPrefs::load_default();
    let raw_doh = saved_prefs.doh_provider().trim();
    let doh_provider = if raw_doh.is_empty() {
        "cloudflare"
    } else {
        raw_doh
    };
    let doh_custom = saved_prefs.doh_custom_url().trim();
    livetv::doh::set_active(doh_provider, doh_custom);
    moviebox_tui::net::set_runtime_doh_config(doh_provider, doh_custom);

    // SAFETY: Called once on the main thread at process startup before spawning any threads.
    unsafe {
        if std::env::var_os("MOVIEBOX_DESKTOP").is_none() {
            std::env::set_var("MOVIEBOX_DESKTOP", "1");
        }
        if std::env::var_os("MOVIEBOX_DOH").is_none() {
            let val = if livetv::doh::is_active() { "1" } else { "0" };
            std::env::set_var("MOVIEBOX_DOH", val);
        }
    }
}

/// On Windows release builds (`windows_subsystem = "windows"`), re-attaches to the parent
/// terminal so CLI flags (`--version`, `--self-check`, `--addons-web`) print output visibly.
#[cfg(target_os = "windows")]
fn attach_parent_console() {
    unsafe extern "system" {
        fn AttachConsole(dw_process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    // SAFETY: Standard Win32 call; harmless if there is no parent console.
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_parent_console() {}

/// Headless phone-pairing server: prints the one-time URL and waits for one install.
fn run_addons_web() {
    let Ok(rt) = tokio::runtime::Runtime::new() else {
        eprintln!("Could not start the async runtime.");
        return;
    };
    rt.block_on(async {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        match services::addons_web::start_addon_web_server(tx).await {
            Ok(handle) => {
                println!("Open this on your phone (same Wi-Fi): {}", handle.url);
                let wait = std::time::Duration::from_secs(600);
                match tokio::time::timeout(wait, rx.recv()).await {
                    Ok(Some(name)) => println!("Installed addon: {name}"),
                    _ => println!("Pairing expired without an install."),
                }
                // Give the confirmation page time to reach the phone.
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                handle.stop();
            }
            Err(err) => eprintln!("{err}"),
        }
    });
}

fn main() -> eframe::Result<()> {
    moviebox_tui::net::init_tls();
    init_desktop_network_env();
    let args: Vec<String> = std::env::args().skip(1).collect();

    if let Some(pos) = args.iter().position(|a| a == "--proxy-for-vlc") {
        let target_url = args.get(pos + 1).cloned().unwrap_or_default();
        let sub_url = args.get(pos + 2).cloned().filter(|s| !s.is_empty());
        let max_height = args
            .get(pos + 3)
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&h| h > 0);
        if let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
        {
            rt.block_on(moviebox_tui::proxy::run_sidecar(target_url, sub_url, max_height));
        }
        return Ok(());
    }

    if args.iter().any(|a| a == "--version" || a == "-V") {
        attach_parent_console();
        println!("moviebox-desktop {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    if args.iter().any(|a| a == "--self-check") {
        attach_parent_console();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        if let Ok(rt) = rt {
            let service = moviebox_tui::service::MovieBoxService::new();
            let lines = rt.block_on(services::diagnostics::run_self_test(&service));
            for line in lines {
                println!("{line}");
            }
        }
        return Ok(());
    }

    if args.iter().any(|a| a == "--addons-web") {
        attach_parent_console();
        run_addons_web();
        return Ok(());
    }

    moviebox_tui::logging::init();
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("panic: {info}");
        moviebox_tui::logging::flush();
        default_hook(info);
    }));

    let opts = LaunchOptions {
        start_livetv: args.iter().any(|a| a == "--livetv" || a == "--live-tv"),
        start_menu: args.iter().any(|a| a == "--menu" || a == "--search"),
        start_addons_web: args
            .iter()
            .any(|a| a == "--addons-gui" || a == "--addons-web-ui"),
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("MovieBox Desktop")
        .with_inner_size([1280.0, 720.0])
        .with_min_inner_size([960.0, 540.0]);

    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let result = eframe::run_native(
        "MovieBox Desktop",
        native_options,
        Box::new(move |cc| Ok(Box::new(MovieBoxApp::new(cc, opts)?))),
    );
    if let Err(err) = &result {
        log::error!("startup failed: {err}");
    }
    moviebox_tui::logging::flush();
    result
}
