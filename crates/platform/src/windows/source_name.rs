//! Понятное имя источника по его AppUserModelId.

use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use windows::core::{HSTRING, PWSTR, Result};

use crate::app_match;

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
    // SAFETY: COM инициализирован, строка принадлежит нам.
    unsafe {
        Ok(take(
            shell_item(app_id)?.GetDisplayName(SIGDN_NORMALDISPLAY)?,
        ))
    }
}

/// Программа, на которую указывает ярлык приложения в меню Пуск.
pub(super) fn shortcut_target(app_id: &str) -> Result<String> {
    // SAFETY: COM инициализирован, строка принадлежит нам.
    unsafe {
        Ok(take(
            shell_item(app_id)?.GetString(&PKEY_Link_TargetParsingPath)?,
        ))
    }
}

fn shell_item(app_id: &str) -> Result<IShellItem2> {
    let path = HSTRING::from(format!("shell:AppsFolder\\{app_id}"));
    // SAFETY: COM инициализирован.
    unsafe { SHCreateItemFromParsingName(&path, None) }
}

/// Копирует строку и освобождает исходную.
///
/// # Safety
///
/// Строку должна была выделить Windows через `CoTaskMemAlloc`.
unsafe fn take(text: PWSTR) -> String {
    // SAFETY: условие выше.
    unsafe {
        let copy = String::from_utf16_lossy(text.as_wide());
        CoTaskMemFree(Some(text.as_ptr().cast()));
        copy
    }
}

/// `C:\Apps\Spotify.exe` и `SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify` дают `Spotify`.
fn fallback(app_id: &str) -> String {
    let name = app_id.rsplit('!').next().unwrap_or(app_id);
    let name = app_match::stem(name);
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
