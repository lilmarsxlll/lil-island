//! Громкость отдельных приложений, как в микшере Windows.
//!
//! Одно приложение может выводить звук несколькими сессиями и на разные устройства, поэтому
//! обходим все сессии всех включенных устройств.

use std::ptr;
use std::sync::mpsc::Sender;

use island_core::{SourceId, Volume};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Media::Audio::{
    AudioSessionDisconnectReason, AudioSessionState, AudioSessionStateActive,
    AudioSessionStateInactive, DEVICE_STATE_ACTIVE, IAudioSessionControl, IAudioSessionControl2,
    IAudioSessionEvents, IAudioSessionEvents_Impl, IAudioSessionManager2,
    IAudioSessionNotification, IAudioSessionNotification_Impl, IMMDevice, IMMDeviceEnumerator,
    ISimpleAudioVolume, eRender,
};
use windows::Win32::Storage::Packaging::Appx::GetPackageFamilyName;
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{
    BOOL, GUID, Interface as _, Owned, PCWSTR, PWSTR, Ref, Result, implement_decl,
};

use super::source_name;
use super::volume::Message;
use crate::app_match::{App, Process};

pub(super) struct Mixer {
    outbox: Sender<Message>,
    sources: Vec<(SourceId, App)>,
    outputs: Vec<Output>,
}

impl Mixer {
    pub(super) fn new(outbox: Sender<Message>) -> Self {
        Self {
            outbox,
            sources: Vec::new(),
            outputs: Vec::new(),
        }
    }

    /// Источники медиа и их AppUserModelId.
    pub(super) fn set_sources(&mut self, sources: Vec<(SourceId, String)>) {
        self.sources = sources
            .into_iter()
            .map(|(id, app_id)| {
                let target = source_name::shortcut_target(&app_id)
                    .inspect_err(|error| tracing::debug!(app_id, %error, "ярлык не найден"))
                    .ok();
                let app = App::new(&app_id, target.as_deref());
                tracing::debug!(app_id, ?app, "чей звук искать");
                (id, app)
            })
            .collect();
    }

    /// Заново находит все звуковые сессии.
    pub(super) fn reload(&mut self, devices: &IMMDeviceEnumerator) {
        self.outputs = outputs(devices, &self.outbox).unwrap_or_else(|error| {
            tracing::warn!(%error, "список устройств вывода не прочитан");
            Vec::new()
        });
    }

    /// Громкость каждого источника. `None`, если он еще не выводил звук.
    pub(super) fn read(&self) -> Vec<(SourceId, Option<Volume>)> {
        self.sources
            .iter()
            .map(|(id, app)| {
                let volume = self
                    .sessions(app)
                    .filter_map(|session| session.read().ok())
                    // Важнее та сессия, которую сейчас слышно.
                    .max_by_key(|(priority, _)| *priority)
                    .map(|(_, volume)| volume);
                (id.clone(), volume)
            })
            .collect()
    }

    /// Процесс, который выводит звук источника. `None`, если он не нашелся.
    pub(super) fn process_id(&self, id: &SourceId) -> Option<u32> {
        let (_, app) = self.sources.iter().find(|(source, _)| source == id)?;
        self.sessions(app)
            .filter_map(|session| Some((session.read().ok()?.0, session.process_id)))
            .max_by_key(|(priority, _)| *priority)
            .map(|(_, process)| process)
    }

    pub(super) fn set(&self, id: &SourceId, level: f32) {
        let Some((_, app)) = self.sources.iter().find(|(source, _)| source == id) else {
            return;
        };
        for session in self.sessions(app) {
            if let Err(error) = session.set(level) {
                tracing::warn!(id = id.0, level, %error, "громкость источника не изменена");
            }
        }
    }

    fn sessions<'a>(&'a self, app: &'a App) -> impl Iterator<Item = &'a Session> {
        self.outputs
            .iter()
            .flat_map(|output| &output.sessions)
            .filter(|session| app.owns(&session.process))
    }
}

fn outputs(devices: &IMMDeviceEnumerator, outbox: &Sender<Message>) -> Result<Vec<Output>> {
    // SAFETY: COM инициализирован в этом потоке.
    unsafe {
        let list = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let outputs = (0..list.GetCount()?)
            .filter_map(|index| {
                list.Item(index)
                    .and_then(|device| Output::new(&device, outbox))
                    .inspect_err(|error| tracing::warn!(%error, "сессии устройства не прочитаны"))
                    .ok()
            })
            .collect();
        Ok(outputs)
    }
}

/// Устройство вывода и все, кто через него играет.
struct Output {
    manager: IAudioSessionManager2,
    listener: IAudioSessionNotification,
    sessions: Vec<Session>,
}

