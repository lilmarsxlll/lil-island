//! Окна настроек. Каждое открывается отдельным процессом этой же программы.
//!
//! Второе окно в том же процессе egui рисовало бы тем же контекстом OpenGL, что и островок. С
//! частью драйверов Windows после этого пропадают текстуры, и оба окна становятся черными. У
//! отдельного процесса контекст свой.
//!
//! Островок пишет окну в stdin [`ToWindow`], окно отвечает в stdout [`Request`], по одному JSON в
//! строке. Островок закрылся: stdin закончился, и окно закрывается тоже.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::{env, io, thread};

use island_core::Account;
use island_core::config::Colors;
use serde::{Deserialize, Serialize};

/// Первый аргумент программы, с которым она открывает окно настроек вместо островка.
pub const ARGUMENT: &str = "settings";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Size,
    Animation,
    Color,
    Account,
}

impl Page {
    const ALL: [Self; 4] = [Self::Size, Self::Animation, Self::Color, Self::Account];

    /// Второй аргумент программы.
    fn name(self) -> &'static str {
        match self {
            Self::Size => "size",
            Self::Animation => "animation",
            Self::Color => "color",
            Self::Account => "account",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|page| page.name() == name)
    }
}

/// Все, что показывают окна настроек.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Values {
    pub colors: Colors,
    pub scale: f32,
    /// Размер свернутого островка.
    pub compact: [f32; 2],
    /// Размер окна при наведении.
    pub expanded: [f32; 2],
    pub animation: u8,
    pub account: Account,
}

impl Values {
    /// Берет новые значения, кроме тех, что меняет само окно: пока ползунок тянут, ответ островка
    /// отстает и дергал бы его назад.
    pub fn update(&mut self, page: Page, new: Self) {
        let old = std::mem::replace(self, new);
        match page {
            Page::Size => {
                self.scale = old.scale;
                self.compact = old.compact;
                self.expanded = old.expanded;
            }
            Page::Animation => self.animation = old.animation,
            Page::Color => self.colors = old.colors,
            Page::Account => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ToWindow {
    Values(Values),
    /// Окно уже открыто, а его выбрали в меню еще раз.
    Focus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Request {
    Scale(f32),
    Compact([f32; 2]),
    Expanded([f32; 2]),
    Animation(u8),
    Colors(Colors),
    /// Ползунок отпустили, значения этого окна пора сохранить.
    Save,
    SignIn,
    SignOut,
}

/// Открытые окна со стороны островка.
pub struct Windows {
    open: Vec<Window>,
    /// Окно и то, что в нем сделали.
    pub requests: Receiver<(Page, Request)>,
    outbox: Sender<(Page, Request)>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

struct Window {
    page: Page,
    process: Child,
    stdin: ChildStdin,
    /// Что окно уже знает.
    sent: Values,
}

impl Windows {
    /// `wake` вызывается, когда в окне что-то сделали или его закрыли.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (outbox, requests) = channel();
        Self {
            open: Vec::new(),
            requests,
            outbox,
            wake: Arc::new(wake),
        }
    }

    /// Открывает окно, а если оно уже открыто, выводит его вперед.
    pub fn open(&mut self, page: Page, values: &Values) -> io::Result<()> {
        self.forget_closed();
        if let Some(window) = self.open.iter_mut().find(|window| window.page == page) {
            return send(&mut window.stdin, &ToWindow::Focus);
        }
        let mut process = Command::new(env::current_exe()?)
            .args([ARGUMENT, page.name()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let (Some(mut stdin), Some(stdout)) = (process.stdin.take(), process.stdout.take()) else {
            return Err(io::Error::other("нет связи с окном"));
        };
        send(&mut stdin, &ToWindow::Values(values.clone()))?;

        let outbox = self.outbox.clone();
        let wake = self.wake.clone();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                match serde_json::from_str(&line) {
                    Ok(request) => {
                        if outbox.send((page, request)).is_err() {
                            break;
                        }
                        wake();
                    }
                    Err(error) => tracing::warn!(line, %error, "непонятный ответ окна настроек"),
                }
            }
            wake();
        });
        self.open.push(Window {
            page,
            process,
            stdin,
            sent: values.clone(),
        });
        Ok(())
    }

    /// Окон не открывали, или их уже закрыли.
    pub fn is_empty(&self) -> bool {
        self.open.is_empty()
    }

    /// Рассказывает окнам о новых значениях. Вызывать каждый кадр.
    pub fn update(&mut self, values: &Values) {
        self.forget_closed();
        for window in &mut self.open {
            if window.sent != *values {
                // Ошибка значит, что окно закрывается.
                let _ = send(&mut window.stdin, &ToWindow::Values(values.clone()));
                window.sent = values.clone();
            }
        }
    }

    fn forget_closed(&mut self) {
        self.open
            .retain_mut(|window| matches!(window.process.try_wait(), Ok(None)));
    }
}

/// Пишет одну строку.
pub fn send(output: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_string(message)?;
    line.push('\n');
    output.write_all(line.as_bytes())?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use island_core::config::Color;

    use super::*;

    fn values() -> Values {
        Values {
            colors: Colors {
                accent: Color([1, 2, 3, 4]),
                transparency: 40,
                ..Colors::default()
            },
            scale: 1.15,
            compact: [420.0, 50.0],
            expanded: [500.0, 160.0],
            animation: 7,
            account: Account::Confirming {
                code: "ab\ncd".into(),
                url: "https://example.com".into(),
            },
        }
    }

    #[test]
    fn every_page_is_found_by_its_name() {
        for page in Page::ALL {
            assert_eq!(Page::from_name(page.name()), Some(page));
        }
        assert_eq!(Page::from_name("demo"), None);
    }

    #[test]
    fn a_message_is_one_line_and_survives_the_trip() {
        let message = ToWindow::Values(values());
        let mut bytes = Vec::new();
        send(&mut bytes, &message).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert_eq!(text.lines().count(), 1);
        assert_eq!(serde_json::from_str::<ToWindow>(&text).unwrap(), message);
    }

    #[test]
    fn a_window_keeps_only_its_own_value() {
        let old = values();
        let new = Values {
            colors: Colors::default(),
            scale: 2.0,
            compact: [320.0, 36.0],
            expanded: [380.0, 196.0],
            animation: 30,
            account: Account::SignedIn,
        };
        for page in Page::ALL {
            let mut result = old.clone();
            result.update(page, new.clone());
            let mut expected = new.clone();
            match page {
                Page::Size => {
                    expected.scale = old.scale;
                    expected.compact = old.compact;
                    expected.expanded = old.expanded;
                }
                Page::Animation => expected.animation = old.animation,
                Page::Color => expected.colors = old.colors.clone(),
                Page::Account => {}
            }
            assert_eq!(result, expected, "{page:?}");
        }
    }
}
