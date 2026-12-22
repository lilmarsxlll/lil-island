// Без консольного окна в релизе.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::{Result, anyhow, bail};
use eframe::egui::ViewportBuilder;
use island_platform::Backend;
use tracing_subscriber::EnvFilter;

mod animation;
mod app;
mod placement;
mod settings;
mod tray_icon;
mod ui;

fn main() -> Result<()> {
    // У программы нет консоли: без этого окна неудачный запуск выглядел бы так, будто щелчок не
    // сработал.
    run().inspect_err(|error| island_platform::show_error(&format!("{error:#}")))
}

fn run() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("warn,lil_island=info,island_platform=info")),
        )
        .init();

    let backend = match std::env::args().nth(1).as_deref() {
        None => Backend::default(),
        Some("demo") => Backend::Demo,
        Some(other) => bail!("неизвестный аргумент {other:?}, доступен только demo"),
    };
    let config = settings::load()?;

    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("lil-island")
            .with_app_id("lil-island")
            .with_inner_size(placement::window_size(config.size.clock, config.size.scale))
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false),
        ..Default::default()
    };
    eframe::run_native(
        "lil-island",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, config, backend)))),
    )
    .map_err(|error| anyhow!("не удалось открыть окно: {error}"))
}
