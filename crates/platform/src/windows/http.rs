//! Запросы по HTTPS средствами Windows: с ее сертификатами и настройками прокси.

use std::sync::mpsc::channel;
use std::time::Duration;

use windows::Foundation::Uri;
use windows::Storage::Streams::{DataReader, IBuffer, UnicodeEncoding};
use windows::Web::Http::Filters::{
    HttpBaseProtocolFilter, HttpCacheReadBehavior, HttpCacheWriteBehavior,
};
use windows::Web::Http::{HttpClient, HttpMethod, HttpRequestMessage, HttpStringContent};
use windows::core::{Error, HSTRING, Result};

use super::media::TIMED_OUT;
use crate::favorites::Response;
use crate::yandex::Request;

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

/// Возвращает и ответы с кодом ошибки: в них бывает объяснение.
pub(super) fn send(request: &Request) -> Result<Response> {
    let filter = HttpBaseProtocolFilter::new()?;
    // Иначе на просроченный токен Windows показала бы свое окно с паролем.
    filter.SetAllowUI(false)?;
    // Список лайков нужен свежий, а ответам с токеном на диске не место.
    let cache = filter.CacheControl()?;
    cache.SetReadBehavior(HttpCacheReadBehavior::NoCache)?;
    cache.SetWriteBehavior(HttpCacheWriteBehavior::NoCache)?;
    let client = HttpClient::Create(&filter)?;

    let uri = Uri::CreateUri(&HSTRING::from(&request.url))?;
    let method = if request.form.is_some() {
        HttpMethod::Post()?
    } else {
        HttpMethod::Get()?
    };
    let message = HttpRequestMessage::Create(&method, &uri)?;
    if let Some(token) = &request.token {
        let value = HSTRING::from(format!("OAuth {token}"));
        message
            .Headers()?
            .TryAppendWithoutValidation(&HSTRING::from("Authorization"), &value)?;
    }
    if let Some(form) = &request.form {
        message.SetContent(
            &HttpStringContent::CreateFromStringWithEncodingAndMediaType(
                &HSTRING::from(form),
                UnicodeEncoding::Utf8,
                &HSTRING::from("application/x-www-form-urlencoded"),
            )?,
        )?;
    }

    // По умолчанию операция завершается, когда ответ уже прочитан целиком.
    let (sender, receiver) = channel();
    client.SendRequestAsync(&message)?.when(move |response| {
        let _ = sender.send(response);
    })?;
    let timed_out = |_| Error::from_hresult(TIMED_OUT);
    let response = receiver.recv_timeout(TIMEOUT).map_err(timed_out)??;
    let (sender, receiver) = channel();
    response
        .Content()?
        .ReadAsBufferAsync()?
        .when(move |buffer| {
            let _ = sender.send(buffer.and_then(|buffer| read(&buffer)));
        })?;
    Ok(Response {
        status: response.StatusCode()?.0 as u16,
        body: receiver.recv_timeout(TIMEOUT).map_err(timed_out)??,
    })
}

fn read(buffer: &IBuffer) -> Result<Vec<u8>> {
    let mut bytes = vec![0; buffer.Length()? as usize];
    DataReader::FromBuffer(buffer)?.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    use std::net::TcpListener;
    use std::thread;

    use windows::core::init_mta;

    use super::*;

    /// Отвечает на один запрос и возвращает его строку, заголовки и тело.
    fn exchange(
        response: &'static str,
        form: Option<&str>,
        token: Option<&str>,
    ) -> (String, Response) {
        init_mta().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let request = Request {
            url: format!("http://{}/path", listener.local_addr().unwrap()),
            form: form.map(str::to_owned),
            token: token.map(str::to_owned),
        };
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut text = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let lower = line.to_lowercase();
                if let Some(value) = lower.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                text += &line;
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            stream.write_all(response.as_bytes()).unwrap();
            text + &String::from_utf8(body).unwrap()
        });
        let response = send(&request).unwrap();
        (server.join().unwrap(), response)
    }

    #[test]
    fn form_is_posted_and_an_error_answer_is_readable() {
        let (request, response) = exchange(
            "HTTP/1.1 400 Bad Request\r\nContent-Length: 5\r\nConnection: close\r\n\r\nerror",
            Some("a=1&b=%D0%94"),
            None,
        );
        assert!(request.starts_with("POST /path "), "{request}");
        assert!(request.ends_with("a=1&b=%D0%94"), "{request}");
        let request = request.to_lowercase();
        assert!(
            request.contains("application/x-www-form-urlencoded"),
            "{request}"
        );
        assert_eq!(response.status, 400);
        assert_eq!(response.body, b"error");
    }

    #[test]
    fn token_is_sent_and_a_refusal_is_not_an_error() {
        let (request, response) = exchange(
            "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            None,
            Some("secret"),
        );
        assert!(request.starts_with("GET /path "), "{request}");
        assert!(request.contains("OAuth secret"), "{request}");
        assert_eq!(response.status, 401);
    }
}
