#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod ui;

#[cfg(windows)]
fn main() -> eframe::Result<()> {
    ui::run(std::env::args_os().any(|a| a == "--sdk-managed"))
}
#[cfg(not(windows))]
fn main() {
    eprintln!("Luminary Player desktop requires Windows 10/11. The core library is portable.");
}
