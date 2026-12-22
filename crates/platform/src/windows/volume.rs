//! Громкость через Core Audio.
//!
//! TODO:
//! - `RegisterControlChangeNotify`, чтобы ловить изменения;
//! - `IMMNotificationClient`, чтобы переживать смену устройства вывода;
//! - хук `WH_KEYBOARD_LL` на `VK_VOLUME_*`: глотаем клавишу и меняем громкость сами, тогда
//!   системный индикатор не появляется. Хуку нужен поток с циклом сообщений;
//! - громкость отдельного источника через `IAudioSessionManager2` и `ISimpleAudioVolume`.

use island_core::{Event, Volume};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::Result;

use crate::Emitter;

pub(super) fn run(emitter: &Emitter) -> Result<()> {
    // SAFETY: COM инициализирован в этом потоке, интерфейсы живут до конца функции.
    let volume = unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let endpoint: IAudioEndpointVolume = devices
            .GetDefaultAudioEndpoint(eRender, eMultimedia)?
            .Activate(CLSCTX_ALL, None)?;
        Volume {
            level: endpoint.GetMasterVolumeLevelScalar()?,
            muted: endpoint.GetMute()?.as_bool(),
        }
    };
    tracing::info!(?volume, "текущая громкость");
    emitter.emit(Event::Volume(volume));
    Ok(())
}
