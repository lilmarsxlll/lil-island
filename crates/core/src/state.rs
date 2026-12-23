//! Состояние островка: что показывать прямо сейчас.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::config::Behavior;
use crate::model::{
    Account, BARS, Bars, Event, MediaSession, MediaSnapshot, Notification, PlaybackStatus,
    SourceId, Volume,
};

/// Что показывает островок. Порядок приоритета описан в [`IslandState::view`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Clock,
    Media,
    Volume,
    Notification,
    Expanded,
}

#[derive(Debug)]
pub struct IslandState {
    media: MediaSnapshot,
    /// Источник, выбранный пользователем вручную.
    pinned: Option<SourceId>,
    volume: Option<Volume>,
    bars: Bars,
    volume_until: Option<Instant>,
    /// Первое уведомление в очереди показывается сейчас.
    notifications: VecDeque<Notification>,
    notification_until: Option<Instant>,
    /// Последнее показанное. Нужно, пока островок плавно его убирает.
    last_notification: Option<Notification>,
    hovered: bool,
    account: Account,
    volume_for: Duration,
    notification_for: Duration,
}

impl IslandState {
    pub fn new(behavior: &Behavior) -> Self {
        Self {
            media: MediaSnapshot::default(),
            pinned: None,
            volume: None,
            bars: [0.0; BARS],
            volume_until: None,
            notifications: VecDeque::new(),
            notification_until: None,
            last_notification: None,
            hovered: false,
            account: Account::default(),
            volume_for: Duration::from_millis(behavior.volume_ms),
            notification_for: Duration::from_millis(behavior.notification_ms),
        }
    }

    pub fn apply(&mut self, event: Event, now: Instant) {
        match event {
            Event::Media(snapshot) => self.media = snapshot,
            Event::Volume(volume) => {
                // Первое значение приходит при старте, это не действие пользователя.
                let changed = self.volume.is_some_and(|old| old != volume);
                self.volume = Some(volume);
                if changed {
                    self.show_volume(now);
                }
            }
            Event::VolumeKey => self.show_volume(now),
            Event::Bars(bars) => self.bars = bars,
            Event::Account(account) => self.account = account,
            Event::Notification(notification) => {
                self.notifications.push_back(notification);
                if self.notification_until.is_none() {
                    self.notification_until = Some(now + self.notification_for);
                }
            }
        }
    }

    fn show_volume(&mut self, now: Instant) {
        // В раскрытом островке ползунок и так виден.
        if !self.hovered {
            self.volume_until = Some(now + self.volume_for);
        }
    }

    /// Убирает то, чье время вышло. Вызывать перед каждым кадром.
    pub fn tick(&mut self, now: Instant) {
        if self.volume_until.is_some_and(|until| now >= until) {
            self.volume_until = None;
        }
        if self.notification_until.is_some_and(|until| now >= until) {
            self.last_notification = self.notifications.pop_front();
            self.notification_until =
                (!self.notifications.is_empty()).then(|| now + self.notification_for);
        }
    }

    /// Приоритет: наведение, громкость, уведомление, медиа, часы.
    pub fn view(&self) -> View {
        if self.hovered {
            View::Expanded
        } else if self.volume_until.is_some() {
            View::Volume
        } else if self.notification_until.is_some() {
            View::Notification
        } else if self
            .active_session()
            .is_some_and(|s| s.status != PlaybackStatus::Stopped)
        {
            View::Media
        } else {
            View::Clock
        }
    }

    /// Когда `tick` в следующий раз что-то изменит.
    pub fn next_deadline(&self) -> Option<Instant> {
        [self.volume_until, self.notification_until]
            .into_iter()
            .flatten()
            .min()
    }

    pub fn set_hovered(&mut self, hovered: bool) {
        self.hovered = hovered;
    }

    pub fn pin_source(&mut self, id: SourceId) {
        self.pinned = Some(id);
    }

    /// Выбранный вручную источник, иначе текущий по версии ОС, иначе первый в списке.
    pub fn active_session(&self) -> Option<&MediaSession> {
        let find = |id: &Option<SourceId>| {
            let id = id.as_ref()?;
            self.media.sessions.iter().find(|s| &s.id == id)
        };
        find(&self.pinned)
            .or_else(|| find(&self.media.current))
            .or_else(|| self.media.sessions.first())
    }

    pub fn sessions(&self) -> &[MediaSession] {
        &self.media.sessions
    }

    pub fn volume(&self) -> Option<Volume> {
        self.volume
    }

    pub fn bars(&self) -> &Bars {
        &self.bars
    }

    pub fn account(&self) -> &Account {
        &self.account
    }

