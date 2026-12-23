//! Громкость через Core Audio: общая здесь, отдельных источников в [`super::mixer`].
//!
//! Windows зовет обработчики из своих потоков, и трогать из них звук нельзя: можно поймать
//! взаимную блокировку. Поэтому они только кладут [`Message`] в очередь, а громкость читает и
//! меняет один поток.

use std::collections::HashMap;
use std::iter;
use std::ptr;
use std::sync::mpsc::{Receiver, Sender};

use island_core::{Event, SourceId, Volume};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, EDataFlow, ERole, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eMultimedia, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::{PCWSTR, Result, implement_decl};

use super::mixer::Mixer;
use super::{indicator, loopback, media};
use crate::Emitter;

/// На сколько процентов меняет громкость одно нажатие клавиши, столько же и у самой Windows.
const KEY_STEP: i32 = 2;

#[derive(Debug)]
pub(super) enum Message {
    /// Пользователь двигает общий ползунок. Уровень от 0.0 до 1.0.
    Set(f32),
    /// Клавиша громкости: 1 громче, -1 тише.
    Step(i32),
    /// Клавиша "без звука".
    ToggleMute,
    /// Windows хотела показать громкость сама, ее индикатор спрятан.
    IndicatorHidden,
    /// Пользователь двигает ползунок источника.
    SetSource(SourceId, f32),
    /// Чей звук нужен визуализатору. `None`, если он не нужен.
    Listen(Option<SourceId>),
    /// Новый список источников и их AppUserModelId.
    Sources(Vec<(SourceId, String)>),
    /// Громкость поменялась: из-за нас, клавиш или другой программы.
    Changed,
    /// Какое-то приложение начало или перестало выводить звук.
    SessionsChanged,
    /// Звук теперь идет через другое устройство, или набор устройств поменялся.
    DeviceChanged,
}

pub(super) fn run(
    emitter: &Emitter,
    outbox: Sender<Message>,
    inbox: &Receiver<Message>,
    media: &Sender<media::Message>,
    loopback: &Sender<loopback::Message>,
) -> Result<()> {
    let device_listener: IMMNotificationClient = DeviceListener(outbox.clone()).into();
    // SAFETY: COM инициализирован в этом потоке, обработчик живет до конца функции.
    let devices: IMMDeviceEnumerator = unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        devices.RegisterEndpointNotificationCallback(&device_listener)?;
        devices
    };

    let mut output = open(&devices, &outbox);
    let mut mixer = Mixer::new(outbox.clone());
    mixer.reload(&devices);
    let mut reported = Vec::new();
    let mut show = false;
    let mut listen_to: Option<SourceId> = None;
    let mut target = None;
    loop {
        match output.as_ref().map(Output::read) {
            Some(Ok(volume)) => {
                if !emitter.emit(Event::Volume(volume)) {
                    break;
                }
                if show {
                    emitter.emit(Event::VolumeKey);
                }
            }
            Some(Err(error)) => {
                tracing::warn!(%error, "громкость не прочитана");
                output = None;
            }
            None => {}
        }
        let volumes = mixer.read();
        if volumes != reported {
            // Ошибка значит, что медиа не работает, показывать громкость негде.
            let _ = media.send(media::Message::Volumes(volumes.clone()));
            reported = volumes;
        }

        // Источник начал играть или сменил процесс.
        let new_target = listen_to.as_ref().map(|id| match mixer.process_id(id) {
            Some(process) => loopback::Target::Process(process),
            None => loopback::Target::Device,
        });
        if new_target != target {
            target = new_target;
            // Ошибка значит, что визуализатор не работает, остальному это не мешает.
            let _ = loopback.send(loopback::Message::Listen(target));
        }

        // Канал не закроется: один отправитель хранится в `device_listener`.
        let Ok(first) = inbox.recv() else { break };
        // Пока ползунок тянут, команды идут пачкой. Важна только последняя.
        let mut level = None;
        let mut steps = 0;
        let mut toggle_mute = false;
        let mut source_levels = HashMap::new();
        let mut device_changed = false;
        let mut sessions_changed = false;
        show = false;
        for message in iter::once(first).chain(inbox.try_iter()) {
            tracing::debug!(?message, "громкость");
            show |= matches!(
                message,
                Message::Step(_) | Message::ToggleMute | Message::IndicatorHidden
            );
            match message {
                Message::Set(value) => level = Some(value),
                Message::Step(step) => steps += step,
                Message::ToggleMute => toggle_mute = !toggle_mute,
                Message::SetSource(id, value) => {
                    source_levels.insert(id, value);
                }
                Message::Listen(id) => listen_to = id,
                Message::Sources(sources) => {
                    mixer.set_sources(sources);
                    // Источник мог закрыться и открыться снова, тогда медиа ждет ответа.
                    reported.clear();
                }
                Message::Changed | Message::IndicatorHidden => {}
                Message::SessionsChanged => sessions_changed = true,
                Message::DeviceChanged => device_changed = true,
            }
        }
        if device_changed {
            let _ = loopback.send(loopback::Message::DeviceChanged);
        }
        if device_changed || output.is_none() {
            output = open(&devices, &outbox);
        }
        if device_changed || sessions_changed {
            mixer.reload(&devices);
        }
        for (id, level) in &source_levels {
            mixer.set(id, *level);
        }
        if let Some(output) = &output
            && let Err(error) = output.change(level, steps, toggle_mute)
        {
            tracing::warn!(level, steps, toggle_mute, %error, "громкость не изменена");
        }
    }

    // SAFETY: `devices` и обработчик еще живы.
    unsafe { devices.UnregisterEndpointNotificationCallback(&device_listener) }
}

