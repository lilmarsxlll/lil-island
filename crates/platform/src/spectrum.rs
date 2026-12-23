//! Звук в высоту полос визуализатора. Полосовые фильтры вместо преобразования Фурье: им не нужно
//! копить кусок звука, поэтому полоса прыгает сразу вместе с ударом.

use std::f32::consts::{PI, TAU};
use std::time::Duration;

use island_core::{BARS, Bars};

/// Как часто пересчитывать полосы.
pub(crate) const TICK: Duration = Duration::from_millis(16);

/// Середины крайних полос в герцах, остальные между ними на равных музыкальных интервалах.
const LOWEST: f32 = 60.0;
const HIGHEST: f32 = 10_000.0;
/// Чем больше, тем уже полосы. С этим числом соседние едва перекрываются.
const SHARPNESS: f32 = 1.4;
/// За сколько секунд полоса подскакивает и опадает.
const RISE: f32 = 0.015;
const FALL: f32 = 0.11;
/// За сколько секунд забывается прежняя громкость. Полная высота это самое громкое за это время,
/// поэтому тихая музыка прыгает так же, как громкая.
const MEMORY: f32 = 4.0;
/// Полоса намного тише самой громкой не растягивается до полной высоты: там почти ничего нет.
const QUIET_SHARE: f32 = 0.08;
/// Тише этого считаем тишиной.
const SILENCE: f32 = 0.0002;
/// Больше единицы: ровный фон становится ниже, а удары заметнее.
const CONTRAST: f32 = 1.6;
/// Звук приходит кусками, и пауза короче этой ничего не значит.
const GAP: f32 = 0.06;

pub(crate) struct Spectrum {
    bands: [Band; BARS],
    samples: u32,
    /// Сколько секунд звука не было.
    idle: f32,
}

impl Spectrum {
    /// `rate` это число отсчетов в секунду.
    pub(crate) fn new(rate: f32) -> Self {
        let step = (HIGHEST / LOWEST).powf(1.0 / (BARS - 1) as f32);
        Self {
            bands: std::array::from_fn(|i| Band::new(LOWEST * step.powi(i as i32), rate)),
            samples: 0,
            idle: 0.0,
        }
    }

    /// Один отсчет, от -1.0 до 1.0.
    pub(crate) fn push(&mut self, sample: f32) {
        // Одно испорченное число осталось бы в фильтрах навсегда.
        let sample = if sample.is_finite() { sample } else { 0.0 };
        self.samples += 1;
        for band in &mut self.bands {
            band.push(sample);
        }
    }

    /// Высота полос. `passed` это время с прошлого вызова.
    pub(crate) fn bars(&mut self, passed: Duration) -> Bars {
        let passed = passed.as_secs_f32();
        if self.samples > 0 {
            for band in &mut self.bands {
                band.loudness = (band.energy / self.samples as f32).sqrt();
                band.energy = 0.0;
            }
            self.samples = 0;
            self.idle = 0.0;
        } else {
            self.idle += passed;
            if self.idle > GAP {
                self.bands.iter_mut().for_each(|band| band.loudness = 0.0);
            }
        }
        let forget = (-passed / MEMORY).exp();
        for band in &mut self.bands {
            band.peak = band.loudness.max(band.peak * forget);
        }
        let loudest = self.bands.iter().fold(0.0, |max, band| band.peak.max(max));
        let floor = (loudest * QUIET_SHARE).max(SILENCE);
        std::array::from_fn(|i| self.bands[i].step(floor, passed))
    }
}

struct Band {
    /// Коэффициенты фильтра и его прошлые значения.
    gain: f32,
    feedback: [f32; 2],
    input: [f32; 2],
    output: [f32; 2],
    energy: f32,
    loudness: f32,
    peak: f32,
    height: f32,
}

impl Band {
    fn new(frequency: f32, rate: f32) -> Self {
        let (sin, cos) = (TAU * frequency / rate).sin_cos();
        let alpha = sin / (2.0 * SHARPNESS);
        let scale = 1.0 + alpha;
        Self {
            gain: alpha / scale,
            feedback: [-2.0 * cos / scale, (1.0 - alpha) / scale],
            input: [0.0; 2],
            output: [0.0; 2],
            energy: 0.0,
            loudness: 0.0,
            peak: 0.0,
            height: 0.0,
        }
    }

    fn push(&mut self, sample: f32) {
        let output = self.gain * (sample - self.input[1])
            - self.feedback[0] * self.output[0]
            - self.feedback[1] * self.output[1];
        self.input = [sample, self.input[0]];
        self.output = [output, self.output[0]];
        self.energy += output * output;
    }

