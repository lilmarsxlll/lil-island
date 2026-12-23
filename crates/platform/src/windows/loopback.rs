//! Звук для визуализатора: то, что уже играет, читаем обратно через WASAPI. Микрофон не нужен.
//!
//! Сначала пробуем слушать только процесс плеера, чтобы полосы не прыгали под звуки игры. Так умеет
//! Windows 10 2004 и новее. Не вышло: слушаем все, что идет на устройство вывода.

use std::mem::ManuallyDrop;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};
use std::{ptr, slice, thread};

use island_core::{BARS, Event};
use windows::Win32::Foundation::{E_FAIL, HANDLE};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync,
    IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
    IMMDeviceEnumerator, MMDeviceEnumerator, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX, eMultimedia, eRender,
};
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{BLOB, CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Threading::CreateEventW;
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{Error, HRESULT, Interface as _, Owned, Ref, Result, implement_decl};

use crate::Emitter;
use crate::spectrum::{Spectrum, TICK};

const RATE: u32 = 48_000;
const CHANNELS: u16 = 2;
/// Запас на случай, если поток проспит, в единицах по 100 нс.
const BUFFER: i64 = 200 * 10_000;
/// Через сколько пробовать снова, если звук не открылся.
const RETRY: Duration = Duration::from_secs(1);
/// Плеер играет, а от его процесса столько времени тишина: слушаем не тот процесс.
const WRONG_PROCESS: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    /// Процесс и все, кого он запустил.
    Process(u32),
    /// Весь звук устройства вывода.
    Device,
}

#[derive(Debug)]
pub(super) enum Message {
    /// `None`, пока визуализатор не нужен.
    Listen(Option<Target>),
    /// Звук теперь идет через другое устройство.
    DeviceChanged,
}