/// `None`, если выводить звук некуда. Когда устройство появится, придет
/// [`Message::DeviceChanged`].
fn open(devices: &IMMDeviceEnumerator, outbox: &Sender<Message>) -> Option<Output> {
    Output::new(devices, outbox.clone())
        .inspect_err(|error| tracing::warn!(%error, "устройство вывода недоступно"))
        .ok()
}

/// Уровень после `steps` нажатий, всегда целое число процентов.
fn stepped(level: f32, steps: i32) -> f32 {
    let percent = (level * 100.0).round() as i32 + steps * KEY_STEP;
    percent.clamp(0, 100) as f32 / 100.0
}

/// Устройство, через которое сейчас идет звук.
struct Output {
    endpoint: IAudioEndpointVolume,
    listener: IAudioEndpointVolumeCallback,
}

impl Output {
    fn new(devices: &IMMDeviceEnumerator, outbox: Sender<Message>) -> Result<Self> {
        let listener: IAudioEndpointVolumeCallback = VolumeListener(outbox).into();
        // SAFETY: COM инициализирован, обработчик отписывается в `drop`.
        let endpoint = unsafe {
            let endpoint: IAudioEndpointVolume = devices
                .GetDefaultAudioEndpoint(eRender, eMultimedia)?
                .Activate(CLSCTX_ALL, None)?;
            endpoint.RegisterControlChangeNotify(&listener)?;
            endpoint
        };
        Ok(Self { endpoint, listener })
    }

    fn read(&self) -> Result<Volume> {
        // SAFETY: интерфейс живет, пока жив `self`.
        unsafe {
            Ok(Volume {
                level: self.endpoint.GetMasterVolumeLevelScalar()?,
                muted: self.endpoint.GetMute()?.as_bool(),
            })
        }
    }

    fn change(&self, level: Option<f32>, steps: i32, toggle_mute: bool) -> Result<()> {
        if let Some(level) = level {
            self.set(level)?;
        }
        if steps != 0 {
            self.set(stepped(self.read()?.level, steps))?;
        }
        if toggle_mute {
            let muted = self.read()?.muted;
            // SAFETY: интерфейс живет, пока жив `self`, а пустой контекст события разрешен.
            unsafe { self.endpoint.SetMute(!muted, ptr::null())? };
        }
        Ok(())
    }

    fn set(&self, level: f32) -> Result<()> {
        // SAFETY: интерфейс живет, пока жив `self`, а пустой контекст события разрешен.
        unsafe {
            self.endpoint
                .SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), ptr::null())?;
            // Без этого ползунок при выключенном звуке стоял бы на нуле. Звук включаем после
            // смены уровня, чтобы не оглушить прежним.
            if level > 0.0 && self.endpoint.GetMute()?.as_bool() {
                self.endpoint.SetMute(false, ptr::null())?;
            }
        }
        Ok(())
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // Если устройство уже отключили, отписка вернет ошибку, и это нормально.
        // SAFETY: интерфейс и обработчик еще живы.
        let _ = unsafe { self.endpoint.UnregisterControlChangeNotify(&self.listener) };
    }
}

// Ошибка `send` в обработчиках значит, что поток громкости завершился, сообщать некому.

struct VolumeListener(Sender<Message>);

implement_decl! {
    impl VolumeListener as VolumeListener_Impl: [IAudioEndpointVolumeCallback]
}

impl IAudioEndpointVolumeCallback_Impl for VolumeListener_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        indicator::volume_changed();
        let _ = self.0.send(Message::Changed);
        Ok(())
    }
}

struct DeviceListener(Sender<Message>);

implement_decl! {
    impl DeviceListener as DeviceListener_Impl: [IMMNotificationClient]
}

impl IMMNotificationClient_Impl for DeviceListener_Impl {
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eMultimedia {
            let _ = self.0.send(Message::DeviceChanged);
        }
        Ok(())
    }

    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        let _ = self.0.send(Message::DeviceChanged);
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_move_the_level_by_two_percent_and_stop_at_the_limits() {
        assert_eq!(stepped(0.5, 1), 0.52);
        assert_eq!(stepped(0.5, -3), 0.44);
        assert_eq!(stepped(0.4049, 1), 0.42);
        assert_eq!(stepped(0.99, 1), 1.0);
        assert_eq!(stepped(0.01, -1), 0.0);
    }
}
