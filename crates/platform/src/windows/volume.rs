//! Громкость через Core Audio: общая здесь, отдельных источников в [`super::mixer`].
//!
//! Windows зовет обработчики из своих потоков, и трогать из них звук нельзя: можно поймать
//! взаимную блокировку. Поэтому они только кладут [`Message`] в очередь, а громкость читает и
//! меняет один поток.
//!
//! TODO:
//! - хук `WH_KEYBOARD_LL` на `VK_VOLUME_*`: глотаем клавишу и меняем громкость сами, тогда
//!   системный индикатор не появляется. Хуку нужен поток с циклом сообщений.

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

use super::media;
use super::mixer::Mixer;
use crate::Emitter;

#[derive(Debug)]
pub(super) enum Message {
    /// Пользователь двигает общий ползунок. Уровень от 0.0 до 1.0.
    Set(f32),
    /// Пользователь двигает ползунок источника.
    SetSource(SourceId, f32),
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
    loop {
        match output.as_ref().map(Output::read) {
            Some(Ok(volume)) => {
                if !emitter.emit(Event::Volume(volume)) {
                    break;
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

        // Канал не закроется: один отправитель хранится в `device_listener`.
        let Ok(first) = inbox.recv() else { break };
        // Пока ползунок тянут, команды идут пачкой. Важна только последняя.
        let mut level = None;
        let mut source_levels = HashMap::new();
        let mut device_changed = false;
        let mut sessions_changed = false;
        for message in iter::once(first).chain(inbox.try_iter()) {
            tracing::debug!(?message, "громкость");
            match message {
                Message::Set(value) => level = Some(value),
                Message::SetSource(id, value) => {
                    source_levels.insert(id, value);
                }
                Message::Sources(sources) => {
                    mixer.set_sources(sources);
                    // Источник мог закрыться и открыться снова, тогда медиа ждет ответа.
                    reported.clear();
                }
                Message::Changed => {}
                Message::SessionsChanged => sessions_changed = true,
                Message::DeviceChanged => device_changed = true,
            }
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
        if let (Some(output), Some(level)) = (&output, level)
            && let Err(error) = output.set(level)
        {
            tracing::warn!(level, %error, "громкость не изменена");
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
