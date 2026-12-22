//! Окно виджета: события платформы, наведение, перетаскивание, анимация размера, положение.

use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Local, Timelike as _};
use eframe::egui::{
    ColorImage, Context, CornerRadius, CursorIcon, PointerButton, Pos2, Rect, Sense, TextureFilter,
    TextureHandle, TextureId, TextureOptions, Ui, Vec2, ViewportCommand, Visuals, pos2,
};
use island_core::{Config, Cover, IslandState, PlaybackStatus, View};
use island_platform::tray::{Tray, TrayEvent};
use island_platform::{Backend, Monitor, Platform};

use crate::placement;
use crate::settings;
use crate::tray_icon;
use crate::ui::{self, Action, Palette, size_window};

pub struct App {
    config: Config,
    palette: Palette,
    state: IslandState,
    platform: Platform,
    monitors: Vec<Monitor>,
    /// `None`, если трея в системе нет.
    tray: Option<Tray>,
    visible: bool,
    /// Открыто ли окно с размером островка.
    size_window: bool,
    size: Spring,
    /// Размер окна, который мы запросили последним.
    window: Vec2,
    /// Масштаб экрана, для которого посчитано место окна. `None`, если место надо посчитать заново.
    placed_at: Option<f32>,
    /// За какую точку окна островок держат мышью. `None`, если его не двигают.
    grab: Option<Vec2>,
    left_at: Option<Instant>,
    /// Последняя загруженная обложка, чтобы не грузить ее в видеопамять каждый кадр.
    cover: Option<(Arc<Cover>, TextureHandle)>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, config: Config, backend: Backend) -> Self {
        let ctx = cc.egui_ctx.clone();
        let platform = island_platform::spawn(backend, move || ctx.request_repaint());
        let ctx = cc.egui_ctx.clone();
        let tray = Tray::new(
            tray_icon::draw(config.colors.accent),
            tray_icon::SIDE,
            config.colors.transparency,
            move || ctx.request_repaint(),
        )
        .inspect_err(|error| tracing::warn!(%error, "значок в трее не создан"))
        .ok();
        // egui просит для окна без рамки тень, а из-за нее над окном остается полоска в пиксель.
        #[cfg(windows)]
        if let Some(window) = cc.winit_window() {
            winit::platform::windows::WindowExtWindows::set_undecorated_shadow(&**window, false);
        }
        Self {
            palette: Palette::new(&config.colors),
            state: IslandState::new(&config.behavior),
            platform,
            monitors: island_platform::monitors(),
            tray,
            visible: true,
            size_window: false,
            size: Spring::new(Vec2::from(config.size.clock) * config.size.scale),
            window: placement::window_size(config.size.clock, config.size.scale),
            placed_at: None,
            grab: None,
            left_at: None,
            cover: None,
            config,
        }
    }

    /// Наведение с задержкой на уход, чтобы островок не дергался на границе.
    fn update_hover(&mut self, inside: bool, dragging: bool, now: Instant) {
        if inside || dragging {
            self.left_at = None;
            self.state.set_hovered(true);
        } else if self.state.view() == View::Expanded {
            let left_at = *self.left_at.get_or_insert(now);
            if now >= left_at + self.collapse_delay() {
                self.left_at = None;
                self.state.set_hovered(false);
            }
        }
    }

    fn collapse_delay(&self) -> Duration {
        Duration::from_millis(self.config.behavior.collapse_delay_ms)
    }

    /// Островок берут мышью за любое место, кроме ползунков, и переносят, в том числе на другой
    /// монитор.
    fn drag(&mut self, ui: &Ui, island: Rect) {
        let ctx = ui.ctx();
        // Кнопки и ползунки добавляются позже, поэтому лежат выше и получают мышь первыми.
        let response = ui.interact(island, ui.scope_id().with("island"), Sense::drag());
        if !response.dragged_by(PointerButton::Primary) {
            if self.grab.take().is_some()
                && let Err(error) = settings::save_position(&self.config.position)
            {
                tracing::warn!("место островка не сохранено: {error:#}");
            }
            return;
        }
        // Пока сдвиг не больше этого, egui считает нажатие кликом.
        let click = ctx.options(|options| options.input_options.max_click_dist);
        let moved = response.total_drag_delta().unwrap_or_default().length();
        if self.grab.is_none() && moved <= click {
            return;
        }

        let Some((cursor, corner)) = cursor_and_window(ctx) else {
            return;
        };
        ctx.set_cursor_icon(CursorIcon::Grabbing);
        let grab = *self.grab.get_or_insert(cursor - corner);
        if let Some(position) = placement::dragged(
            self.window,
            cursor - grab,
            cursor,
            &self.monitors,
            ctx.pixels_per_point(),
        ) && position != self.config.position
        {
            self.config.position = position;
            self.placed_at = None;
        }
    }

    /// Окно растет сразу, а уменьшается после анимации: так содержимое не обрезается.
    fn update_window(&mut self, ctx: &Context, target: [f32; 2]) {
        let wanted = placement::window_size(target, self.config.size.scale);
        let size = if self.size.settled() {
            wanted
        } else {
            self.window.max(wanted)
        };
        let scale = ctx.pixels_per_point();
        if size == self.window && self.placed_at == Some(scale) {
            return;
        }
        self.window = size;
        self.placed_at = Some(scale);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        if let Some(position) =
            placement::window_position(size, &self.config.position, &self.monitors, scale)
        {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(position));
        }
    }

    /// Текстура обложки активного трека.
    fn cover_texture(&mut self, ctx: &Context) -> Option<TextureId> {
        let cover = self.state.active_session()?.cover.as_ref()?;
        if let Some((loaded, texture)) = &self.cover
            && Arc::ptr_eq(loaded, cover)
        {
            return Some(texture.id());
        }
        let side = cover.side as usize;
        let image = ColorImage::from_rgba_unmultiplied([side, side], &cover.rgba);
        let options = TextureOptions {
            // Обложка сильно уменьшается, без мипмапов она рябит.
            mipmap_mode: Some(TextureFilter::Linear),
            ..TextureOptions::LINEAR
        };
        let texture = ctx.load_texture("cover", image, options);
        let id = texture.id();
        self.cover = Some((cover.clone(), texture));
        Some(id)
    }

    fn handle_tray(&mut self, ctx: &Context) {
        let Some(tray) = &self.tray else { return };
        while let Ok(event) = tray.events.try_recv() {
            match event {
                TrayEvent::Toggle => {
                    self.visible = !self.visible;
                    tray.set_island_visible(self.visible);
                    ctx.send_viewport_cmd(ViewportCommand::Visible(self.visible));
                }
                TrayEvent::Size => {
                    // Размер подбирают на глаз, поэтому островок должен быть виден.
                    if !self.visible {
                        self.visible = true;
                        tray.set_island_visible(true);
                        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    }
                    if self.size_window {
                        ctx.send_viewport_cmd_to(size_window::id(), ViewportCommand::Focus);
                    }
                    self.size_window = true;
                }
                TrayEvent::Transparency(percent) => {
                    tray.set_transparency(percent);
                    self.config.colors.transparency = percent;
                    if let Err(error) = settings::save_transparency(percent) {
                        tracing::warn!("прозрачность не сохранена: {error:#}");
                    }
                }
                TrayEvent::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
            }
        }
    }

    fn show_size_window(&mut self, ctx: &Context) {
        if !self.size_window {
            return;
        }
        let output = size_window::show(ctx, &self.palette, self.config.size.scale);
        if let Some(scale) = output.scale {
            self.config.size.scale = scale;
            ctx.request_repaint();
        }
        if output.released
            && let Err(error) = settings::save_scale(self.config.size.scale)
        {
            tracing::warn!("размер островка не сохранен: {error:#}");
        }
        if output.closed {
            self.size_window = false;
            // Окно закроется, когда его не покажут в следующем кадре.
            ctx.request_repaint();
        }
    }

    fn handle(&mut self, action: Action) {
        match action {
            Action::Pin(id) => self.state.pin_source(id),
            Action::Command(command) => {
                if self.platform.commands.send(command).is_err() {
                    tracing::error!("платформа не принимает команды");
                }
            }
        }
    }

    /// Через сколько перерисоваться, если никто не разбудит раньше.
    fn next_repaint(&self, now: Instant) -> Duration {
        // Пока островок тянут, его двигает каждый кадр, а не событие мыши.
        if !self.size.settled() || self.grab.is_some() {
            return Duration::ZERO;
        }
        let to_next_minute = 60 - u64::from(Local::now().second().min(59));
        let mut wait = Duration::from_secs(to_next_minute);
        let playing = self
            .state
            .active_session()
            .is_some_and(|s| s.status == PlaybackStatus::Playing);
        if playing {
            wait = wait.min(Duration::from_millis(500));
        }
        if let Some(left_at) = self.left_at {
            let collapse_at = left_at + self.collapse_delay();
            wait = wait.min(collapse_at.saturating_duration_since(now));
        }
        if let Some(deadline) = self.state.next_deadline() {
            wait = wait.min(deadline.saturating_duration_since(now));
        }
        wait
    }
}

