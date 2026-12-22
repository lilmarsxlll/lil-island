// Без консольного окна в релизе.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs;
use std::io::ErrorKind;

use anyhow::{Context as _, Result, anyhow, bail};
use directories::ProjectDirs;
use eframe::egui::ViewportBuilder;
use island_core::Config;
use island_platform::Backend;
use tracing_subscriber::EnvFilter;

mod app;
mod placement;
mod tray_icon;
mod ui;

fn main() -> Result<()> {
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
    let config = load_config()?;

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

/// Windows: `%APPDATA%\lil-island\config\config.toml`, Linux: `~/.config/lil-island/config.toml`.
fn load_config() -> Result<Config> {
    let dirs = ProjectDirs::from("", "", "lil-island").context("не найдена домашняя папка")?;
    let path = dirs.config_dir().join("config.toml");
    match fs::read_to_string(&path) {
        Ok(text) => Config::from_toml(&text)
            .with_context(|| format!("ошибка в настройках {}", path.display())),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            tracing::info!(path = %path.display(), "файла настроек нет, беру значения по умолчанию");
            Ok(Config::default())
        }
        Err(error) => Err(error).with_context(|| format!("не читается {}", path.display())),
    }
}
