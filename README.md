# lil-island

[![CI](https://github.com/lilmarsxlll/lil-island/actions/workflows/ci.yml/badge.svg)](https://github.com/lilmarsxlll/lil-island/actions/workflows/ci.yml)

Медиа виджет для Windows в стиле Dynamic Island: часы, музыка, громкость и уведомления в одном островке.

Полное ТЗ, статус и подводные камни: [docs/spec.md](docs/spec.md).

## Скачать

[lil-island.exe](https://github.com/lilmarsxlll/lil-island/releases/latest/download/lil-island.exe) для Windows, последняя версия. Установка не нужна. Все версии лежат в [Releases](https://github.com/lilmarsxlll/lil-island/releases).

В трее появится желтый значок. Щелчок левой кнопкой скрывает и показывает островок, в меню по правой кнопке есть настройки и выход. Windows 11 прячет новые значки под стрелкой `^` рядом с часами, оттуда его можно перетащить на панель.

Прозрачность фона: правый щелчок по значку, "Настройки", "Прозрачность", от 0% до 100%. Текст, обложка и кнопки остаются непрозрачными. Выбор запоминается.

Размер: там же, "Настройки", "Размер островка". Откроется окно с ползунком от 20 до 50, где 20 это обычный размер. Островок меняется сразу, вместе с текстом и кнопками.

Плавность анимаций: "Настройки", "Анимации", ползунок от 0 до 50. 20 это обычная плавность, 0 выключает анимации, 50 самые медленные.

Островок переносится мышью, в том числе на другой монитор: возьми его за любое место, кроме ползунков. Место запоминается.

Обложку трека отдает сам плеер. Если Яндекс Музыка ее не отдала, островок ищет обложку в каталоге сервиса по названию и артисту. Вход в аккаунт не нужен, но нужен интернет и регион, где Яндекс Музыка доступна.

## Getting started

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
| `cargo clippy` | линтер |
| `cargo check --target x86_64-pc-windows-gnu` | проверка кода Windows прямо из Linux |
| `cargo build --release --target x86_64-pc-windows-gnu` | релизный `.exe` из Linux, ляжет в `target/x86_64-pc-windows-gnu/release/` |

Для сборки `.exe` нужен линкер mingw: в Arch это `sudo pacman -S mingw-w64-gcc`.

Подробные логи: `RUST_LOG=debug cargo run demo`.

## CI

На каждый пуш в `main` и на каждый pull request GitHub проверяет форматирование, запускает линтер и тесты на Linux и Windows, а потом собирает `.exe`.

Готовый файл: вкладка [Actions](https://github.com/lilmarsxlll/lil-island/actions), последний зеленый запуск, внизу архив `lil-island-windows`. Хранится 30 дней.

## Новый релиз

```sh
git tag v0.2.0
git push origin v0.2.0
```

GitHub прогонит тесты, соберет `.exe` и сам создаст релиз. Номер версии в теге каждый раз новый.

## Устройство

```
crates/core      модели, события, команды, состояние, настройки. Без ОС и UI, легко тестировать
crates/platform  источники данных: demo.rs и windows/ (media, volume, notifications, monitors)
crates/app       окно, анимация, отрисовка (egui)
config/          пример настроек
```

Поток данных один: платформа шлет `Event`, `IslandState` решает, что показать, UI рисует и возвращает `Command`.

## Настройки

Скопируй [config/default.toml](config/default.toml) сюда:

- Windows: `%APPDATA%\lil-island\config\config.toml`
- Linux: `~/.config/lil-island/config.toml`

Файл читается при запуске. Раздел `[position]` виджет меняет и сам, когда островок переносят мышью, а `transparency`, `scale` и `animation` когда их выбирают через меню трея. Остальное в файле он не трогает. Опечатка в имени поля или цвете дает понятную ошибку, а не молчаливый сброс.
