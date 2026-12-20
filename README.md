# liquid

Нативный настольный браузер на Rust с движком **Servo**. Новая архитектура для liquid 2.0; версия исходников — 2.0.0-alpha.1.

Никакого Tauri, Electron, Chromium, системного WebView или HTML/JS для интерфейса браузера. Интерфейс egui рисуется в нативном окне winit; HTML, CSS, JS, сеть и история навигации обслуживаются непосредственно Servo. JavaScript сайтов исполняет SpiderMonkey (нативная зависимость Servo на C/C++).

## Что есть в исходниках

- Адресная строка: HTTP(S), поиск DuckDuckGo, ввод Unicode.
- Вкладки на базе независимых Servo WebView и offscreen-буферов.
- Назад, вперёд и обновление через API Servo.
- Обработка событий URL и заголовка страницы, в том числе переходов внутри страницы и редиректов.
- Прокрутка, мышь, основные клавиши, DPI; переключение фокуса между оболочкой и страницей.
- Нативная страница новой вкладки с поиском, тёмная оболочка и боковые панели.
- Локальная история и закладки в JSON (до 500 уникальных адресов каждого вида), сохранение между запусками.
- Разрешения сайтов по умолчанию отклоняются; из адресной строки открываются только HTTP(S) и about:blank. WebView не является системным браузерным компонентом: это тип самого Servo.

## Старт

