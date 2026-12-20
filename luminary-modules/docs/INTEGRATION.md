# Интеграция в Luminary Browser

## Подключение

Скопировать весь workspace в подкаталог `luminary-modules/` браузера.
Если у браузера уже есть Cargo workspace, согласовать его границы
(не добавлять эти пакеты в два workspace одновременно). Для standalone
Cargo.toml браузера добавить path-зависимости:

```toml
[dependencies]
luminary-module-api = { path = "luminary-modules/crates/luminary-module-api" }
luminary-module-host = { path = "luminary-modules/crates/luminary-module-host" }
luminary-vpn = { path = "luminary-modules/modules/luminary-vpn" }
luminary-player = { path = "luminary-modules/modules/luminary-player" }
luminary-zapret = { path = "luminary-modules/modules/luminary-zapret" }
```

Создать хост один раз на экземпляр приложения из доверенного native-кода:

```rust
use luminary_module_host::{ModuleHost, RequestError};

fn create_modules() -> Result<ModuleHost, RequestError> {
    let mut host = ModuleHost::default();
    host.register(luminary_vpn::Backend)?;
    host.register(luminary_player::Backend)?;
    host.register(luminary_zapret::Backend)?;
    Ok(host)
}
```

Хранить ModuleHost в состоянии Browser/App. В обработчиках нативных
кнопок вызывать host.start(ID), host.stop(ID), показывать RequestError.
В UI-цикле вызывать host.poll() и отображать host.snapshots().
При Starting/Stopping планировать ограниченные UI-tick или repaint
(например 20 Гц), иначе ждать события. Не крутить busy loop.
Worker не вызывает GUI напрямую. Позже добавить wake callback, если нужен
push UI notification. Сейчас статус обновляется лишь при poll().

## Состояния

| State | Значение |
|---|---|
| Unavailable | backend недоступен; пуск заблокирован |
| Stopped | ресурсы освобождены |
| Starting | выполняется start |
| Running | start подтвердил готовность |
| Stopping | отмена/очистка выполняется |
| Faulted | операция не удалась; ресурсы могут быть заняты |
| WorkerLost | канал worker оборван; состояние ресурсов неизвестно |

Faulted допускает повторную попытку stop; WorkerLost требует восстановления
вне текущего хоста. VPN и Zapret претендуют на общий ExclusiveGroup::Network.
Состояния Starting, Running, Stopping, Faulted и WorkerLost удерживают группу.
После успешной очистки другой сетевой модуль может стартовать. Это
консервативное продуктовое решение, а не доказанная несовместимость
конкретных будущих бэкендов. Player не претендует на группу Network.

Нормальное закрытие: один раз host.begin_shutdown(), затем продолжать
poll() до host.is_quiescent(). Ошибки и зависшие операции показать
пользователю; не считать истечение таймаута успешной очисткой.
Повторный stop может восстановить Faulted. После begin_shutdown новые
запуски и регистрации запрещены. Drop отменяет pending start и
сигнализирует worker завершиться, но не ждёт потоки и не гарантирует
очистку при мгновенном завершении процесса. Для сетевых компонентов
обязателен план восстановления ОС после аварийного выхода.

## Ограничения первой версии

- Нативные статически подключаемые модули доверены наравне с браузером.
  Rust trait не создаёт sandbox. Для привилегированного сетевого backend
  может понадобиться изолированный сервис с узким IPC.
- Контракт не принимает страницы, произвольные команды, пути или секреты.
  Каждый будущий вызов UI/настройки должен быть типизирован и валидирован.
- Нет автозапуска, хранения конфигурации, обновления модулей, маршрутизации
  Servo, hooks медиаплеера, установщика драйвера или интеграции с UI.
- Нет датчика здоровья уже работающего backend. Running означает успешный
  start, но не непрерывную проверку; асинхронный health/event контракт нужно
  согласовать до подключения реального сервиса.
- Для panic worker нет гарантии очистки. При обрыве канала хост показывает
  WorkerLost и не разрешает конкурирующий запуск.
- Отмена кооперативна: backend обязан ограничивать сетевые и дисковые
  операции дедлайнами. Принудительного завершения потоков нет.
- Нет передачи токенов и настроек через JS; backend должен хранить
  конфиденциальную конфигурацию безопасно, с согласованным API.
