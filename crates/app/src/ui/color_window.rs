//! Окно с цветами островка, открывается из меню трея.

use eframe::egui::{
    Align2, CentralPanel, Color32, Context, CornerRadius, Frame, Rect, Sense, Ui, ViewportBuilder,
    ViewportId, pos2, vec2,
};
use island_core::config::{Color, Colors, FULL_INTENSITY};

use super::{Palette, text, track_bar};

const TITLE: &str = "Цвет";
const SIZE: [f32; 2] = [460.0, 300.0];
/// Шире, чем 255 точек, чтобы мышью можно было выбрать любое значение.
const BAR_WIDTH: f32 = 256.0;

/// Какой цвет настраивают.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Target {
    #[default]
    Island,
    Text,
    Sliders,
}

impl Target {
    const ALL: [(Self, &str); 3] = [
        (Self::Island, "Островок"),
        (Self::Text, "Шрифт"),
        (Self::Sliders, "Ползунки"),
    ];

    /// Цвет и его интенсивность.
    fn values(self, colors: &mut Colors) -> (&mut Color, &mut u8) {
        match self {
            Self::Island => (&mut colors.background, &mut colors.background_intensity),
            Self::Text => (&mut colors.text, &mut colors.text_intensity),
            Self::Sliders => (&mut colors.accent, &mut colors.accent_intensity),
        }
    }
}

#[derive(Default)]
pub struct Output {
    pub changed: bool,
    /// Ползунок отпустили или цвета сбросили, пора сохранить.
    pub released: bool,
    pub closed: bool,
}

pub fn id() -> ViewportId {
    ViewportId::from_hash_of(TITLE)
}

/// Вызывать каждый кадр, пока окно открыто. Меняет `target` и `colors`.
pub fn show(ctx: &Context, target: &mut Target, colors: &mut Colors) -> Output {
    let builder = ViewportBuilder::default()
        .with_title(TITLE)
        .with_inner_size(SIZE)
        .with_resizable(false)
        .with_maximize_button(false)
        .with_always_on_top();
    // Само окно всегда в цветах по умолчанию: его видно, даже если текст слился с островком.
    let palette = Palette::new(&Colors::default());
    ctx.show_viewport_immediate(id(), builder, |ui, _| {
        let output = CentralPanel::default()
            .frame(Frame::NONE.fill(palette.background))
            .show(ui, |ui| contents(ui, &palette, target, colors))
            .inner;
        Output {
            closed: ui.input(|input| input.viewport().close_requested()),
            ..output
        }
    })
}

fn contents(ui: &Ui, palette: &Palette, target: &mut Target, colors: &mut Colors) -> Output {
    let area = ui.max_rect().shrink2(vec2(24.0, 18.0));
    let mut output = Output::default();

    let mut x = area.left();
    for (choice, name) in Target::ALL {
        let place = Rect::from_min_size(pos2(x, area.top()), vec2(96.0, 28.0));
        if chip(ui, palette, place, name, choice == *target) {
            *target = choice;
        }
        x = place.right() + 8.0;
    }
    let place = Rect::from_min_max(
        pos2(area.right() - 76.0, area.top()),
        pos2(area.right(), area.top() + 28.0),
    );
    if chip(ui, palette, place, "Сбросить", false) {
        *colors = Colors {
            transparency: colors.transparency,
            ..Colors::default()
        };
        output.changed = true;
        output.released = true;
    }

    let (color, intensity) = target.values(colors);
    let mut moved = false;
    let mut row = |index: u8, name: &str, value: &mut u8, max: u8, bar: Color32, enabled: bool| {
        let y = area.top() + 138.0 + 38.0 * f32::from(index);
        let palette = Palette {
            accent: bar,
            ..*palette
        };
        let slider = slider(ui, &palette, area, y, name, (*value, max), enabled);
        if let Some(fraction) = slider.dragged.or(slider.released) {
            *value = (fraction * f32::from(max)).round() as u8;
            moved = true;
        }
        output.released |= slider.released.is_some();
    };
    let [r, g, b, _] = &mut color.0;
    row(0, "Красный", r, 255, Color32::from_rgb(235, 87, 87), true);
    row(1, "Зеленый", g, 255, Color32::from_rgb(76, 187, 108), true);
    row(2, "Синий", b, 255, Color32::from_rgb(82, 139, 255), true);
    let has_color = !color.is_gray();
    row(
        3,
        "Интенсивность",
        intensity,
        FULL_INTENSITY,
        palette.accent,
        has_color,
    );
    if moved {
        output.changed = true;
        if *target != Target::Sliders {
            colors.update_shades();
        }
    }

    let place = Rect::from_min_size(
        pos2(area.left(), area.top() + 44.0),
        vec2(area.width(), 64.0),
    );
    preview(ui, place, &Palette::new(colors));
    output
}

