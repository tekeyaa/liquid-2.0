#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod address;
mod chrome;
mod engine;
mod input;
mod profile;
mod update;

use std::{error::Error, io, rc::Rc, time::{Duration, Instant}};
use chrome::{Chrome, Command};
use engine::{Delegate, EngineEvent, Events, Tab, Waker};
use profile::Profile;
use servo::{
    DevicePoint, InputEvent, MouseButton as SButton, MouseButtonAction, MouseButtonEvent,
    MouseLeftViewportEvent, MouseMoveEvent, RenderingContext, Servo, ServoBuilder,
    WheelDelta, WheelEvent, WheelMode, WindowRenderingContext,
};
use url::Url;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{KeyCode, ModifiersState, PhysicalKey},
    raw_window_handle::{HasDisplayHandle, HasWindowHandle},
    window::{Window, WindowId},
};

#[derive(Debug)]
pub enum AppEvent { Wake, Update(update::Event) }

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("liquid {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if let Err(error) = run() {
        report_error("Could not start liquid", &error.to_string());
        std::process::exit(1);
    }
}

fn report_error(title: &str, message: &str) {
    eprintln!("{title}: {message}");
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
        let body: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
        // Both UTF-16 buffers live for the duration of this synchronous call.
        unsafe { MessageBoxW(std::ptr::null_mut(), body.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR); }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    // Use Servo's normal certificate validation. Do not ignore TLS errors.
    rustls::crypto::aws_lc_rs::default_provider().install_default()
        .map_err(|_| io::Error::other("Could not initialize TLS crypto provider"))?;
    let initial = std::env::args().nth(1).map(|arg| address::resolve(&arg))
        .transpose().map_err(io::Error::other)?
        .unwrap_or_else(|| Url::parse(address::HOME).unwrap());
    let event_loop = EventLoop::<AppEvent>::with_user_event().build()?;
    let mut app = App { proxy: event_loop.create_proxy(), browser: None, initial, startup_error: None };
    event_loop.run_app(&mut app)?;
    if let Some(error) = app.startup_error { return Err(io::Error::other(error).into()); }
    Ok(())
}

