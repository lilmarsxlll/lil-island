//! Анимации островка: плавное изменение размера и плавная смена содержимого.

use eframe::egui::Vec2;
use island_core::View;

/// Сколько секунд занимает анимация размера при плавности 1. При 20 выходит полсекунды.
const SECONDS_PER_STEP: f32 = 0.025;
/// Какую долю этого времени меняется содержимое. Меньше единицы, чтобы новое появилось раньше,
/// чем островок остановится: конец у движения очень медленный.
const FADE_SHARE: f32 = 0.6;
/// То же самое для ползунка громкости под мышью: он маленький и должен отвечать быстрее островка.
const FOCUS_SHARE: f32 = 0.6;
/// То же самое для таймлайна после перемотки и смены трека.
const PROGRESS_SHARE: f32 = 1.0;
/// После простоя egui может сообщить большой шаг, и анимация пропустила бы начало.
const MAX_STEP: f32 = 0.1;

/// Длительность анимации размера в секундах. `smoothness` это число из настроек, 0 без анимаций.
pub fn seconds(smoothness: u8) -> f32 {
    f32::from(smoothness) * SECONDS_PER_STEP
}

/// Размер, который едет к цели без рывков и перелета. Если цель сменить на ходу, скорость
/// сохраняется.
#[derive(Clone)]
pub struct Glide {
    pub value: Vec2,
    pub target: Vec2,
    velocity: Vec2,
}

impl Glide {
    pub fn new(value: Vec2) -> Self {
        Self {
            value,
            target: value,
            velocity: Vec2::ZERO,
        }
    }

    pub fn settled(&self) -> bool {
        self.value == self.target
    }

    /// Пружина с критическим затуханием. Формула точная, поэтому от FPS движение не зависит.
    pub fn step(&mut self, dt: f32, seconds: f32) {
        if self.settled() {
            return;
        }
        if seconds > 0.0 {
            // За `seconds` остается 1% пути.
            let speed = 6.64 / seconds;
            let dt = dt.min(MAX_STEP);
            let left = self.value - self.target;
            let push = self.velocity + left * speed;
            let decay = (-speed * dt).exp();
            self.value = self.target + (left + push * dt) * decay;
            self.velocity = (self.velocity - push * speed * dt) * decay;
            if (self.value - self.target).length() >= 0.3 || self.velocity.length() >= 5.0 {
                return;
            }
        }
        self.value = self.target;
        self.velocity = Vec2::ZERO;
    }
}

/// Толщина двух ползунков громкости в процентах от обычной: тот, что под мышью, растет, а
/// соседний уменьшается.
#[derive(Clone)]
pub struct Focus(Glide);

impl Focus {
    const NORMAL: f32 = 100.0;
    const GROWN: f32 = 200.0;
    const SHRUNK: f32 = 60.0;

    pub fn new() -> Self {
        Self(Glide::new(Vec2::splat(Self::NORMAL)))
    }

    /// `active` это номер ползунка под мышью, `seconds` это длительность анимации размера.
    pub fn step(&mut self, active: Option<usize>, dt: f32, seconds: f32) {
        self.0.target = match active {
            None => Vec2::splat(Self::NORMAL),
            Some(0) => Vec2::new(Self::GROWN, Self::SHRUNK),
            Some(_) => Vec2::new(Self::SHRUNK, Self::GROWN),
        };
        self.0.step(dt, seconds * FOCUS_SHARE);
    }

    pub fn settled(&self) -> bool {
        self.0.settled()
    }

    /// Во сколько раз каждый ползунок толще обычного.
    pub fn scales(&self) -> [f32; 2] {
        (self.0.value / Self::NORMAL).into()
    }
}

/// Доля проигранного на таймлайне. После перемотки и смены трека едет к новому месту, а не прыгает.
#[derive(Clone)]
pub struct Progress {
    target: f32,
    /// Насколько показанное отстает от настоящего, в тысячных долях полосы. Нужна только ось X.
    gap: Glide,
}

impl Progress {
    const UNIT: f32 = 1000.0;

    pub fn new(value: f32) -> Self {
        Self {
            target: value,
            gap: Glide::new(Vec2::ZERO),
        }
    }

    /// `seconds` это длительность анимации размера. Возвращает долю, которую надо показать.
    pub fn step(&mut self, target: f32, dt: f32, seconds: f32) -> f32 {
        self.gap.value.x += (self.target - target) * Self::UNIT;
        self.target = target;
        self.gap.step(dt, seconds * PROGRESS_SHARE);
        (target + self.gap.value.x / Self::UNIT).clamp(0.0, 1.0)
    }

    pub fn settled(&self) -> bool {
        self.gap.settled()
    }
}

/// Смена содержимого: старое гаснет, потом проявляется новое. Вместе они не видны, иначе тексты
/// накладывались бы друг на друга.
pub struct Fade {
    previous: View,
    current: View,
    /// От 0.0 до 1.0, посередине не видно ничего.
    progress: f32,
}

impl Fade {
    pub fn new(view: View) -> Self {
        Self {
            previous: view,
            current: view,
            progress: 1.0,
        }
    }

    pub fn settled(&self) -> bool {
        self.progress >= 1.0
    }

    /// `seconds` это длительность анимации размера.
    pub fn step(&mut self, view: View, dt: f32, seconds: f32) {
        if view != self.current {
            // Гаснуть должно то, что видно сейчас, и с той яркости, которая у него сейчас.
            if self.progress >= 0.5 || view == self.previous {
                self.previous = self.current;
                self.progress = 1.0 - self.progress;
            }
            self.current = view;
        }
        let duration = seconds * FADE_SHARE;
        if duration > 0.0 {
            self.progress = (self.progress + dt.min(MAX_STEP) / duration).min(1.0);
        } else {
            self.progress = 1.0;
        }
    }

