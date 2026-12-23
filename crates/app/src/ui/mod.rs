//! Отрисовка содержимого островка. Состояние не меняет, а возвращает [`Action`].

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    Align2, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Galley,
    Image, Painter, Pos2, Rect, Sense, TextureId, Ui, UiBuilder, epaint::text::TextWrapping, vec2,
};
use island_core::config::{Color, Colors};
use island_core::{Command, IslandState, SourceId, View};

pub mod account_window;
pub mod color_window;
mod compact;
mod expanded;
mod icons;
pub mod shadow;
pub mod size_window;
pub mod slider_window;
mod track_bar;
mod visualizer;

pub enum Action {
    Command(Command),
    Pin(SourceId),
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub surface: Color32,
}

impl Palette {
    pub fn new(colors: &Colors) -> Self {
        let convert = |Color([r, g, b, a])| Color32::from_rgba_unmultiplied(r, g, b, a);
        Self {
            background: convert(
                colors
                    .background
                    .with_intensity(colors.background_intensity),
            ),
            text: convert(colors.text.with_intensity(colors.text_intensity)),
            text_muted: convert(colors.text_muted),
            accent: convert(colors.accent.with_intensity(colors.accent_intensity)),
            surface: convert(colors.surface),
        }
    }
}

/// Ставит шрифт жирнее, чем Ubuntu Light из egui. Знаки, которых в нем нет, берутся из прежних.
pub fn install_font(ctx: &Context) {
    const NAME: &str = "Ubuntu-Medium";
    let data = FontData::from_static(include_bytes!("../../fonts/Ubuntu-Medium.ttf"));
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(NAME.to_owned(), Arc::new(data));
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, NAME.to_owned());
    ctx.set_fonts(fonts);
}

/// Все, что нужно для отрисовки одного кадра.
pub struct Frame<'a> {
    pub state: &'a IslandState,
    pub palette: &'a Palette,
    pub scale: f32,
    /// Обложка активного трека.
    pub cover: Option<TextureId>,
    pub clock: String,
    pub now: Instant,
    /// Длительность анимации размера в секундах.
    pub animation: f32,
}

/// `content` это место под содержимое, `visible` это видимая сейчас часть островка, `opacity` это
/// непрозрачность содержимого.
pub fn show(
    ui: &mut Ui,
    frame: &Frame<'_>,
    view: View,
    content: Rect,
    visible: Rect,
    opacity: f32,
) -> Option<Action> {
    let mut ui = ui.new_child(UiBuilder::new().max_rect(content));
    ui.set_clip_rect(visible);
    ui.set_opacity(opacity);
    match view {
        View::Clock => compact::clock(&ui, frame, content),
        View::Media => compact::media(&ui, frame, content),
        View::Volume => compact::volume(&ui, frame, content),
        View::Notification => compact::notification(&ui, frame, content),
        View::Expanded => return expanded::show(&mut ui, frame, content),
    }
    None
}

/// Обложка со скругленными углами или нота, если обложки нет.
fn cover(ui: &Ui, frame: &Frame<'_>, rect: Rect, radius: f32, tint: Color32) {
    let radius = CornerRadius::same(radius as u8);
    shadow::rect(ui.painter(), rect, radius, 8.0 * frame.scale, frame.scale);
    if let Some(texture) = frame.cover {
        Image::new((texture, rect.size()))
            .corner_radius(radius)
            .tint(tint)
            .paint_at(ui, rect);
    } else {
        ui.painter()
            .rect_filled(rect, radius, frame.palette.surface);
        icons::note(
            ui.painter(),
            rect.shrink(rect.width() * 0.27),
            frame.palette.accent,
        );
    }
}

/// Одна строка текста, лишнее заменяется многоточием. Возвращает занятое место.
fn text(
    painter: &Painter,
    position: Pos2,
    anchor: Align2,
    text: &str,
    size: f32,
    color: Color32,
    max_width: f32,
) -> Rect {
    let mut job = eframe::egui::text::LayoutJob::simple_singleline(
        text.to_owned(),
        FontId::proportional(size),
        color,
    );
    job.wrap = TextWrapping::truncate_at_width(max_width);
    let galley = painter.layout_job(job);
    let rect = anchor.anchor_size(position, vec2(galley.size().x, galley.size().y));
    text_with_shadow(painter, rect.min, &galley, size, color);
    rect
}

fn text_with_shadow(
    painter: &Painter,
    position: Pos2,
    galley: &Arc<Galley>,
    size: f32,
    color: Color32,
) {
    shadow::under(painter, color, size, |painter, shift| {
        painter.galley_with_override_text_color(position + shift, galley.clone(), Color32::BLACK);
    });
    painter.galley(position, galley.clone(), color);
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

fn format_time(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_is_formatted_with_hours_only_when_needed() {
        assert_eq!(format_time(Duration::from_secs(65)), "01:05");
        assert_eq!(format_time(Duration::from_secs(3661)), "1:01:01");
    }
}