struct App {
    proxy: EventLoopProxy<AppEvent>,
    browser: Option<Browser>,
    initial: Url,
    startup_error: Option<String>,
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.browser.is_none() {
            match Browser::new(event_loop, self.proxy.clone(), self.initial.clone()) {
                Ok(browser) => {
                    browser.window.request_redraw();
                    self.browser = Some(browser);
                }
                Err(error) => {
                    eprintln!("liquid startup failed: {error}");
                    self.startup_error = Some(error.to_string());
                    event_loop.exit();
                }
            }
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: AppEvent) {
        if let Some(browser) = self.browser.as_mut() {
            if let AppEvent::Update(update) = event {
                browser.updates.handle(update);
            }
            browser.pump();
            browser.window.request_redraw();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Some(browser) = self.browser.as_mut().filter(|b| b.window.id() == id) {
            if matches!(event, WindowEvent::CloseRequested) {
                event_loop.exit();
                return;
            }
            browser.pump();
            browser.event(event);
            if browser.restart_for_update {
                event_loop.exit();
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(browser) = self.browser.as_mut() {
            if browser.tabs.iter().any(|tab| tab.view.animating()) {
                browser.pump();
                browser.window.request_redraw();
                event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(16)));
            } else {
                event_loop.set_control_flow(ControlFlow::Wait);
            }
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        // Finish a downloaded update only when closing normally or when the
        // user explicitly chooses Restart to update. Drop the engine first.
        if let Some(mut browser) = self.browser.take() {
            let ready = browser.updates.ready.take();
            let restart = browser.restart_for_update;
            drop(browser);
            if let Some(prepared) = ready {
                match prepared.install() {
                    Ok(exe) if restart => {
                        if let Err(error) = std::process::Command::new(exe).spawn() {
                            report_error("Update installed; restart liquid manually", &error.to_string());
                        }
                    }
                    Ok(_) => {}
                    Err(error) => report_error("Could not install liquid update", &error.to_string()),
                }
            }
        }
    }
}

struct Browser {
    gui: egui_glow::EguiGlow,
    tabs: Vec<Tab>,
    selected: usize,
    servo: Servo,
    context: Rc<WindowRenderingContext>,
    window: Window,
    delegate: Rc<Delegate>,
    events: Events,
    chrome: Chrome,
    profile: Profile,
    can_save: bool,
    notice: String,
    mouse: Option<egui::Pos2>,
    mouse_in_page: bool,
    pressed: Vec<MouseButton>,
    modifiers: ModifiersState,
    page_focus: bool,
    updates: update::State,
    restart_for_update: bool,
}

impl Browser {
    fn new(event_loop: &ActiveEventLoop, proxy: EventLoopProxy<AppEvent>, initial: Url) -> Result<Self, Box<dyn Error>> {
        let window = event_loop.create_window(
            Window::default_attributes()
                .with_title("liquid")
                .with_inner_size(LogicalSize::new(1200.0, 780.0))
                .with_min_inner_size(LogicalSize::new(700.0, 460.0))
        )?;
        let initial_size = window.inner_size();
        let size = PhysicalSize::new(initial_size.width.max(1), initial_size.height.max(1));
        let context = Rc::new(WindowRenderingContext::new(
            event_loop.display_handle()?, window.window_handle()?, size
        ).map_err(|e| io::Error::other(format!("Servo OpenGL context: {e:?}")))?);
        context.make_current().map_err(|e| io::Error::other(format!("OpenGL activation: {e:?}")))?;
        let servo = ServoBuilder::default().event_loop_waker(Box::new(Waker(proxy.clone()))).build();
        servo.setup_logging();

        let gui = egui_glow::EguiGlow::new(event_loop, context.glow_gl_api(), None, None, false);
        chrome::style(&gui.egui_ctx);
        let repaint_proxy = proxy.clone();
        gui.egui_ctx.set_request_repaint_callback(move |_| { let _ = repaint_proxy.send_event(AppEvent::Wake); });

        let events: Events = Default::default();
        let delegate = Rc::new(Delegate { events: events.clone() });
        let (profile, load_issue) = Profile::load();
        let can_save = load_issue.is_none();
        let tab = Tab::new(&servo, &context, size, window.scale_factor() as f32, delegate.clone(), initial);
        tab.view.show();
        tab.view.set_focused(false);
        let mut chrome = Chrome::default();
        chrome.sync_address(&tab);
        update::start(proxy);
        Ok(Self {
            gui, tabs: vec![tab], selected: 0, servo, context, window, delegate, events, chrome,
            profile, can_save, notice: load_issue.unwrap_or_default(), mouse: None,
            mouse_in_page: false, pressed: Vec::new(), modifiers: ModifiersState::empty(), page_focus: false,
            updates: update::State::new(), restart_for_update: false,
        })
    }

    fn active(&self) -> &Tab { &self.tabs[self.selected] }

    fn pump(&mut self) {
        if self.context.make_current().is_err() {
            self.notice = "Could not activate OpenGL context".into();
            return;
        }
        self.servo.spin_event_loop();
        let messages = std::mem::take(&mut *self.events.borrow_mut());
        let mut dirty = false;
        let mut redraw = false;
        let mut closed = Vec::new();
        for message in messages {
            let id = match &message {
                EngineEvent::Frame(id) | EngineEvent::Url(id, _) | EngineEvent::Title(id, _)
                | EngineEvent::Crash(id, _) | EngineEvent::Closed(id) => *id,
            };
            let Some(index) = self.tabs.iter().position(|tab| tab.view.id() == id) else { continue };
            let tab = &mut self.tabs[index];
            match message {
                EngineEvent::Frame(_) => { tab.ready = true; },
                EngineEvent::Url(_, url) => {
                    if tab.url != url {
                        tab.title.clear();
                    }
                    tab.url = url;
                    dirty |= self.profile.visit(&tab.url, &tab.label());
                    if index == self.selected {
                        self.chrome.sync_address(tab);
                    }
                }
                EngineEvent::Title(_, title) => {
                    tab.title = title.unwrap_or_default();
                    // Update title without moving a background tab to the top of history.
                    let label = tab.label();
                    if let Some(site) = self.profile.history.iter_mut().find(|site| site.url == tab.url.as_str()) {
                        if site.title != label { site.title = label; dirty = true; }
                    }
                }
                EngineEvent::Crash(_, reason) => { tab.crash = Some(reason); }
                EngineEvent::Closed(_) => { closed.push(id); }
            }
            redraw = true;
        }
        for id in closed {
            if let Some(index) = self.tabs.iter().position(|tab| tab.view.id() == id) {
                self.command(Command::Close(index));
            }
        }
        if dirty { self.save(); }
        if redraw { self.window.request_redraw(); }
    }

    fn save(&mut self) {
        // Preserve the original file if deserialization failed.
        if self.can_save {
            if let Err(error) = self.profile.save() {
                self.notice = format!("Could not save profile: {error}");
            }
        } else {
            self.notice = "Profile not written because it could not be loaded. See README.".into();
        }
    }

    fn new_tab(&mut self) {
        let _ = self.context.make_current();
        self.active().view.set_focused(false);
        self.active().view.hide();
        let size = self.context.size();
        let tab = Tab::new(&self.servo, &self.context, size, self.window.scale_factor() as f32,
            self.delegate.clone(), Url::parse(address::HOME).unwrap());
        tab.view.show();
        self.tabs.push(tab);
        self.selected = self.tabs.len() - 1;
        self.change_active(true);
    }

    fn change_active(&mut self, focus_address: bool) {
        self.chrome.edited = false;
        self.chrome.sync_address(&self.tabs[self.selected]);
        self.chrome.focus_address = focus_address;
        self.chrome.viewport = None;
        self.mouse_in_page = false;
        self.pressed.clear();
        self.page_focus = !focus_address;
        self.active().view.set_focused(self.page_focus);
    }

    fn navigate(&mut self, raw: &str) {
        match address::resolve(raw) {
            Ok(url) => {
                let active = &mut self.tabs[self.selected];
                active.url = url.clone();
                active.title.clear();
                active.crash = None;
                active.view.load(url);
                self.chrome.edited = false;
                self.chrome.sync_address(active);
                self.chrome.home_query.clear();
                self.chrome.viewport = None;
                self.page_focus = true;
                active.view.set_focused(true);
                self.gui.egui_ctx.memory_mut(|m| {
                    if let Some(id) = m.focused() { m.surrender_focus(id); }
                });
            }
            Err(error) => {
                self.notice = error.into();
                self.chrome.edited = true;
            }
        }
    }

    fn command(&mut self, command: Command) {
        self.notice.clear();
        match command {
            Command::Go(raw) => self.navigate(&raw),
            Command::Home => self.navigate(address::HOME),
            Command::NewTab => self.new_tab(),
            Command::Select(index) if index < self.tabs.len() && index != self.selected => {
                self.active().view.set_focused(false);
                self.active().view.hide();
                self.selected = index;
                self.active().view.show();
                self.change_active(false);
            }
            Command::Close(index) if index < self.tabs.len() => {
                if self.tabs.len() == 1 { self.new_tab(); }
                let was_active = self.selected == index;
                self.tabs.remove(index);
                if index < self.selected { self.selected -= 1; }
                if was_active {
                    self.selected = index.min(self.tabs.len() - 1);
                    self.active().view.show();
                    self.change_active(false);
                }
            }
            Command::Back if self.active().view.can_go_back() => {
                self.chrome.edited = false;
                self.active().view.go_back(1);
            }
            Command::Forward if self.active().view.can_go_forward() => {
                self.chrome.edited = false;
                self.active().view.go_forward(1);
            }
            Command::Reload => {
                let tab = &mut self.tabs[self.selected];
                tab.crash = None;
                tab.view.reload();
            }
            Command::Bookmark => {
                let url = self.active().url.clone();
                let title = self.active().label();
                if self.profile.toggle_bookmark(&url, &title) { self.save(); }
            }
            Command::Shelf(shelf) => {
                self.chrome.shelf = (self.chrome.shelf != Some(shelf)).then_some(shelf);
            }
            Command::RestartToUpdate => {
                if self.updates.ready.is_some() {
                    self.restart_for_update = true;
                }
            }
            Command::ClearHistory => { self.profile.history.clear(); self.save(); }
            Command::RemoveBookmark(url) => {
                self.profile.bookmarks.retain(|site| site.url != url);
                self.save();
            }
            _ => {}
        }
        self.window.request_redraw();
    }

    fn draw(&mut self) {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 { return; }
        let _ = self.context.make_current();
        let mut commands = Vec::new();
        self.gui.run(&self.window, |root| {
            commands = self.chrome.draw(root, &self.tabs, self.selected, &self.profile, &self.notice, &self.updates);
        });
        // Bind the OS window framebuffer (not a tab framebuffer) before egui.
        self.context.prepare_for_rendering();
        self.gui.paint(&self.window);
        self.context.present();
        // Apply commands only after the callbacks from this frame have finished:
        // closing a tab may destroy its framebuffer.
        for command in commands { self.command(command); }
        self.window.set_title(&format!("{} — liquid", self.active().label()));
    }

    fn page_point(&self) -> Option<DevicePoint> {
        let rect = self.chrome.viewport?;
        let mouse = self.mouse?;
        Some(DevicePoint::new(mouse.x - rect.min.x, mouse.y - rect.min.y))
    }

    fn over_page(&self) -> bool {
        self.chrome.viewport.zip(self.mouse).is_some_and(|(rect, pos)| rect.contains(pos))
    }

    fn mouse_left(&mut self) {
        if self.mouse_in_page {
            self.active().view.notify_input_event(InputEvent::MouseLeftViewport(MouseLeftViewportEvent::default()));
        }
        self.mouse_in_page = false;
    }

    fn set_page_focus(&mut self, focused: bool) {
        self.page_focus = focused;
        self.active().view.set_focused(focused);
        if focused {
            self.gui.egui_ctx.memory_mut(|memory| {
                if let Some(id) = memory.focused() { memory.surrender_focus(id); }
            });
        }
    }

    fn shortcut(&mut self, key: KeyCode) -> bool {
        let command = if cfg!(target_os = "macos") { self.modifiers.super_key() } else { self.modifiers.control_key() };
        match (command, self.modifiers.alt_key(), key) {
            (true, _, KeyCode::KeyL) => {
                self.set_page_focus(false);
                self.chrome.focus_address = true;
                self.window.request_redraw();
            }
            (true, _, KeyCode::KeyT) => self.command(Command::NewTab),
            (true, _, KeyCode::KeyW) => self.command(Command::Close(self.selected)),
            (true, _, KeyCode::KeyR) | (_, _, KeyCode::F5) => self.command(Command::Reload),
            (true, _, KeyCode::KeyD) => self.command(Command::Bookmark),
            (_, true, KeyCode::ArrowLeft) => self.command(Command::Back),
            (_, true, KeyCode::ArrowRight) => self.command(Command::Forward),
            _ => return false,
        }
        true
    }

    fn event(&mut self, event: WindowEvent) {
        if let WindowEvent::ModifiersChanged(mods) = &event { self.modifiers = mods.state(); }
        if let WindowEvent::KeyboardInput { event: key, .. } = &event {
            if key.state == ElementState::Pressed && !key.repeat {
                if let PhysicalKey::Code(code) = key.physical_key {
                    if self.shortcut(code) { return; }
                }
            }
        }
        let response = self.gui.on_window_event(&self.window, &event);
        if response.repaint { self.window.request_redraw(); }

        match event {
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => {
                let _ = self.context.make_current();
                self.context.resize(size);
                self.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => self.window.request_redraw(),
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = Some(egui::pos2(position.x as f32, position.y as f32));
                if self.over_page() || !self.pressed.is_empty() {
                    if let Some(point) = self.page_point() {
                        self.active().view.notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(point.into())));
                        self.mouse_in_page = true;
                    }
                } else { self.mouse_left(); }
            }
            WindowEvent::CursorLeft { .. } => { self.mouse_left(); self.mouse = None; }
            WindowEvent::MouseInput { state, button, .. } => {
                let inside = self.over_page();
                let captured = self.pressed.contains(&button);
                if state == ElementState::Pressed {
                    self.set_page_focus(inside);
                    if inside && !captured { self.pressed.push(button); }
                }
                if (inside || captured) && let Some(point) = self.page_point() {
                    let button = match button {
                        MouseButton::Left => SButton::Primary, MouseButton::Right => SButton::Secondary,
                        MouseButton::Middle => SButton::Auxiliary, MouseButton::Back => SButton::Back,
                        MouseButton::Forward => SButton::Forward, MouseButton::Other(n) => SButton::Other(n),
                    };
                    let action = if state == ElementState::Pressed { MouseButtonAction::Down } else { MouseButtonAction::Up };
                    self.active().view.notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(action, button, point.into())));
                }
                if state == ElementState::Released { self.pressed.retain(|b| *b != button); }
            }
            WindowEvent::MouseWheel { delta, .. } if self.over_page() => {
                if let Some(point) = self.page_point() {
                    let (x, y) = match delta {
                        MouseScrollDelta::LineDelta(x,y) => ((x * 48.0) as f64, (y * 48.0) as f64),
                        MouseScrollDelta::PixelDelta(p) => (p.x,p.y),
                    };
                    self.active().view.notify_input_event(InputEvent::Wheel(WheelEvent::new(
                        WheelDelta { x, y, z: 0.0, mode: WheelMode::DeltaPixel }, point.into())));
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let toolbar_focused = self.gui.egui_ctx.memory(|m| m.focused().is_some());
                if self.page_focus && !toolbar_focused && !response.consumed && self.chrome.viewport.is_some() {
                    self.active().view.notify_input_event(InputEvent::Keyboard(input::keyboard(&event, self.modifiers)));
                }
            }
            WindowEvent::Focused(focused) => {
                self.active().view.set_focused(focused && self.page_focus);
                if !focused { self.pressed.clear(); self.modifiers = ModifiersState::empty(); }
            }
            _ => {}
        }
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.context.make_current();
        self.gui.destroy();
        self.tabs.clear();
        self.servo.spin_event_loop();
    }
}
