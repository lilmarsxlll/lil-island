// Без консольного окна в релизе.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::{Context as _, Result, anyhow, bail};
use eframe::egui::ViewportBuilder;
use island_platform::Backend;
use settings_window::Page;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::prelude::*;

mod animation;
mod app;
mod placement;
mod settings;
mod settings_app;
mod settings_window;
mod tray_icon;
mod ui;

fn main() -> Result<()> {
    // У программы нет консоли: без этого окна неудачный запуск выглядел бы так, будто щелчок не
    // сработал.
    run().inspect_err(|error| island_platform::show_error(&format!("{error:#}")))
}

fn run() -> Result<()> {
    let filter = match std::env::var("RUST_LOG") {
        Ok(filter) => filter.parse::<Targets>().context("непонятный RUST_LOG")?,
        Err(_) => "warn,lil_island=info,island_platform=info".parse()?,
    };
    // В stdout окно настроек пишет ответы островку.
    let log = tracing_subscriber::fmt::layer().with_writer(std::io::stderr);
    tracing_subscriber::registry()
        .with(log.with_filter(filter))
        .init();

    let mut args = std::env::args().skip(1);
    let backend = match args.next().as_deref() {
        None => Backend::default(),
        Some("demo") => Backend::Demo,
        Some(settings_window::ARGUMENT) => {
            let page = args.next().and_then(|name| Page::from_name(&name));
            return settings_app::run(page.context("неизвестное окно настроек")?);
        }
        Some(other) => bail!("неизвестный аргумент {other:?}, доступен только demo"),
    };
    let config = settings::load()?;

    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("lil-island")
            .with_app_id("lil-island")
            .with_icon(tray_icon::window())
            .with_inner_size(placement::window_size(config.size.clock, config.size.scale))
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false),
        ..Default::default()
    };
    let result = eframe::run_native(
        "lil-island",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, config, backend)))),
    );
    island_platform::shutdown();
    result.map_err(|error| anyhow!("не удалось открыть окно: {error}"))
}