    /// Непрозрачность нового содержимого.
    pub fn current_opacity(&self) -> f32 {
        (self.progress * 2.0 - 1.0).clamp(0.0, 1.0)
    }

    /// Старое содержимое и его непрозрачность, пока оно не погасло.
    pub fn previous(&self) -> Option<(View, f32)> {
        let opacity = 1.0 - self.progress * 2.0;
        (opacity > 0.0).then_some((self.previous, opacity))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Vec2 = Vec2::new(380.0, 196.0);
    const END: Vec2 = Vec2::new(280.0, 36.0);

    fn collapse(fps: f32, time: f32, smoothness: u8) -> Glide {
        let mut glide = Glide::new(START);
        glide.target = END;
        for _ in 0..(time * fps).round() as usize {
            glide.step(1.0 / fps, seconds(smoothness));
            assert!(glide.value.x >= END.x && glide.value.y >= END.y, "перелет");
        }
        glide
    }

    #[test]
    fn size_reaches_the_target_without_overshoot() {
        assert!(!collapse(60.0, 0.3, 20).settled());
        assert!(collapse(60.0, 0.8, 20).settled());
        // Чем больше число в настройках, тем дольше.
        assert!(!collapse(60.0, 0.8, 50).settled());
        assert!(collapse(60.0, 2.0, 50).settled());
    }

    #[test]
    fn motion_does_not_depend_on_fps() {
        let slow = collapse(30.0, 0.2, 20).value;
        let fast = collapse(240.0, 0.2, 20).value;
        assert!((slow - fast).length() < 0.1, "{slow:?} {fast:?}");
    }

    #[test]
    fn zero_smoothness_means_no_animation() {
        assert!(collapse(60.0, 1.0 / 60.0, 0).settled());
        let mut fade = Fade::new(View::Clock);
        fade.step(View::Media, 0.0, seconds(0));
        assert!(fade.settled() && fade.previous().is_none());
    }

    #[test]
    fn slider_under_the_cursor_grows_and_the_other_one_shrinks() {
        let mut focus = Focus::new();
        let mut run = |active, time: f32, smoothness| {
            for _ in 0..(time * 60.0).round() as usize {
                focus.step(active, 1.0 / 60.0, seconds(smoothness));
            }
            (focus.scales(), focus.settled())
        };
        let ([first, second], settled) = run(Some(0), 0.1, 20);
        assert!(first > 1.0 && first < 2.0 && second < 1.0 && second > 0.6);
        assert!(!settled);
        assert_eq!(run(Some(0), 1.0, 20), ([2.0, 0.6], true));
        // Плавность из настроек: 50 медленнее, 0 сразу.
        assert!(!run(Some(1), 0.5, 50).1);
        assert_eq!(run(Some(1), 1.0 / 60.0, 0), ([0.6, 2.0], true));
        assert_eq!(run(None, 1.0 / 60.0, 0), ([1.0, 1.0], true));
    }

    #[test]
    fn timeline_glides_after_a_jump_and_keeps_up_with_the_music() {
        let run = |progress: &mut Progress, target, frames, smoothness| {
            (0..frames)
                .map(|_| progress.step(target, 1.0 / 60.0, seconds(smoothness)))
                .collect::<Vec<_>>()
        };
        // Сменился трек.
        let mut progress = Progress::new(0.7);
        let shown = run(&mut progress, 0.0, 60, 20);
        assert!(shown[0] > 0.6 && shown[10] < 0.5, "{shown:?}");
        assert!(shown.is_sorted_by(|a, b| a >= b), "{shown:?}");
        assert_eq!((shown[59], progress.settled()), (0.0, true));
        assert_eq!(run(&mut progress, 0.5, 1, 0), [0.5]);

        // Трек просто играет: от настоящей позиции не отстаем.
        let mut progress = Progress::new(0.0);
        for frame in 0..600 {
            let target = frame as f32 / 60.0 / 180.0;
            let shown = progress.step(target, 1.0 / 60.0, seconds(20));
            assert!((shown - target).abs() < 0.002, "{shown} {target}");
        }
    }

    #[test]
    fn old_content_fades_out_before_the_new_one_appears() {
        let mut fade = Fade::new(View::Expanded);
        fade.step(View::Media, 0.0, 1.0);
        assert_eq!(fade.previous(), Some((View::Expanded, 1.0)));
        for _ in 0..100 {
            assert!(fade.previous().is_none() || fade.current_opacity() == 0.0);
            fade.step(View::Media, 0.01, 1.0);
        }
        assert!(fade.settled());
        assert_eq!(fade.current_opacity(), 1.0);
    }

    #[test]
    fn brightness_does_not_jump_when_the_cursor_returns() {
        for time in [0.1, 0.5] {
            let mut fade = Fade::new(View::Expanded);
            for _ in 0..(time * 100.0) as usize {
                fade.step(View::Media, 0.01, 1.0);
            }
            let opacity = |fade: &Fade, view| {
                let previous = fade.previous().filter(|(v, _)| *v == view);
                let current = (fade.current == view).then(|| fade.current_opacity());
                previous.map(|(_, opacity)| opacity).or(current)
            };
            let before = [View::Expanded, View::Media].map(|v| opacity(&fade, v).unwrap_or(0.0));
            fade.step(View::Expanded, 0.0, 1.0);
            let after = [View::Expanded, View::Media].map(|v| opacity(&fade, v).unwrap_or(0.0));
            for (before, after) in before.into_iter().zip(after) {
                assert!((before - after).abs() < 0.001, "{time}: {before} {after}");
            }
        }
    }
}
