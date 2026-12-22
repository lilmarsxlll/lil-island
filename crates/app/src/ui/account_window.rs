//! Окно со входом в Яндекс Музыку, открывается из меню трея.

use eframe::egui::{
    Align2, CentralPanel, Color32, Context, Frame, Rect, Ui, ViewportBuilder, ViewportId, pos2,
    vec2,
};
use island_core::config::Colors;
use island_core::{Account, Command};

use super::{Palette, chip, text};

const TITLE: &str = "Яндекс Музыка";

pub struct Output {
    /// Что пользователь решил делать со входом.
    pub command: Option<Command>,
    pub closed: bool,
}

pub fn id() -> ViewportId {
    ViewportId::from_hash_of(TITLE)
}

/// Вызывать каждый кадр, пока окно открыто.
pub fn show(ctx: &Context, account: &Account) -> Output {
    let builder = ViewportBuilder::default()
        .with_title(TITLE)
        .with_inner_size([400.0, 176.0])
        .with_resizable(false)
        .with_maximize_button(false)
        .with_always_on_top();
    // Цвета по умолчанию, как и в окне с цветами: код должен быть виден при любой теме.
    let palette = Palette::new(&Colors::default());
    ctx.show_viewport_immediate(id(), builder, |ui, _| {
        let command = CentralPanel::default()
            .frame(Frame::NONE.fill(palette.background))
            .show(ui, |ui| contents(ui, &palette, account))
            .inner;
        Output {
            command,
            closed: ui.input(|input| input.viewport().close_requested()),
        }
    })
}

fn contents(ui: &Ui, palette: &Palette, account: &Account) -> Option<Command> {
    let area = ui.max_rect().shrink2(vec2(24.0, 18.0));
    let line = |y: f32, value: &str, size: f32, color: Color32| {
        text(
            ui.painter(),
            pos2(area.left(), area.top() + y),
            Align2::LEFT_CENTER,
            value,
            size,
            color,
            area.width(),
        );
    };
    // Кнопки стоят внизу слева направо, первая главная.
    let button = |index: u8, name: &str| {
        let size = vec2(168.0, 32.0);
        let x = area.left() + f32::from(index) * (size.x + 8.0);
        let place = Rect::from_min_size(pos2(x, area.bottom() - size.y), size);
        chip(ui, palette, place, name, index == 0)
    };
    let (main, muted) = (palette.text, palette.text_muted);
    match account {
        Account::SignedOut | Account::Failed(_) => {
            if let Account::Failed(reason) = account {
                line(12.0, reason, 16.0, main);
            } else {
                line(12.0, "Лайки из островка", 16.0, main);
            }
            line(
                42.0,
                "После входа у треков Яндекс Музыки появится",
                13.0,
                muted,
            );
            line(
                62.0,
                "сердечко. Пароль вводится только на странице Яндекса.",
                13.0,
                muted,
            );
            button(0, "Войти").then_some(Command::SignIn)
        }
        Account::Connecting => {
            line(12.0, "Запрашиваем код у Яндекса", 16.0, main);
            None
        }
        Account::Confirming { code, url } => {
            line(12.0, code, 28.0, palette.accent);
            line(
                48.0,
                "Введите этот код на открывшейся странице:",
                13.0,
                muted,
            );
            line(68.0, url, 13.0, main);
            if button(0, "Открыть страницу") {
                Some(Command::SignIn)
            } else {
                button(1, "Отменить").then_some(Command::SignOut)
            }
        }
        Account::SignedIn => {
            line(12.0, "Вы вошли", 16.0, main);
            line(
                42.0,
                "Сердечко в островке ставит и снимает отметку",
                13.0,
                muted,
            );
            line(62.0, "\"Мне нравится\" в вашей Яндекс Музыке.", 13.0, muted);
            button(0, "Выйти").then_some(Command::SignOut)
        }
    }
}