    /// Текущее уведомление, а если они кончились, то последнее показанное.
    pub fn notification(&self) -> Option<&Notification> {
        self.notifications
            .front()
            .or(self.last_notification.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Controls;

    fn session(id: &str, now: Instant) -> MediaSession {
        MediaSession {
            id: SourceId(id.into()),
            source_name: id.into(),
            title: "Трек".into(),
            artist: "Артист".into(),
            cover: None,
            status: PlaybackStatus::Playing,
            rate: 1.0,
            position: Duration::from_secs(10),
            duration: Some(Duration::from_secs(60)),
            updated_at: now,
            controls: Controls::default(),
            favorite: None,
            volume: None,
        }
    }

    fn notification(id: u32) -> Event {
        Event::Notification(Notification {
            id,
            app_name: "Telegram".into(),
            title: "Привет".into(),
            body: String::new(),
        })
    }

    fn volume(level: f32) -> Event {
        Event::Volume(Volume {
            level,
            muted: false,
        })
    }

    fn state() -> IslandState {
        IslandState::new(&Behavior {
            volume_ms: 1000,
            notification_ms: 1000,
            ..Behavior::default()
        })
    }

    #[test]
    fn initial_volume_is_silent_but_change_is_shown_and_expires() {
        let now = Instant::now();
        let mut state = state();
        state.apply(volume(0.5), now);
        assert_eq!(state.view(), View::Clock);
        state.apply(volume(0.6), now);
        assert_eq!(state.view(), View::Volume);
        state.tick(now + Duration::from_millis(1000));
        assert_eq!(state.view(), View::Clock);
    }

    #[test]
    fn volume_key_shows_the_level_even_at_the_limit() {
        let now = Instant::now();
        let mut state = state();
        state.apply(volume(1.0), now);
        state.apply(volume(1.0), now);
        assert_eq!(state.view(), View::Clock);
        state.apply(Event::VolumeKey, now);
        assert_eq!(state.view(), View::Volume);

        state.tick(now + Duration::from_secs(1));
        state.set_hovered(true);
        state.apply(Event::VolumeKey, now + Duration::from_secs(1));
        state.set_hovered(false);
        assert_eq!(state.view(), View::Clock);
    }

    #[test]
    fn notifications_are_shown_one_after_another() {
        let now = Instant::now();
        let mut state = state();
        state.apply(notification(1), now);
        state.apply(notification(2), now);
        assert_eq!(state.notification().unwrap().id, 1);
        state.tick(now + Duration::from_secs(1));
        assert_eq!(state.notification().unwrap().id, 2);
        state.tick(now + Duration::from_secs(2));
        assert_eq!(state.view(), View::Clock);
        // Островок еще гасит его на экране.
        assert_eq!(state.notification().unwrap().id, 2);
    }

    #[test]
    fn hover_beats_everything() {
        let now = Instant::now();
        let mut state = state();
        state.apply(notification(1), now);
        state.set_hovered(true);
        assert_eq!(state.view(), View::Expanded);
    }

    #[test]
    fn pinned_source_wins_until_it_disappears() {
        let now = Instant::now();
        let mut state = state();
        let snapshot = |ids: &[&str]| {
            Event::Media(MediaSnapshot {
                sessions: ids.iter().map(|id| session(id, now)).collect(),
                current: Some(SourceId("a".into())),
            })
        };
        state.apply(snapshot(&["a", "b"]), now);
        assert_eq!(state.active_session().unwrap().id.0, "a");
        state.pin_source(SourceId("b".into()));
        assert_eq!(state.active_session().unwrap().id.0, "b");
        state.apply(snapshot(&["a"]), now);
        assert_eq!(state.active_session().unwrap().id.0, "a");
    }

    #[test]
    fn position_runs_while_playing_and_stops_at_the_end() {
        let now = Instant::now();
        let mut s = session("a", now);
        assert_eq!(
            s.position_at(now + Duration::from_secs(5)),
            Duration::from_secs(15)
        );
        assert_eq!(
            s.position_at(now + Duration::from_secs(500)),
            Duration::from_secs(60)
        );
        s.status = PlaybackStatus::Paused;
        assert_eq!(
            s.position_at(now + Duration::from_secs(5)),
            Duration::from_secs(10)
        );
    }

    #[test]
    fn stopped_source_leaves_the_clock_on_screen() {
        let now = Instant::now();
        let mut state = state();
        let mut stopped = session("a", now);
        stopped.status = PlaybackStatus::Stopped;
        state.apply(
            Event::Media(MediaSnapshot {
                sessions: vec![stopped],
                current: None,
            }),
            now,
        );
        assert_eq!(state.view(), View::Clock);
    }

    #[test]
    fn pause_and_resume_do_not_move_the_position() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut s = session("a", start);
        s.set_playback(PlaybackStatus::Paused, 1.0, at(5));
        assert_eq!(s.position_at(at(30)), Duration::from_secs(15));
        s.set_playback(PlaybackStatus::Playing, 2.0, at(30));
        assert_eq!(s.position_at(at(40)), Duration::from_secs(35));
    }

    #[test]
    fn broken_playback_rate_is_ignored() {
        let now = Instant::now();
        for rate in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let mut s = session("a", now);
            s.set_playback(PlaybackStatus::Playing, rate, now);
            assert_eq!(s.rate, 1.0);
        }
    }
}
