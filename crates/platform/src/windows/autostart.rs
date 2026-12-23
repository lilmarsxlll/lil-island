//! Запуск вместе с Windows: запись в разделе `Run` текущего пользователя, права администратора ей
//! не нужны.

use std::env;
use std::ffi::c_void;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_ROUTINE_FLAGS, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
/// Здесь Windows помнит, что автозапуск выключили в диспетчере задач. Запись в `Run` при этом
/// остается на месте.
const APPROVED: PCWSTR =
    w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const NAME: PCWSTR = w!("lil-island");

pub(crate) fn enabled() -> bool {
    let blocked = read(APPROVED, RRF_RT_REG_BINARY)
        // У выключенных программ первый байт нечетный.
        .is_some_and(|state| state.first().is_some_and(|byte| byte % 2 == 1));
    !blocked && read(RUN, RRF_RT_REG_SZ).is_some()
}

pub(crate) fn set(on: bool) -> Result<()> {
    // Иначе после включения из меню запрет диспетчера задач остался бы в силе.
    delete(APPROVED)?;
    if !on {
        return delete(RUN);
    }
    let command = command()?;
    // Вместе с завершающим нулем.
    let size = (command.len() + 1) * size_of::<u16>();
    // SAFETY: строка живет дольше вызова, а `HSTRING` всегда заканчивается нулем.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            REG_SZ.0,
            Some(command.as_ptr().cast::<c_void>()),
            size as u32,
        )
        .ok()
    }
}

/// Файл программы могли перенести в другую папку. Записывает новое место, если автозапуск включен.
pub(super) fn refresh() -> Result<()> {
    if enabled() { set(true) } else { Ok(()) }
}

/// В кавычках: в пути бывают пробелы.
fn command() -> Result<HSTRING> {
    let path = env::current_exe()?;
    Ok(HSTRING::from(format!("\"{}\"", path.display())))
}

/// `None`, если записи нет.
fn read(key: PCWSTR, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    // Путь в Windows бывает длиной до 32767 знаков.
    let mut value = vec![0; 1 << 16];
    let mut size = value.len() as u32;
    // SAFETY: буфер живет дольше вызова, размер настоящий.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            NAME,
            kind,
            None,
            Some(value.as_mut_ptr().cast::<c_void>()),
            Some(&mut size),
        )
    };
    if let Err(error) = found(result) {
        tracing::warn!(%error, "автозапуск не прочитан");
    }
    value.truncate(size as usize);
    result.is_ok().then_some(value)
}

fn delete(key: PCWSTR) -> Result<()> {
    // SAFETY: строки живут всю программу.
    found(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, NAME) })
}

/// Если записи нет, это не ошибка.
fn found(result: WIN32_ERROR) -> Result<()> {
    if result == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        result.ok()
    }
}