Требуется 64-битная настольная система с рабочим OpenGL, Rust через [rustup](https://rustup.rs/) и нативные инструменты сборки Servo. Версия Rust закреплена в rust-toolchain.toml по тегу Servo v0.8.0. Servo собирается как библиотека из crates.io, отдельный запуск servoshell не требуется.

### Windows (x64, MSVC)

Установить Visual Studio Build Tools с workload Desktop development with C++, Windows 10/11 SDK, MSVC, CMake, Git, Rust и Python 3. Для зависимостей Servo могут потребоваться дополнительные инструменты — сверяйтесь с [Servo Book: Windows](https://book.servo.org/building/windows.html). Запускать команды из Developer PowerShell для VS.

```powershell
cargo check
cargo run --release
```

Запуск сразу с URL:

```powershell
cargo run --release -- https://example.com
```

### Linux (x64)

Понадобятся компилятор C/C++, Clang/LLVM, CMake, Python 3, pkg-config, пакеты X11/XCB/Wayland, OpenGL/EGL и шрифты. Пакеты различаются между дистрибутивами. Полный список и инструкция: [Servo Book: Linux](https://book.servo.org/building/linux.html). Если возникают ошибки нативных зависимостей, можно подготовить среду командой `./mach bootstrap` в отдельном checkout исходников Servo v0.8.0 согласно официальной инструкции; затем вернуться в каталог liquid.

Для Ubuntu 24.04 пример базовых зависимостей сборки:

```bash
sudo apt update
sudo apt install build-essential clang libclang-dev llvm-dev cmake pkg-config \
  git python3 python3-pip m4 gperf libssl-dev libgl1-mesa-dev libegl-dev \
  libgles2-mesa-dev libfreetype6-dev libfontconfig1-dev libharfbuzz-dev \
  libx11-dev libxi-dev libxmu-dev libxrandr-dev libxcursor-dev \
  libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev \
  libwayland-dev libdbus-1-dev libudev-dev libunwind-dev liblzma-dev
cargo check
cargo run --release
```

Для macOS потребуется Xcode Command Line Tools и зависимости из [официальной инструкции](https://book.servo.org/building/macos.html). Эта платформа пока не проверялась.

Первичная сборка движка ресурсоёмкая: Cargo загружает и компилирует много зависимостей, в том числе SpiderMonkey. Нужны сеть, место на диске и время. В случае успешной release-сборки бинарник находится в `target/release/liquid` (Windows: `liquid.exe`).

```bash
cargo build --release
cargo test --bin liquid
```

## Горячие клавиши

| Windows / Linux | macOS | Действие |
| --- | --- | --- |
| Ctrl+L | Cmd+L | Фокус адресной строки |
| Ctrl+T | Cmd+T | Новая вкладка |
| Ctrl+W | Cmd+W | Закрыть вкладку |
| Ctrl+R / F5 | Cmd+R / F5 | Обновить |
| Alt+← / → | Alt+← / → | Назад / вперёд |
| Ctrl+D | Cmd+D | Добавить / убрать закладку |

## Архитектура

```text
Cargo.toml
src/
  main.rs       Нативный цикл событий, жизненный цикл окна и вкладок
  chrome.rs     egui-интерфейс и композитинг страницы в OpenGL
  engine.rs     ServoBuilder, WebViewBuilder и делегаты событий
  input.rs      Преобразование событий winit в Servo InputEvent
  address.rs    Валидация URL и поиск
  profile.rs    Закладки и история на диске
```

Каждая вкладка владеет Servo WebView и OffscreenRenderingContext. Движок рисует активную страницу в отдельный framebuffer, а egui_glow вызывает GPU blit для отображения страницы внутри свободной части окна. Цикл winit передаёт события движку в UI-потоке, EventLoopWaker будит его по сигналам Servo. Интерфейсная область и веб-область разделены для маршрутизации ввода.

История и закладки хранятся в `profile.json` в локальном каталоге данных приложения, определяемом directories. При ошибке чтения профиль сохраняется на диске без изменений: исправьте или сделайте резервную копию повреждённого файла, затем удалите его и перезапустите приложение.

## Проверка и ограничения

Это **экспериментальная alpha**, а не готовый установщик и не безопасный основной браузер. API интеграции сверен с кодом релиза Servo v0.8.0; сборку и запуск в среде разработки выполнить не удалось (Rust/Cargo отсутствовали). Cargo.lock ещё не сформирован. Добавлены модульные тесты парсинга URL и профиля; их нужно выполнить локально. Не следует хранить чувствительную историю, входить в важные аккаунты или открывать недоверенные сайты до отдельного аудита и тестов.

- В этой конфигурации не включён multiprocess-режим Servo. Нет отдельной проверенной песочницы вкладок.
- Нет менеджера загрузок, всплывающих окон, native-диалогов сайта, полного IME/доступности, профилей и инкогнито.
- Базовый ввод мыши и клавиатуры не заменяет полную обработку всех устройств, физических клавиш и сочетаний.
- Поддержка веб-стандартов и медиа ограничена реализацией Servo и выбранными feature flags; музыкальные/видео сервисы могут не работать. Нет GStreamer, WebGPU и WebXR в первоначальной сборке.
- Вкладки выделяют отдельные GPU-буферы; оптимизация памяти пока не проводилась.
- По умолчанию включена стандартная проверка TLS движка; намеренного обхода сертификатов нет.
- Нет сертификации безопасности, сборок под мобильные платформы или постоянной сессии открытых вкладок.

### Ручной smoke test (после успешной сборки)

1. Запустить liquid, убедиться, что открывается нативная новая вкладка.
2. Перейти на https://example.com; проверить видимый HTML и отсутствие подмены системным WebView.
3. Открыть локальную тестовую страницу по HTTP с CSS, ссылкой, input и JS-кнопкой; проверить стили, ввод, JS и прокрутку.
4. Создать две вкладки, открыть разные URL, переключить и закрыть одну из них, проверить независимую историю навигации.
5. Нажать назад/вперёд, обновить страницу, проверить актуальность URL и заголовка.
6. Добавить закладку, открыть панели истории и закладок, перезапустить браузер, проверить сохранение.
7. Изменить размер окна, DPI и проверить позицию курсора и содержимого.
8. Проверить, что запросы чувствительных разрешений отклоняются.

## Источники интеграции

- [Servo v0.8.0](https://github.com/servo/servo/tree/v0.8.0) и [crate servo](https://crates.io/crates/servo/0.8.0).
- [WebView API](https://github.com/servo/servo/blob/v0.8.0/components/servo/webview.rs).
- [RenderingContext API](https://github.com/servo/servo/blob/v0.8.0/components/shared/paint/rendering_context.rs).
- [Servo Book](https://book.servo.org/).

Servo имеет собственную лицензию MPL-2.0; лицензии зависимостей действуют независимо. Лицензия на собственную оболочку liquid пока отдельно не определена.
