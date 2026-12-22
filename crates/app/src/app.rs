//! Окно виджета: события платформы, наведение, перетаскивание, размер, положение.

use std::mem;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Local, Timelike as _};
use eframe::egui::{
    ColorImage, Context, CornerRadius, CursorIcon, PointerButton, Pos2, Rect, Sense, TextureFilter,
    TextureHandle, TextureId, TextureOptions, Ui, Vec2, ViewportCommand, Visuals, pos2,
};
use island_core::{Command, Config, Cover, IslandState, PlaybackStatus, View};
use island_platform::tray::{Tray, TrayEvent};
use island_platform::{Backend, Monitor, Platform};

use crate::animation::{self, Fade, Glide};
use crate::placement;
use crate::settings;
use crate::tray_icon;
use crate::ui::slider_window::Slider;
use crate::ui::{self, Action, Palette, account_window, color_window, size_window};

const ANIMATION_SLIDER: Slider = Slider {
    title: "Анимации",
    label: "Плавность",
    range: 0.0..=50.0,
};

/// Тень островка целиком помещается в прозрачные поля окна, см. `placement::PADDING`.
const SHADOW_BLUR: f32 = 18.0;
const SHADOW_SHIFT: f32 = 2.0;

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
    /// Открыто ли окно с плавностью анимаций.
    animation_window: bool,
    /// Какой цвет выбран в окне с цветами. `None`, если окно закрыто.
    color_window: Option<color_window::Target>,
    /// Открыто ли окно со входом в Яндекс Музыку.
    account_window: bool,
    size: Glide,
    fade: Fade,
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
        ui::install_font(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let platform = island_platform::spawn(backend, move || ctx.request_repaint());
        let ctx = cc.egui_ctx.clone();
        let tray = Tray::new(
            tray_icon::draw(&config.colors),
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
            animation_window: false,
            color_window: None,
            account_window: false,
            fade: Fade::new(View::Clock),
            size: Glide::new(Vec2::from(config.size.clock) * config.size.scale),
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
                    show_island(ctx, tray, &self.platform, self.visible);
                }
                TrayEvent::Size | TrayEvent::Animation | TrayEvent::Color | TrayEvent::Account => {
                    // Размер, анимации и цвет подбирают на глаз, а при скрытом островке остальные
                    // окна и не рисуются.
                    if !self.visible {
                        self.visible = true;
                        show_island(ctx, tray, &self.platform, true);
                    }
                    let (was_open, id) = match event {
                        TrayEvent::Size => (
                            mem::replace(&mut self.size_window, true),
                            size_window::SLIDER.id(),
                        ),
                        TrayEvent::Animation => (
                            mem::replace(&mut self.animation_window, true),
                            ANIMATION_SLIDER.id(),
                        ),
                        TrayEvent::Account => (
                            mem::replace(&mut self.account_window, true),
                            account_window::id(),
                        ),
                        _ => {
                            let was_open = self.color_window.is_some();
                            self.color_window.get_or_insert_default();
                            (was_open, color_window::id())
                        }
                    };
                    if was_open {
                        ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
                    }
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
        if let Some(scale) = output.value {
            self.config.size.scale = scale;
        }
        if output.released
            && let Err(error) = settings::save_scale(self.config.size.scale)
        {
            tracing::warn!("размер островка не сохранен: {error:#}");
        }
        self.size_window = !output.closed;
        if output.value.is_some() || output.closed {
            // Окно закроется, когда его не покажут в следующем кадре.
            ctx.request_repaint();
        }
    }

    fn show_animation_window(&mut self, ctx: &Context) {
        if !self.animation_window {
            return;
        }
        let smoothness = &mut self.config.behavior.animation;
        let output = ANIMATION_SLIDER.show(ctx, &self.palette, f32::from(*smoothness));
        if let Some(value) = output.value {
            *smoothness = value as u8;
        }
        if output.released
            && let Err(error) = settings::save_animation(*smoothness)
        {
            tracing::warn!("плавность анимаций не сохранена: {error:#}");
        }
        self.animation_window = !output.closed;
        if output.value.is_some() || output.closed {
            ctx.request_repaint();
        }
    }

    fn show_color_window(&mut self, ctx: &Context) {
        let Some(target) = &mut self.color_window else {
            return;
        };
        let output = color_window::show(ctx, target, &mut self.config.colors);
        if output.changed {
            self.palette = Palette::new(&self.config.colors);
        }
        if output.released {
            if let Err(error) = settings::save_colors(&self.config.colors) {
                tracing::warn!("цвета не сохранены: {error:#}");
            }
            if let Some(tray) = &self.tray
                && let Err(error) =
                    tray.set_icon(tray_icon::draw(&self.config.colors), tray_icon::SIDE)
            {
                tracing::warn!(%error, "значок в трее не перекрашен");
            }
        }
        if output.closed {
            self.color_window = None;
        }
        if output.changed || output.closed {
            ctx.request_repaint();
        }
    }

    fn show_account_window(&mut self, ctx: &Context) {
        if !self.account_window {
            return;
        }
        let output = account_window::show(ctx, self.state.account());
        if let Some(command) = output.command {
            self.handle(Action::Command(command));
        }
        if output.closed {
            self.account_window = false;
            ctx.request_repaint();
        }
    }

    /// Размер островка с этим содержимым, до умножения на масштаб.
    fn view_size(&self, view: View) -> [f32; 2] {
        let sizes = &self.config.size;
        match view {
            View::Clock => sizes.clock,
            View::Media | View::Volume => sizes.compact,
            View::Notification => sizes.notification,
            View::Expanded => sizes.expanded,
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
        if !self.size.settled() || !self.fade.settled() || self.grab.is_some() {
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
        let target = self.view_size(view);
        let dt = ctx.input(|i| i.stable_dt);
        let seconds = animation::seconds(self.config.behavior.animation);
        self.size.target = Vec2::from(target) * self.config.size.scale;
        self.size.step(dt, seconds);
        self.fade.step(view, dt, seconds);
        self.drag(ui, island);
        self.update_window(&ctx, target);

        let island = placement::island_rect(ui.max_rect(), self.size.value, &self.config.position);
        let radius = (self.config.size.corner_radius * self.config.size.scale)
            .min(island.height() / 2.0)
            .min(127.0);
        let radius = CornerRadius::same(radius as u8);
        let opacity = 1.0 - f32::from(self.config.colors.transparency) / 100.0;
        // Сквозь прозрачный островок просвечивала бы и его тень, поэтому они бледнеют вместе.
        let mut painter = ui.painter().clone();
        painter.multiply_opacity(opacity);
        ui::shadow::rect(&painter, island, radius, SHADOW_BLUR, SHADOW_SHIFT);
        // Только заливка: этим же цветом написан текст на выбранном источнике.
        painter.rect_filled(island, radius, self.palette.background);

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
            animation: seconds,
        };
        // Содержимое сразу стоит на итоговом месте, а островок, меняя размер, его открывает или
        // закрывает.
        let window = ui.max_rect();
        let content = |view| {
            let size = Vec2::from(self.view_size(view)) * self.config.size.scale;
            placement::island_rect(window, size, &self.config.position)
        };
        let opacity = self.fade.current_opacity();
        let action = ui::show(ui, &frame, view, content(view), island, opacity);
        if let Some((previous, opacity)) = self.fade.previous() {
            // Нажатия по гаснущему содержимому не считаются.
            ui::show(ui, &frame, previous, content(previous), island, opacity);
        }
        if let Some(action) = action {
            self.handle(action);
        }

        self.show_size_window(&ctx);
        self.show_animation_window(&ctx);
        self.show_color_window(&ctx);
        self.show_account_window(&ctx);
        ctx.request_repaint_after(self.next_repaint(now));
    }
}

fn show_island(ctx: &Context, tray: &Tray, platform: &Platform, visible: bool) {
    tray.set_island_visible(visible);
    ctx.send_viewport_cmd(ViewportCommand::Visible(visible));
    // Скрытый островок громкость не покажет, пусть это делает система.
    if platform
        .commands
        .send(Command::CatchVolumeKeys(visible))
        .is_err()
    {
        tracing::error!("платформа не принимает команды");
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
