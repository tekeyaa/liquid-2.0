#![cfg(target_os = "android")]

mod browser;
mod chrome;
#[path = "../../../src/address.rs"]
mod address;
#[path = "../../../src/input.rs"]
mod input;
#[path = "../../../src/features/settings.rs"]
pub(crate) mod settings;
mod features {
    pub(crate) use crate::settings;
}

use browser::Browser;
use std::path::PathBuf;
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy},
    platform::android::{EventLoopBuilderExtAndroid, activity::AndroidApp},
    window::WindowId,
};

#[derive(Debug)]
pub(crate) enum AppEvent {
    Wake,
}

struct App {
    browser: Option<Browser>,
    proxy: EventLoopProxy<AppEvent>,
    data_dir: PathBuf,
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        let result = if let Some(browser) = self.browser.as_mut() {
            browser.resume()
        } else {
            Browser::new(el, self.proxy.clone(), self.data_dir.clone()).map(|b| {
                self.browser = Some(b);
            })
        };
        if let Err(error) = result {
            log::error!("Could not initialize mobile renderer: {error}");
            el.exit();
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        if let Some(browser) = self.browser.as_mut() {
            browser.suspend();
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, _: AppEvent) {
        if let Some(browser) = self.browser.as_mut() {
            browser.pump();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Some(browser) = self.browser.as_mut().filter(|b| b.window.id() == id) {
            if matches!(event, WindowEvent::CloseRequested | WindowEvent::Destroyed) {
                el.exit();
            } else {
                browser.event(event);
            }
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(browser) = self.browser.as_mut() {
            browser.shutdown();
        }
    }
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("Luminary")
            .with_max_level(log::LevelFilter::Info),
    );
    let Some(data_dir) = app.internal_data_path() else {
        log::error!("Android private data directory is unavailable");
        return;
    };
    let data_dir = data_dir.join("servo");
    if std::fs::create_dir_all(&data_dir).is_err() {
        log::error!("Could not create private browser directory");
        return;
    }
    if rustls::crypto::aws_lc_rs::default_provider().install_default().is_err() {
        log::error!("Could not initialize TLS");
        return;
    }
    let mut builder = EventLoop::<AppEvent>::with_user_event();
    builder.with_android_app(app);
    let Ok(event_loop) = builder.build() else {
        log::error!("Could not initialize Android event loop");
        return;
    };
    let mut app = App {
        browser: None,
        proxy: event_loop.create_proxy(),
        data_dir,
    };
    if let Err(error) = event_loop.run_app(&mut app) {
        log::error!("Android event loop failed: {error}");
    }
}
