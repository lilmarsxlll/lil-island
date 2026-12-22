//! Загрузка по HTTPS средствами Windows: с ее сертификатами и настройками прокси.

use std::sync::mpsc::channel;
use std::time::Duration;

use windows::Foundation::Uri;
use windows::Storage::Streams::{DataReader, IBuffer};
use windows::Web::Http::HttpClient;
use windows::core::{Error, HSTRING, Result};

use super::media::TIMED_OUT;

const TIMEOUT: Duration = Duration::from_secs(10);

/// Ответ с кодом ошибки тоже считается ошибкой.
pub(super) fn get(url: &str) -> Result<Vec<u8>> {
    let uri = Uri::CreateUri(&HSTRING::from(url))?;
    let client = HttpClient::new()?;
    let (sender, receiver) = channel();
    client.GetBufferAsync(&uri)?.when(move |buffer| {
        // Ошибка значит, что мы уже перестали ждать.
        let _ = sender.send(buffer.and_then(|buffer| read(&buffer)));
    })?;
    receiver
        .recv_timeout(TIMEOUT)
        .unwrap_or_else(|_| Err(Error::from_hresult(TIMED_OUT)))
}

fn read(buffer: &IBuffer) -> Result<Vec<u8>> {
    let mut bytes = vec![0; buffer.Length()? as usize];
    DataReader::FromBuffer(buffer)?.ReadBytes(&mut bytes)?;
    Ok(bytes)
}
