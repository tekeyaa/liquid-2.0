# Liquid 2 Preview для Windows x64

Этот репозиторий продолжает Liquid 1.41.0-beta. В ней сохранены исходные компоненты интерфейса, окна, вкладки, плеер, VPN, блокировщик, перевод, расширения и библиотека. Встроенная интеграция Claude удалена. Проверка подозрительных сайтов работает локально.

[Скачать Windows-сборку с GitHub Releases](https://github.com/tekeyaa/liquid-2.0/releases) · [Результаты тестов](https://github.com/tekeyaa/liquid-2.0/actions)

## Запуск готовой сборки

Распакуйте весь архив в отдельную папку и запустите «Liquid 2 Preview.exe». Не копируйте его в каталог Liquid 1. Приложение хранит настройки и данные в отдельном профиле %APPDATA%\Liquid 2 Preview. Существующие входы, ключи и закладки автоматически не импортируются. Для этого предварительного выпуска отключены автообновление и изменение ярлыков. Архив без цифровой подписи. Используйте сборку для проверки, не для чувствительных данных.

## Что уже работает на нативном Rust

Модуль main/liquid-desktop.node загружается в основной процесс через Node-API. Он использует исходный код rust/browser.rs для сравнения версий, проверки параметров памяти, выбора процессов для усыпления вкладок, расчётов для загрузок, значков и их кэша, снимков страниц, мини-окна и разбиения текста на запросы перевода. Каждый экземпляр кэша подсказок получает собственную очередь вытеснения. Оконная оболочка пока работает на Electron, интерфейс на HTML, CSS и JavaScript. Для запуска из исходников без нативного модуля сохранён резервный WebAssembly.

## Сборка из PowerShell

Нужны Node.js, npm, Rust stable x86_64-pc-windows-msvc, MSVC Build Tools и Windows SDK.

```powershell
npm install
npm run build:desktop
npm run get-xray
$env:LIQUID_REQUIRE_NATIVE='1'
node --test tests/reliability.test.cjs
npm start
```

Команда npm run dist собирает папку приложения. Для проверки интерфейса установите тестовые зависимости и запустите Playwright в отдельном тестовом профиле.

```powershell
npm install --no-save @playwright/test@1 ws@8
$env:LIQUID_REQUIRE_NATIVE='1'
npx playwright test tests/liquid.spec.js
```

История предыдущей версии доступна в CHANGELOG.md.
