//! Процесс с одним окном настроек, см. [`crate::settings_window`].

use std::sync::mpsc::{Receiver, channel};
use std::{io, process, thread};

use anyhow::{Context as _, Result, anyhow, bail};
use eframe::egui::{Context, Ui, ViewportCommand};

use crate::settings_window::{Page, Request, ToWindow, Values, send};
use crate::tray_icon;
use crate::ui::slider_window::Slider;
use crate::ui::{self, Palette, account_window, color_window, size_window, slider_window};

const ANIMATION_SLIDER: Slider = Slider {
    label: "Плавность",
    range: 0.0..=50.0,
};

/// Возвращается, когда окно закрыли.
pub fn run(page: Page) -> Result<()> {
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    if line.is_empty() {
        bail!("окно настроек открывается из меню островка");
    }
    let ToWindow::Values(values) = parse(&line)? else {
        bail!("островок не прислал настройки");
    };

    let window = match page {
        Page::Size => size_window::window(),
        Page::Animation => slider_window::window("Анимации", 1),
        Page::Color => color_window::window(),
        Page::Account => account_window::window(),
    };
    let options = eframe::NativeOptions {
        viewport: window
            .with_app_id("lil-island")
            .with_icon(tray_icon::window())
            .with_resizable(false)
            .with_maximize_button(false)
            .with_always_on_top(),
        ..Default::default()
    };
    eframe::run_native(
        "lil-island",
        options,
        Box::new(move |cc| {
            ui::install_font(&cc.egui_ctx);
            Ok(Box::new(SettingsApp {
                page,
                values,
                target: color_window::Target::default(),
                inbox: listen(cc.egui_ctx.clone()),
            }))
        }),
    )
    .map_err(|error| anyhow!("не удалось открыть окно настроек: {error}"))
}

fn parse(line: &str) -> Result<ToWindow> {
    serde_json::from_str(line).context("непонятное сообщение островка")
}

fn listen(ctx: Context) -> Receiver<ToWindow> {
    let (outbox, inbox) = channel();
    thread::spawn(move || {
        for line in io::stdin().lines().map_while(Result::ok) {
            match parse(&line) {
                Ok(message) => {
                    if outbox.send(message).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
                Err(error) => tracing::warn!("{error:#}"),
            }
        }
        // Островка больше нет, сохранять настройки некому.
        process::exit(0);
    });
    inbox
}

struct SettingsApp {
    page: Page,
    values: Values,
    /// Какой цвет выбран в окне с цветами.
    target: color_window::Target,
    inbox: Receiver<ToWindow>,
}

impl eframe::App for SettingsApp {
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        while let Ok(message) = self.inbox.try_recv() {
            match message {
                ToWindow::Values(values) => self.values.update(self.page, values),
                ToWindow::Focus => {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let values = &mut self.values;
        let (changed, released) = match self.page {
            Page::Size => {
                let palette = Palette::new(&values.colors);
                let output = size_window::show(
                    ui,
                    &palette,
                    &mut values.scale,
                    &mut values.compact,
                    &mut values.expanded,
                );
                // Мышь одна, поэтому двигается только один ползунок.
                let changed = if output.scale_changed {
                    Some(Request::Scale(values.scale))
                } else if output.compact_changed {
                    Some(Request::Compact(values.compact))
                } else {
                    output
                        .expanded_changed
                        .then_some(Request::Expanded(values.expanded))
                };
                (changed, output.released)
            }
            Page::Animation => {
                let palette = Palette::new(&values.colors);
                let value = f32::from(values.animation);
                let output = slider_window::panel(ui, &palette, |ui| {
                    ANIMATION_SLIDER.show(ui, &palette, 0, value)
                });
                let changed = output.value.map(|value| {
                    values.animation = value as u8;
                    Request::Animation(values.animation)
                });
                (changed, output.released)
            }
            Page::Color => {
                let output = color_window::show(ui, &mut self.target, &mut values.colors);
                let changed = output
                    .changed
                    .then(|| Request::Colors(values.colors.clone()));
                (changed, output.released)
            }
            Page::Account => (account_window::show(ui, &values.account), false),
        };
        if changed.is_some() {
            // Ползунок рисуется до того, как сдвинется, поэтому нужен еще кадр.
            ui.ctx().request_repaint();
        }
        for request in changed.into_iter().chain(released.then_some(Request::Save)) {
            if let Err(error) = send(&mut io::stdout(), &request) {
                tracing::warn!(%error, "островок не отвечает");
            }
        }
    }
}
