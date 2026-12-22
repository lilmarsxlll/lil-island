//! Окно виджета: события платформы, наведение, анимация размера, положение.

use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Local, Timelike as _};
use eframe::egui::{
    ColorImage, Context, CornerRadius, TextureFilter, TextureHandle, TextureId, TextureOptions, Ui,
    Vec2, ViewportCommand, Visuals,
};
use island_core::{Config, Cover, IslandState, PlaybackStatus, View};
use island_platform::tray::{Tray, TrayEvent};
use island_platform::{Backend, Monitor, Platform};

use crate::placement;
use crate::tray_icon;
use crate::ui::{self, Action, Palette};

pub struct App {
    config: Config,
    palette: Palette,
    state: IslandState,
    platform: Platform,
    monitors: Vec<Monitor>,
    /// `None`, если трея в системе нет.
    tray: Option<Tray>,
    visible: bool,
    size: Spring,
    /// Размер окна, который мы запросили последним.
    window: Vec2,
    placed: bool,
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
            move || ctx.request_repaint(),
        )
        .inspect_err(|error| tracing::warn!(%error, "значок в трее не создан"))
        .ok();
        Self {
            palette: Palette::new(&config.colors),
            state: IslandState::new(&config.behavior),
            platform,
            monitors: island_platform::monitors(),
            tray,
            visible: true,
            size: Spring::new(Vec2::from(config.size.clock) * config.size.scale),
            window: placement::window_size(config.size.clock, config.size.scale),
            placed: false,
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

    /// Окно растет сразу, а уменьшается после анимации: так содержимое не обрезается.
    fn update_window(&mut self, ctx: &Context, target: [f32; 2]) {
        let wanted = placement::window_size(target, self.config.size.scale);
        let size = if self.size.settled() {
            wanted
        } else {
            self.window.max(wanted)
        };
        if size == self.window && self.placed {
            return;
        }
        self.window = size;
        self.placed = true;
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        if let Some(position) = placement::window_position(
            size,
            &self.config.position,
            &self.monitors,
            ctx.pixels_per_point(),
        ) {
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
                TrayEvent::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
            }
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
        if !self.size.settled() {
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
        while let Ok(event) = self.platform.events.try_recv() {
            self.state.apply(event, now);
        }
        self.state.tick(now);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();

        let island = placement::island_rect(ui.max_rect(), self.size.value, &self.config.position);
        let inside = ctx
            .pointer_latest_pos()
            .is_some_and(|pointer| island.contains(pointer));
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
        self.update_window(&ctx, target);

        let island = placement::island_rect(ui.max_rect(), self.size.value, &self.config.position);
        let radius = (self.config.size.corner_radius * self.config.size.scale)
            .min(island.height() / 2.0)
            .min(127.0);
        ui.painter().rect_filled(
            island,
            CornerRadius::same(radius as u8),
            self.palette.background,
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

        ctx.request_repaint_after(self.next_repaint(now));
    }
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