impl eframe::App for App {
    fn clear_color(&self, _: &Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    /// Работает и при скрытом окне, поэтому события копиться не будут.
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        let now = Instant::now();
        self.handle_tray(ctx);
        // Монитор могли подключить, отключить или сменить ему разрешение.
        let monitors = island_platform::monitors();
        if monitors != self.monitors {
            self.monitors = monitors;
            self.placed_at = None;
        }
        while let Ok(event) = self.platform.events.try_recv() {
            self.state.apply(event, now);
        }
        self.state.tick(now);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();

        let island = placement::island_rect(ui.max_rect(), self.size.value, &self.config.position);
        let inside = pointer(&ctx).is_some_and(|pointer| island.contains(pointer));
        self.update_hover(inside, ctx.egui_is_using_pointer(), now);

        let view = self.state.view();
        let sizes = &self.config.size;
        let target = match view {
            View::Clock => sizes.clock,
            View::Media | View::Volume => sizes.compact,
            View::Notification => sizes.notification,
            View::Expanded => sizes.expanded,
        };
        self.size.target = Vec2::from(target) * sizes.scale;
        self.size.step(ctx.input(|i| i.stable_dt));
        self.drag(ui, island);
        self.update_window(&ctx, target);

        let island = placement::island_rect(ui.max_rect(), self.size.value, &self.config.position);
        let radius = (self.config.size.corner_radius * self.config.size.scale)
            .min(island.height() / 2.0)
            .min(127.0);
        ui.painter().rect_filled(
            island,
            CornerRadius::same(radius as u8),
            // Только заливка: этим же цветом написан текст на выбранном источнике.
            self.palette
                .background
                .gamma_multiply(1.0 - f32::from(self.config.colors.transparency) / 100.0),
        );

        let cover = self.cover_texture(&ctx);
        let frame = ui::Frame {
            state: &self.state,
            palette: &self.palette,
            scale: self.config.size.scale,
            cover,
            clock: Local::now()
                .format(&self.config.behavior.clock_format)
                .to_string(),
            now,
        };
        // Содержимое сразу получает итоговый размер, а растущий островок его открывает.
        let content = placement::island_rect(island, self.size.target, &self.config.position);
        let content = content.translate(island.center() - content.center());
        if let Some(action) = ui::show(ui, &frame, view, content, island) {
            self.handle(action);
        }

        self.show_size_window(&ctx);
        ctx.request_repaint_after(self.next_repaint(now));
    }
}

