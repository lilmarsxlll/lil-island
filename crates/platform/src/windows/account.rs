//! Что нужно [`crate::favorites`] от Windows: кнопка в приложении, сеть, браузер и диспетчер учетных
//! данных.

use std::error::Error;
use std::ptr;
use std::slice;

use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, PWSTR, Result, w};

use super::{http, like_button};
use crate::favorites::{Response, System, Track};
use crate::yandex::Request;

/// Под этим именем токен виден в диспетчере учетных данных.
const TOKEN: PCWSTR = w!("lil-island/yandex-music");

pub(super) struct Windows;

impl System for Windows {
    fn button(&self, track: &Track) -> Option<bool> {
        like_button::read(&track.title)
    }

    fn press_button(&self, track: &Track, liked: bool) -> Option<bool> {
        like_button::set(&track.title, liked)
    }

    fn send(&self, request: &Request) -> std::result::Result<Response, Box<dyn Error>> {
        Ok(http::send(request)?)
    }

    fn open_page(&self, url: &str) {
        // SAFETY: строки живут дольше вызова.
        let code = unsafe {
            let url = HSTRING::from(url);
            ShellExecuteW(None, w!("open"), &url, None, None, SW_SHOWNORMAL)
        };
        // Так эта функция сообщает об ошибке: удача это число больше 32.
        if code.0 as usize <= 32 {
            tracing::warn!(code = code.0 as usize, "страница входа не открылась");
        }
    }

    fn load_token(&self) -> Option<String> {
        // Ошибка чаще всего значит, что в аккаунт еще не входили.
        read(TOKEN)
            .inspect_err(|error| tracing::debug!(%error, "сохраненного входа нет"))
            .ok()
    }

    fn save_token(&self, token: &str) {
        if let Err(error) = write(TOKEN, token) {
            tracing::warn!(%error, "вход не сохранен, после перезапуска придется войти снова");
        }
    }

    fn delete_token(&self) {
        // SAFETY: имя это строка из программы.
        if let Err(error) = unsafe { CredDeleteW(TOKEN, CRED_TYPE_GENERIC, None) } {
            tracing::warn!(%error, "сохраненный вход не удален");
        }
    }
}

fn read(name: PCWSTR) -> Result<String> {
    let mut found: *mut CREDENTIALW = ptr::null_mut();
    // SAFETY: после удачного чтения Windows отдает запись, которую надо освободить через `CredFree`.
    unsafe {
        CredReadW(name, CRED_TYPE_GENERIC, None, &mut found)?;
        let record = &*found;
        let length = record.CredentialBlobSize as usize;
        let secret = if length == 0 {
            String::new()
        } else {
            let bytes = slice::from_raw_parts(record.CredentialBlob, length);
            String::from_utf8_lossy(bytes).into_owned()
        };
        CredFree(found.cast());
        Ok(secret)
    }
}

fn write(name: PCWSTR, secret: &str) -> Result<()> {
    let mut secret = secret.as_bytes().to_vec();
    let record = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.0.cast_mut()),
        CredentialBlobSize: secret.len() as u32,
        CredentialBlob: secret.as_mut_ptr(),
        // Переживает перезагрузку, но на другие компьютеры не уезжает.
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    // SAFETY: `record` и все, на что она указывает, живут дольше вызова и не меняются в нем.
    unsafe { CredWriteW(&record, 0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_survives_a_round_trip_and_can_be_deleted() {
        let name = w!("lil-island/test");
        write(name, "токен-1").unwrap();
        write(name, "токен-2").unwrap();
        assert_eq!(read(name).unwrap(), "токен-2");
        // SAFETY: имя это строка из программы.
        unsafe { CredDeleteW(name, CRED_TYPE_GENERIC, None) }.unwrap();
        assert!(read(name).is_err());
    }
}