pub(super) fn run(emitter: &Emitter, inbox: &Receiver<Message>) -> Result<()> {
    let mut target = None;
    let mut capture: Option<Capture> = None;
    let mut retry_at: Option<Instant> = None;
    let mut heard_at = Instant::now();
    let mut stepped_at = Instant::now();
    let mut spectrum = Spectrum::new(RATE as f32);
    let mut sent = [0.0; BARS];
    loop {
        // Слушать нечего, и полосы уже опали: ждем, не тратя процессор.
        let mut message = if target.is_none() && sent == [0.0; BARS] {
            let message = inbox.recv().map_err(|_| TryRecvError::Disconnected);
            stepped_at = Instant::now();
            message
        } else {
            thread::sleep(TICK);
            inbox.try_recv()
        };
        loop {
            match message {
                Ok(Message::Listen(new)) => target = new,
                Ok(Message::DeviceChanged) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
            capture = None;
            retry_at = None;
            message = inbox.try_recv();
        }

        let now = Instant::now();
        if let Some(wanted) = target
            && capture.is_none()
            && retry_at.is_none_or(|at| now >= at)
        {
            match Capture::open(wanted) {
                Ok(opened) => {
                    tracing::debug!(?wanted, "визуализатор слушает");
                    capture = Some(opened);
                    heard_at = now;
                    retry_at = None;
                }
                Err(error) if wanted != Target::Device => {
                    tracing::info!(%error, "процесс плеера не слышно, слушаю весь звук");
                    target = Some(Target::Device);
                }
                Err(error) => {
                    if retry_at.is_none() {
                        tracing::warn!(%error, "визуализатор не слышит звук");
                    }
                    retry_at = Some(now + RETRY);
                }
            }
        }
        if let Some(opened) = &capture {
            match opened.read(&mut spectrum) {
                Ok(true) => heard_at = now,
                Ok(false) => {
                    if matches!(target, Some(Target::Process(_)))
                        && now.duration_since(heard_at) > WRONG_PROCESS
                    {
                        tracing::info!("от процесса плеера тишина, слушаю весь звук");
                        target = Some(Target::Device);
                        capture = None;
                    }
                }
                Err(error) => {
                    // Например, устройство отключили.
                    tracing::debug!(%error, "звук для визуализатора прервался");
                    capture = None;
                    retry_at = Some(now + RETRY);
                }
            }
        }

        let bars = spectrum.bars(now.duration_since(stepped_at));
        stepped_at = now;
        if bars != sent {
            sent = bars;
            if !emitter.emit(Event::Bars(bars)) {
                return Ok(());
            }
        }
    }
}

struct Capture {
    client: IAudioClient,
    reader: IAudioCaptureClient,
    /// Windows сигналит в него, пока жив `client`.
    _ready: Owned<HANDLE>,
}

impl Capture {
    fn open(target: Target) -> Result<Self> {
        let client = match target {
            Target::Process(id) => process_client(id)?,
            Target::Device => device_client()?,
        };
        let frame = CHANNELS * size_of::<f32>() as u16;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
            nChannels: CHANNELS,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * u32::from(frame),
            nBlockAlign: frame,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        // SAFETY: COM инициализирован, формат живет дольше вызова, событие живет вместе с `client`.
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK
                    // Звук одного процесса без события может не прийти.
                    | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    // Частоту и число каналов Windows приведет к нашим.
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                BUFFER,
                0,
                &format,
                None,
            )?;
            let ready = Owned::new(CreateEventW(None, false, false, None)?);
            client.SetEventHandle(*ready)?;
            let reader = client.GetService()?;
            client.Start()?;
            Ok(Self {
                client,
                reader,
                _ready: ready,
            })
        }
    }

    /// Забирает все, что накопилось. Возвращает `false`, если там пусто или тишина.
    fn read(&self, spectrum: &mut Spectrum) -> Result<bool> {
        let mut heard = false;
        loop {
            let mut data = ptr::null_mut();
            let mut frames = 0;
            let mut flags = 0;
            // SAFETY: до `ReleaseBuffer` в буфере лежит `frames` кадров нашего формата.
            unsafe {
                self.reader
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if frames == 0 {
                    return Ok(heard);
                }
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    (0..frames).for_each(|_| spectrum.push(0.0));
                } else {
                    let length = frames as usize * usize::from(CHANNELS);
                    let samples = slice::from_raw_parts(data.cast::<f32>(), length);
                    for frame in samples.chunks_exact(usize::from(CHANNELS)) {
                        heard |= frame.iter().any(|sample| *sample != 0.0);
                        spectrum.push(frame.iter().sum::<f32>() / f32::from(CHANNELS));
                    }
                }
                self.reader.ReleaseBuffer(frames)?;
            }
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // Если устройство уже отключили, вернется ошибка, и это нормально.
        // SAFETY: интерфейс еще жив.
        let _ = unsafe { self.client.Stop() };
    }
}

fn device_client() -> Result<IAudioClient> {
    // SAFETY: COM инициализирован в этом потоке.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        devices
            .GetDefaultAudioEndpoint(eRender, eMultimedia)?
            .Activate(CLSCTX_ALL, None)
    }
}

fn process_client(id: u32) -> Result<IAudioClient> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: id,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let blob = BLOB {
        cbSize: size_of_val(&params) as u32,
        pBlobData: (&raw mut params).cast(),
    };
    // Память внутри наша, освобождать ее Windows не должна.
    let variant = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                Anonymous: PROPVARIANT_0_0_0 { blob },
                ..Default::default()
            }),
        },
    });
    let (done, wait) = channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Activated(done).into();
    let mut result = HRESULT(0);
    let mut client = None;
    // SAFETY: `params` и `variant` живут до конца функции, а она дожидается ответа.
    unsafe {
        let operation = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*variant),
            &handler,
        )?;
        // Дальше обработчик держит только Windows: если она его бросит, ожидание закончится.
        drop(handler);
        wait.recv().map_err(|_| Error::from_hresult(E_FAIL))?;
        operation.GetActivateResult(&mut result, &mut client)?;
    }
    result.ok()?;
    client.ok_or_else(|| Error::from_hresult(E_FAIL))?.cast()
}

struct Activated(Sender<()>);

implement_decl! {
    impl Activated as Activated_Impl: [IActivateAudioInterfaceCompletionHandler]
}

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        // Ошибка значит, что ответа уже не ждут.
        let _ = self.0.send(());
        Ok(())
    }
}