/// Мышь в координатах окна. `None`, если она не над окном.
fn pointer(ctx: &Context) -> Option<Pos2> {
    let latest = ctx.pointer_latest_pos()?;
    // Островок внизу экрана раскрывается вверх, и окно сдвигается под неподвижным курсором. egui
    // до следующего движения мыши помнит прежнюю позицию.
    Some(cursor_and_window(ctx).map_or(latest, |(cursor, corner)| (cursor - corner).to_pos2()))
}

/// Курсор и левый верхний угол окна на экране, в логических пикселях. `None`, если система их не
/// сообщает.
fn cursor_and_window(ctx: &Context) -> Option<(Pos2, Pos2)> {
    let (x, y) = island_platform::cursor()?;
    let window = ctx.input(|input| input.viewport().inner_rect)?;
    Some((
        pos2(x as f32, y as f32) / ctx.pixels_per_point(),
        window.min,
    ))
}

/// Пружина с легким перелетом, как у Dynamic Island.
struct Spring {
    value: Vec2,
    velocity: Vec2,
    target: Vec2,
}

impl Spring {
    const STIFFNESS: f32 = 320.0;
    const DAMPING: f32 = 28.0;
    const STEP: f32 = 1.0 / 240.0;

    fn new(value: Vec2) -> Self {
        Self {
            value,
            velocity: Vec2::ZERO,
            target: value,
        }
    }

    fn settled(&self) -> bool {
        self.value == self.target
    }

    fn step(&mut self, dt: f32) {
        // Мелкие шаги, чтобы пружина не разлеталась при низком FPS.
        let mut left = dt.min(0.1);
        while left > 0.0 && !self.settled() {
            let step = left.min(Self::STEP);
            left -= step;
            let force =
                (self.target - self.value) * Self::STIFFNESS - self.velocity * Self::DAMPING;
            self.velocity += force * step;
            self.value += self.velocity * step;
            if (self.target - self.value).length() < 0.3 && self.velocity.length() < 5.0 {
                self.value = self.target;
                self.velocity = Vec2::ZERO;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_reaches_target_with_small_overshoot() {
        let mut spring = Spring::new(Vec2::new(120.0, 36.0));
        spring.target = Vec2::new(380.0, 196.0);
        let mut widest = 0.0_f32;
        for _ in 0..120 {
            spring.step(1.0 / 60.0);
            widest = widest.max(spring.value.x);
        }
        assert!(spring.settled());
        // Перелет должен помещаться в прозрачные поля окна (по 12 с каждой стороны).
        assert!(widest > 380.0 && widest < 404.0, "{widest}");
    }
}