impl Output {
    fn new(device: &IMMDevice, outbox: &Sender<Message>) -> Result<Self> {
        // SAFETY: COM инициализирован, обработчик отписывается в `drop`.
        unsafe {
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let listener: IAudioSessionNotification = NewSessionListener(outbox.clone()).into();
            // Подписка идет раньше чтения, чтобы не пропустить сессию между ними.
            manager.RegisterSessionNotification(&listener)?;
            let mut output = Self {
                manager,
                listener,
                sessions: Vec::new(),
            };
            let list = output.manager.GetSessionEnumerator()?;
            for index in 0..list.GetCount()? {
                match list
                    .GetSession(index)
                    .and_then(|control| Session::new(&control, outbox))
                {
                    Ok(session) => output.sessions.push(session),
                    // Системные звуки и процессы, которые уже закрылись.
                    Err(error) => tracing::debug!(%error, "звуковая сессия пропущена"),
                }
            }
            Ok(output)
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // Если устройство уже отключили, отписка вернет ошибку, и это нормально.
        // SAFETY: интерфейс и обработчик еще живы.
        let _ = unsafe { self.manager.UnregisterSessionNotification(&self.listener) };
    }
}

/// Звук одного процесса.
struct Session {
    control: IAudioSessionControl2,
    volume: ISimpleAudioVolume,
    listener: IAudioSessionEvents,
    process: Process,
    process_id: u32,
}

impl Session {
    fn new(control: &IAudioSessionControl, outbox: &Sender<Message>) -> Result<Self> {
        let control: IAudioSessionControl2 = control.cast()?;
        let volume = control.cast()?;
        let listener: IAudioSessionEvents = SessionListener(outbox.clone()).into();
        // SAFETY: интерфейсы живы, обработчик отписывается в `drop`.
        let (process, process_id) = unsafe {
            let process_id = control.GetProcessId()?;
            let process = process(process_id)?;
            control.RegisterAudioSessionNotification(&listener)?;
            (process, process_id)
        };
        tracing::debug!(?process, "звуковая сессия");
        Ok(Self {
            control,
            volume,
            listener,
            process,
            process_id,
        })
    }

    /// Громкость и приоритет: играющая сессия важнее молчащей, а та важнее закрытой.
    fn read(&self) -> Result<(u8, Volume)> {
        // SAFETY: интерфейсы живут, пока жив `self`.
        unsafe {
            let priority = match self.control.GetState()? {
                state if state == AudioSessionStateActive => 2,
                state if state == AudioSessionStateInactive => 1,
                // Браузер закрывает поток вскоре после паузы, но громкость у сессии остается.
                _ => 0,
            };
            let volume = Volume {
                level: self.volume.GetMasterVolume()?,
                muted: self.volume.GetMute()?.as_bool(),
            };
            Ok((priority, volume))
        }
    }

    fn set(&self, level: f32) -> Result<()> {
        // SAFETY: интерфейс живет, пока жив `self`, а пустой контекст события разрешен.
        unsafe {
            self.volume
                .SetMasterVolume(level.clamp(0.0, 1.0), ptr::null())?;
            // Как и у общей громкости, движение ползунка включает звук.
            if level > 0.0 && self.volume.GetMute()?.as_bool() {
                self.volume.SetMute(false, ptr::null())?;
            }
        }
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Если сессия уже закрылась, отписка вернет ошибку, и это нормально.
        // SAFETY: интерфейс и обработчик еще живы.
        let _ = unsafe {
            self.control
                .UnregisterAudioSessionNotification(&self.listener)
        };
    }
}

/// Программа, которой принадлежит процесс.
pub(super) fn process(id: u32) -> Result<Process> {
    // SAFETY: буферы живут дольше вызовов, длины настоящие, `Owned` закроет процесс.
    unsafe {
        let handle = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id)?);

        let mut path = [0; 1024];
        let mut length = path.len() as u32;
        QueryFullProcessImageNameW(
            *handle,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        )?;
        let path = String::from_utf16_lossy(&path[..length as usize]);

        // Имя пакета не длиннее 64 символов. Ошибка значит, что процесс не из пакета.
        let mut family = [0; 128];
        let mut length = family.len() as u32;
        let result = GetPackageFamilyName(*handle, &mut length, Some(PWSTR(family.as_mut_ptr())));
        let family = (result == ERROR_SUCCESS)
            // Длина включает завершающий ноль.
            .then(|| String::from_utf16_lossy(&family[..length.saturating_sub(1) as usize]));

        Ok(Process::new(&path, family.as_deref()))
    }
}

// Ошибка `send` в обработчиках значит, что поток громкости завершился, сообщать некому.

struct NewSessionListener(Sender<Message>);

implement_decl! {
    impl NewSessionListener as NewSessionListener_Impl: [IAudioSessionNotification]
}

impl IAudioSessionNotification_Impl for NewSessionListener_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> {
        let _ = self.0.send(Message::SessionsChanged);
        Ok(())
    }
}

struct SessionListener(Sender<Message>);

implement_decl! {
    impl SessionListener as SessionListener_Impl: [IAudioSessionEvents]
}

impl IAudioSessionEvents_Impl for SessionListener_Impl {
    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> Result<()> {
        let _ = self.0.send(Message::Changed);
        Ok(())
    }

    fn OnStateChanged(&self, _: AudioSessionState) -> Result<()> {
        let _ = self.0.send(Message::Changed);
        Ok(())
    }

    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> Result<()> {
        let _ = self.0.send(Message::SessionsChanged);
        Ok(())
    }

    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> Result<()> {
        Ok(())
    }
}
