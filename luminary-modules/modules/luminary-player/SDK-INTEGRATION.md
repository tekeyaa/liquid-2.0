# Player ↔ Luminary Modules SDK 0.1.0

## Граница модуля

SDK использует оригинальные `luminary-module-api` и `luminary-module-host` из архива версии 0.1.0 без изменения API и чужих модулей. Player теперь находится в каноническом каталоге `luminary-modules/modules/luminary-player/`. Ранее отдельный каталог `modules/luminary-player/` перенесён, чтобы не было двух пакетов с одинаковым именем.

Сохраняются `PLAYER`, имя Luminary Player, `exclusive_group: None` и trait `Module`. Нативный UI и его собственный mpv-адаптер отделены от SDK-хоста. Browser/Servo не получают новые зависимости автоматически и не модифицируются.

## Подключение основным интегратором

Cargo dependency браузера:

```toml
luminary-module-api = { path = "luminary-modules/crates/luminary-module-api" }
luminary-module-host = { path = "luminary-modules/crates/luminary-module-host" }
luminary-player = { path = "luminary-modules/modules/luminary-player" }
```

Разместить `luminary-player.exe` и папку `mpv/` с проверенным `mpv.exe` и зависимостями рядом с EXE браузера.

На потоке подготовки приложения (не UI), вызвать `luminary_player::Backend::discover()` и передать подготовленное значение хосту:

```rust
let player = luminary_player::Backend::discover(); // off UI thread
// Native host initialization:
host.register(player)?;
```

По умолчанию `Backend::default()` и старое выражение `luminary_player::Backend` сохраняют совместимость SDK-примера и остаются Unavailable. Discovery проверяет наличие двух локальных исполняемых файлов. Оно не исполняет их. Неподдерживаемая ОС или отсутствующие бинарники также означают Unavailable. Работоспособность установленного движка подтверждается только при start.

- `host.start(PLAYER)` запускает отдельный EXE с внутренним флагом `--sdk-managed`. Дочернее нативное окно создаёт область видео, поднимает idle mpv, соединяется с IPC и получает успешный ответ на запрос версии движка. Только после этого UI отправляет байт готовности R через унаследованный stdout. SDK сообщает Running после получения этого байта. Это готовность сервиса, не утверждение, что уже воспроизводится файл.
- Отмена проверяется в цикле ожидания с интервалом до 40 мс. Дедлайн готовности 24 секунды. При ошибке/cancel выполняется stop.
- `host.stop(PLAYER)` закрывает stdin дочернего EXE. UI наблюдает EOF и завершает своё окно; при зависании после 3 секунд SDK завершает процесс, проверяет выход ещё до 3 секунд и освобождает Windows Job Object. При невозможности подтвердить выход возвращает ошибку, а не ложный Stopped. Stop повторяем.
- При закрытии браузера вызвать `begin_shutdown`, продолжать `poll` до `is_quiescent`, показывать Faulted/WorkerLost.
- SDK 0.1.0 не имеет health/events контракта для уже запущенного процесса. Если пользователь закрыл окно самостоятельно или оно упало, хост может до следующего stop показывать Running. Это известное ограничение, требует согласованного расширения общего SDK. Не добавлен сквозной вызов из веб-страниц и не изменён trait Module.
- Job Object контролирует жизненный цикл; это не sandbox. Проверка файлов не является проверкой подписи или доверенности бинарника. Установщик должен поставлять проверенную версию движка из доверенного источника.

## Проверка на Windows

Из корня SDK:
```powershell
cargo fmt -p luminary-player
cargo fmt -p luminary-player --check
cargo clippy -p luminary-player --all-targets
cargo test -p luminary-player --all-targets
cargo build -p luminary-player --release --example sdk_smoke
cargo build -p luminary-player --release
Copy-Item target/release/luminary-player.exe target/release/examples/
# Поместить доверенный mpv и DLL в target/release/examples/mpv/
target/release/examples/sdk_smoke.exe
```

Smoke проверяет Running после IPC readiness, Stopped и отмену запуска через реальный ModuleHost. Затем отдельно запустить обычный плеер и выполнить сценарии TESTING.md. Для SDK-хоста GUI-плеера нужны Windows GUI, поддерживаемая видеокарта и настоящий mpv; тесты не подменяют движок fake backend.

Ни Rust/Cargo, ни Windows GUI не были доступны в среде разработки; сборка и реальные сценарии не подтверждены. Проверены структура, связи с оригинальным SDK и сохранение исходников чужих модулей.
