//! Понятное имя источника по его AppUserModelId.

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use windows::core::{HSTRING, Result};

pub(super) fn resolve(app_id: &str) -> String {
    match from_start_menu(app_id) {
        Ok(name) if !name.is_empty() => name,
        result => {
            tracing::debug!(app_id, ?result, "имени в меню Пуск нет");
            fallback(app_id)
        }
    }
}

/// Имя, под которым приложение стоит в меню Пуск. Годится и для обычных программ, и для
/// приложений из Microsoft Store.
fn from_start_menu(app_id: &str) -> Result<String> {
    let path = HSTRING::from(format!("shell:AppsFolder\\{app_id}"));
    // SAFETY: COM инициализирован, строку от GetDisplayName освобождаем после копирования.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&path, None)?;
        let name = item.GetDisplayName(SIGDN_NORMALDISPLAY)?;
        let text = String::from_utf16_lossy(name.as_wide());
        CoTaskMemFree(Some(name.as_ptr().cast()));
        Ok(text)
    }
}

/// `C:\Apps\Spotify.exe` и `SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify` дают `Spotify`.
fn fallback(app_id: &str) -> String {
    let name = app_id.rsplit(['\\', '/', '!']).next().unwrap_or(app_id);
    let name = match name.len().checked_sub(4) {
        Some(end) if name.is_char_boundary(end) && name[end..].eq_ignore_ascii_case(".exe") => {
            &name[..end]
        }
        _ => name,
    };
    if name.is_empty() { app_id } else { name }.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_makes_app_ids_readable() {
        for (app_id, name) in [
            ("Spotify.exe", "Spotify"),
            ("C:\\Apps\\AIMP.EXE", "AIMP"),
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "Spotify"),
            ("MSEdge", "MSEdge"),
            ("Музыка", "Музыка"),
            ("broken!", "broken!"),
        ] {
            assert_eq!(fallback(app_id), name);
        }
    }
}