    fn step(&mut self, floor: f32, passed: f32) -> f32 {
        let wanted = if self.loudness > SILENCE {
            (self.loudness / self.peak.max(floor)).powf(CONTRAST)
        } else {
            0.0
        };
        let time = if wanted > self.height { RISE } else { FALL };
        self.height += (wanted - self.height) * (1.0 - (-passed / time).exp());
        // Ровный ноль нужен, чтобы в тишине перестать перерисовывать окно.
        if self.height < 0.005 {
            self.height = 0.0;
        }
        self.height
    }
}

/// Бочка дважды в секунду, тарелка между ударами и мелодия. Для режима `demo` и тестов.
pub(crate) fn demo_music(time: f32) -> f32 {
    let beat = time % 0.5;
    let kick = (TAU * 55.0 * beat + 6.0 * (1.0 - (-beat * 30.0).exp())).sin() * (-beat * 9.0).exp();
    let offbeat = (time + 0.25) % 0.5;
    // Шум: дробная часть быстро растущего числа.
    let noise = (time * 12_345.678).sin() * 43_758.547;
    let hat = (noise - noise.floor() - 0.5) * (-offbeat * 25.0).exp();
    let step = (time / 0.25) as usize;
    let note = [220.0, 330.0, 440.0, 660.0, 523.25, 440.0, 880.0, 330.0][step % 8];
    let phase = (time % 0.25) * note;
    let melody =
        ((TAU * phase).sin() + 0.5 * (2.0 * TAU * phase).sin() + 0.3 * (5.0 * PI * phase).sin())
            * (-(time % 0.25) * 7.0).exp();
    0.6 * kick + 0.15 * hat + 0.15 * melody
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: usize = 48_000;

    /// Полосы каждые 16 мс, `sound` получает время в секундах.
    fn listen(spectrum: &mut Spectrum, seconds: f32, sound: impl Fn(f32) -> f32) -> Vec<Bars> {
        let chunk = RATE * TICK.as_millis() as usize / 1000;
        let ticks = (seconds / TICK.as_secs_f32()) as usize;
        (0..ticks)
            .map(|tick| {
                for i in 0..chunk {
                    spectrum.push(sound((tick * chunk + i) as f32 / RATE as f32));
                }
                spectrum.bars(TICK)
            })
            .collect()
    }

    fn tone(frequency: f32, level: f32) -> impl Fn(f32) -> f32 {
        move |time| (TAU * frequency * time).sin() * level
    }

    #[test]
    fn low_sound_moves_the_left_bars_and_high_sound_the_right_ones() {
        for (frequency, expected) in [(60.0, 0), (10_000.0, BARS - 1)] {
            let bars = listen(&mut Spectrum::new(RATE as f32), 1.0, tone(frequency, 0.5));
            let last = bars.last().unwrap();
            assert!(last[expected] > 0.9, "{last:?}");
            assert!(last[BARS - 1 - expected] < 0.1, "{last:?}");
        }
    }

    #[test]
    fn quiet_music_jumps_as_high_as_loud_music() {
        let highest = |level: f32| {
            let mut spectrum = Spectrum::new(RATE as f32);
            let bars = listen(&mut spectrum, 4.0, |time| demo_music(time) * level);
            bars.iter().skip(60).fold(0.0, |max, bars| bars[0].max(max))
        };
        assert!((highest(1.0) - highest(0.05)).abs() < 0.02);
    }

    #[test]
    fn bars_jump_on_every_beat_and_fall_between_them() {
        let bars = listen(&mut Spectrum::new(RATE as f32), 6.0, demo_music);
        for beat in 2..11 {
            let at = |time: f32| bars[(time / TICK.as_secs_f32()) as usize][0];
            let start = beat as f32 * 0.5;
            assert!(at(start + 0.07) > 0.7, "{beat}: {}", at(start + 0.07));
            assert!(at(start + 0.45) < 0.3, "{beat}: {}", at(start + 0.45));
        }
    }

    #[test]
    fn bars_fall_to_exact_zero_in_silence() {
        let mut spectrum = Spectrum::new(RATE as f32);
        listen(&mut spectrum, 1.0, demo_music);
        // Windows в тишине не присылает ничего.
        let before = spectrum.bars(TICK);
        assert!(before.iter().any(|bar| *bar > 0.0));
        let after = (0..100).map(|_| spectrum.bars(TICK)).last();
        assert_eq!(after, Some([0.0; BARS]));
    }

    #[test]
    fn broken_samples_do_not_break_the_bars() {
        let mut spectrum = Spectrum::new(RATE as f32);
        spectrum.push(f32::NAN);
        spectrum.push(f32::INFINITY);
        let bars = listen(&mut spectrum, 1.0, demo_music);
        assert!(bars.iter().flatten().all(|bar| (0.0..=1.0).contains(bar)));
        assert!(bars.last().unwrap().iter().any(|bar| *bar > 0.0));
    }
}
