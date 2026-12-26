# Разработка

Требования, статус и подводные камни: [spec.md](spec.md).

## Запуск

Нужен Rust через [rustup](https://rustup.rs), версию он возьмет из `rust-toolchain.toml` сам.

```sh
git clone git@github.com:lilmarsxlll/lil-island.git
cd lil-island
cargo run demo
```

Режим `demo` показывает выдуманный плеер и уведомления, работает на Linux и Windows. На Windows команда `cargo run` без аргумента берет настоящие данные системы.

На Linux виджет не двигает себя к краю экрана и не переносится мышью: список мониторов пока читается только в Windows, а Wayland вообще не дает окнам выбирать место. Если тайловый менеджер растянет окно, сделай плавающим окно с классом `lil-island`.

## Команды

| Команда | Что делает |
| --- | --- |
| `cargo run demo` | виджет с выдуманными данными |
| `cargo test` | тесты |
| `cargo clippy --workspace --all-targets` | линтер |
| `cargo fmt --all` | форматирование |
| `cargo check --target x86_64-pc-windows-gnu` | проверка кода Windows прямо из Linux |
| `cargo build --release --target x86_64-pc-windows-gnu` | релизный `.exe` из Linux, ляжет в `target/x86_64-pc-windows-gnu/release/` |

Для сборки `.exe` нужен mingw: в Arch это `sudo pacman -S mingw-w64-gcc`. Для `cargo check` он не нужен, без него будет только предупреждение, что иконка не вшита.

Подробные логи: `RUST_LOG=debug cargo run demo`.

## CI

На каждый пуш в `main` и на каждый pull request GitHub проверяет форматирование, запускает линтер и тесты на Linux и Windows, а потом собирает `.exe`.

Готовый файл: вкладка [Actions](https://github.com/lilmarsxlll/lil-island/actions), последний зеленый запуск, внизу архив `lil-island-windows`. Хранится 30 дней.

## Устройство

```
crates/core      модели, события, команды, состояние, настройки. Без ОС и UI, легко тестировать
crates/platform  все, что зависит от ОС: windows/ (медиа, громкость, звук для визуализатора, автозапуск,
                 мониторы, кнопка лайка), demo.rs с выдуманными данными, трей, разбор звука, Яндекс Музыка
crates/app       окно, анимация, отрисовка (egui), окна настроек, шрифт в fonts/, иконка в icons/
config/          пример настроек
docs/            эта страница, файл настроек, ТЗ и чек-лист для проверки на Windows
```

Поток данных один: платформа шлет `Event`, `IslandState` решает, что показать, UI рисует и возвращает `Command`. Каждое окно настроек это отдельный процесс той же программы.