/// Кнопка с надписью, `true` при нажатии.
fn chip(ui: &Ui, palette: &Palette, rect: Rect, name: &str, selected: bool) -> bool {
    let response = ui.interact(rect, ui.scope_id().with(name), Sense::click());
    let (background, color) = if selected {
        (palette.accent, palette.background)
    } else if response.hovered() {
        (palette.surface.gamma_multiply(1.4), palette.text)
    } else {
        (palette.surface, palette.text)
    };
    let radius = CornerRadius::same((rect.height() / 2.0) as u8);
    ui.painter().rect_filled(rect, radius, background);
    text(
        ui.painter(),
        rect.center(),
        Align2::CENTER_CENTER,
        name,
        13.0,
        color,
        rect.width(),
    );
    response.clicked()
}

/// Строка с названием, ползунком и числом. `value` это само число и его максимум.
fn slider(
    ui: &Ui,
    palette: &Palette,
    area: Rect,
    y: f32,
    name: &str,
    (value, max): (u8, u8),
    enabled: bool,
) -> track_bar::Output {
    // Погасшая строка не двигается.
    let opacity = if enabled { 1.0 } else { 0.35 };
    let palette = Palette {
        text: palette.text.gamma_multiply(opacity),
        accent: palette.accent.gamma_multiply(opacity),
        ..*palette
    };
    let label = |x, anchor, value: &str| {
        text(
            ui.painter(),
            pos2(x, y),
            anchor,
            value,
            14.0,
            palette.text,
            area.width(),
        );
    };
    label(area.left(), Align2::LEFT_CENTER, name);
    label(area.right(), Align2::RIGHT_CENTER, &value.to_string());
    let bar = Rect::from_min_size(
        pos2(area.right() - 40.0 - BAR_WIDTH, y - 4.0),
        vec2(BAR_WIDTH, 8.0),
    );
    let fraction = f32::from(value) / f32::from(max);
    track_bar::show(ui, name, bar, fraction, enabled, &palette)
}

/// Маленький островок: ползунки на настоящем видны только под мышью.
fn preview(ui: &Ui, rect: Rect, palette: &Palette) {
    let painter = ui.painter();
    let radius = CornerRadius::same(24);
    // Рамка, чтобы черный островок не сливался с черным окном.
    painter.rect_filled(rect, radius, Color32::from_gray(70));
    painter.rect_filled(rect.shrink(1.0), radius, palette.background.to_opaque());
    let left = rect.left() + 24.0;
    let center = rect.center();
    text(
        painter,
        pos2(left, center.y - 10.0),
        Align2::LEFT_CENTER,
        "Название трека",
        15.0,
        palette.text,
        160.0,
    );
    text(
        painter,
        pos2(left, center.y + 11.0),
        Align2::LEFT_CENTER,
        "Артист",
        13.0,
        palette.text_muted,
        160.0,
    );
    let bar = Rect::from_min_max(
        pos2(center.x, center.y - 3.0),
        pos2(rect.right() - 24.0, center.y + 3.0),
    );
    track_bar::paint(painter, bar, 0.6, palette);
}
