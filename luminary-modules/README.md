# Luminary Modules 0.1.0

Независимый Rust workspace для разработки встроенных модулей браузера.
Это SDK и координатор, а не работающие VPN, плеер или Zapret.
Архитектура не зависит от Servo, egui, winit или конкретного браузерного движка.

## Структура

- `crates/luminary-module-api`: общий контракт, стабильные идентификаторы, отмена.
- `crates/luminary-module-host`: регистрация, состояния, фоновые worker-потоки,
  координация запуска, остановки, ошибок и сетевых конфликтов.
- `modules/luminary-vpn`: каркас VPN.
- `modules/luminary-player`: каркас медиаплеера.
- `modules/luminary-zapret`: каркас Zapret.
- `examples/module-demo`: консольная проверка подключения трёх каркасов.
- `docs/INTEGRATION.md`: подключение к браузеру и правила для команд.

Модули встраиваются при компиляции, не загружаются как сторонние DLL.
API version 1 — внутренний исходный контракт, не обещание бинарной ABI.
Каждый модуль имеет собственный Cargo-пакет, зависимости и тесты.
Все три пока возвращают Unavailable: ложного статуса «включено» нет.

## Проверки (Windows/Linux, Rust 1.75+)

Из корня:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace
cargo run -p module-demo
```

Ожидаемый вывод демонстрации:

```text
luminary-player: Unavailable
luminary-vpn: Unavailable
luminary-zapret: Unavailable
```

Тесты проверяют регистрацию, конфликт сетевых функций, независимую работу
Player, отмену запуска, ошибку запуска и удержание ресурса при неудачной
очистке. Они используют тестовые backend, а не реальный сетевой интерфейс.

**Статус передачи:** код написан, но Rust/Cargo отсутствуют в текущей
среде, поэтому компиляция, форматирование, тесты и Windows GUI не проверены.
Сначала выполнить команды выше на машине с Rust. Нет сетевых зависимостей.

## Как передать задачи другим чатам

Передайте каждому один и тот же архив и инструкции своего модуля:
- VPN: `modules/luminary-vpn/AGENTS.md`
- Player: `modules/luminary-player/AGENTS.md`
- Zapret: `modules/luminary-zapret/AGENTS.md`

Просите вернуть только изменённые файлы своего модуля и отчёт о проверках.
Изменения контракта, хоста и общих файлов согласует основной чат.
