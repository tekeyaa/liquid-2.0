#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod address;
mod chrome;
mod engine;
mod input;
mod profile;
mod update;
mod windowing;
mod instance;
mod taskbar;
mod features;

use std::{cell::RefCell, error::Error, io, rc::Rc, time::{Duration, Instant}};
use chrome::{Chrome, Command};
use engine::{Delegate, EngineEvent, Events, Tab, Waker};
use profile::Profile;
use servo::{
    DevicePoint, InputEvent, MouseButton as SButton, MouseButtonAction, MouseButtonEvent,
    MouseLeftViewportEvent, MouseMoveEvent, RenderingContext, Servo, ServoBuilder,
    WheelDelta, WheelEvent, WheelMode, WindowRenderingContext, WebViewId,
};
use url::Url;
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{KeyCode, ModifiersState, PhysicalKey},
    raw_window_handle::{HasDisplayHandle, HasWindowHandle},
    window::{Window, WindowId},
};

#[derive(Debug)]
pub enum AppEvent { Wake, Update(update::Event), NewWindow(Url), ProfileError }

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
    let arg = std::env::args().nth(1);
    let private = arg.as_deref() == Some(features::privacy::FLAG);
    let initial = arg.filter(|arg| arg != "--new-window" && arg != features::privacy::FLAG).map(|arg| address::resolve(&arg))
        .transpose().map_err(io::Error::other)?
        .unwrap_or_else(|| Url::parse(address::HOME).unwrap());
    let mut instance = if private { None } else {
        match instance::Instance::start(&initial)? {
            instance::Start::Primary(instance) => Some(instance),
            instance::Start::Forwarded => return Ok(()),
        }
    };
    rustls::crypto::aws_lc_rs::default_provider().install_default()
        .map_err(|_| io::Error::other("Could not initialize TLS crypto provider"))?;
    taskbar::identify();
    if !private { taskbar::register(); }
    let (mut profile,load_issue) = if private { (Profile::default(), None) } else { Profile::load() };
    if private { profile.settings.record_history = false; }
    // Existing screenshot automation may explicitly request an initial theme.
    if let Ok(value) = std::env::var("LIQUID_DARK") {
        profile.settings.theme = if value == "1" { features::settings::Theme::Dark } else { features::settings::Theme::Light };
    }
    let event_loop = EventLoop::<AppEvent>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    if let Some(instance) = &mut instance { instance.watch(proxy.clone()); }
    let mut app = App {
        proxy, windows:Vec::new(),runtime:None,instance,initial,private,
        startup_error:None, initial_profile:Some(profile),load_issue,
        restart:false,
    };
    event_loop.run_app(&mut app)?;
    if let Some(error) = app.startup_error { return Err(io::Error::other(error).into()); }
    Ok(())
}

const MAX_WINDOWS: usize = 16;
const MAX_TABS: usize = 64;

struct Runtime {
    private: bool,
    surfaces: windowing::Surfaces,
    servo: Servo,
    context: Rc<WindowRenderingContext>,
    delegate: Rc<Delegate>,
    events: Events,
    profile: Rc<RefCell<Profile>>,
    writer: Rc<profile::Writer>,
    updates: Rc<RefCell<update::State>>,
    can_save: bool,
}

struct App {
    private: bool,
    proxy: EventLoopProxy<AppEvent>,
    windows: Vec<Browser>,
    runtime: Option<Runtime>,
    instance: Option<instance::Instance>,
    initial: Url,
    startup_error: Option<String>,
    initial_profile: Option<Profile>,
    load_issue: Option<String>,
    restart: bool,
}

impl App {
    fn open_window(&mut self, event_loop: &ActiveEventLoop, initial: Url) -> Result<usize,Box<dyn Error>> {
        if self.windows.len() >= MAX_WINDOWS { return Err(io::Error::other("Window limit reached").into()); }
        let window = Rc::new(windowing::create_window(event_loop)?);
        if self.runtime.is_none() {
            let initial_size = window.inner_size();
            let size = PhysicalSize::new(initial_size.width.max(1),initial_size.height.max(1));
            let context = Rc::new(WindowRenderingContext::new(
                event_loop.display_handle()?,window.window_handle()?,size)
                .map_err(|e| io::Error::other(format!("Servo OpenGL context: {e:?}")))?);
            context.make_current().map_err(|e| io::Error::other(format!("OpenGL activation: {e:?}")))?;
            let builder = ServoBuilder::default().event_loop_waker(Box::new(Waker(self.proxy.clone())));
            let servo = if self.private { builder.opts(features::privacy::engine_options()).build() } else { builder.build() };
            if !self.private { servo.setup_logging(); }
            let events: Events = Default::default();
            let delegate = Rc::new(Delegate { events: events.clone() });
            let profile = Rc::new(RefCell::new(self.initial_profile.take().unwrap_or_default()));
            let writer = Rc::new(profile::Writer::new(self.proxy.clone()));
            if !self.private { update::start(self.proxy.clone()); }
            self.runtime = Some(Runtime {
                private:self.private,surfaces:windowing::Surfaces::new(context.clone(),window.id()),servo,context,
                delegate,events,profile,writer,updates:Rc::new(RefCell::new(update::State::new())),
                can_save:!self.private && self.load_issue.is_none(),
            });
        } else {
            let rt = self.runtime.as_mut().unwrap();
            rt.surfaces.register(&window)?;
            if let Err(e) = rt.surfaces.activate(&window) {
                rt.surfaces.remove_parked(window.id());
                return Err(e.into());
            }
        }
        let rt = self.runtime.as_ref().unwrap();
        let browser = Browser::new(event_loop,self.proxy.clone(),window,rt,initial,self.load_issue.clone());
        browser.window.request_redraw();
        self.windows.push(browser);
        Ok(self.windows.len()-1)
    }

    fn announce_error(&mut self, message: String) {
        if let Some(browser) = self.windows.last_mut() {
            browser.notice = message;
            browser.window.request_redraw();
        }
    }

    fn pump(&mut self) {
        let Some(rt) = self.runtime.as_ref() else { return };
        rt.servo.spin_event_loop();
        let mut messages = std::mem::take(&mut *rt.events.borrow_mut());
        for browser in &mut self.windows {
            let mut selected = Vec::new();
            let mut remaining = Vec::new();
            for message in messages {
                if browser.tabs.iter().any(|tab| tab.view.id() == message.id()) { selected.push(message); }
                else { remaining.push(message); }
            }
            messages = remaining;
            browser.pump(selected);
        }
    }

    fn detach(&mut self, event_loop: &ActiveEventLoop, source: usize, tab_index: usize) {
        if !self.windows.get(source).is_some_and(|b| tab_index < b.tabs.len()) { return; }
        // Open a fully initialized destination before modifying the source.
        let destination = match self.open_window(event_loop,Url::parse(address::HOME).unwrap()) {
            Ok(index) => index,
            Err(error) => { self.windows[source].notice = format!("Could not open window: {error}"); return; }
        };
        let Some(tab) = self.windows[source].take_tab(tab_index) else {
            self.windows[source].notice = "Could not detach the tab".into(); return;
        };
        self.windows[destination].replace_initial(tab);
        self.windows[source].window.request_redraw();
        self.windows[destination].window.request_redraw();
    }

    fn close_window(&mut self, event_loop: &ActiveEventLoop, index: usize) {
        if self.windows.len() == 1 { event_loop.exit(); return; }
        let rt = self.runtime.as_mut().unwrap();
        let id = self.windows[index].window.id();
        if let Err(e) = rt.surfaces.activate(&self.windows[index].window) {
            self.startup_error = Some(e.to_string()); event_loop.exit(); return;
        }
        self.windows[index].shutdown();
        let next = if index == 0 { 1 } else { 0 };
        if let Err(e) = rt.surfaces.activate(&self.windows[next].window) {
            self.startup_error = Some(e.to_string()); event_loop.exit(); return;
        }
        rt.surfaces.remove_parked(id);
        self.windows.remove(index);
    }
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.windows.is_empty() {
            if let Err(error) = self.open_window(event_loop,self.initial.clone()) {
                self.startup_error = Some(error.to_string());
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::NewWindow(url) => {
                if let Err(e) = self.open_window(event_loop,url) { self.announce_error(format!("Could not open window: {e}")); }
            }
            AppEvent::Update(update) => {
                if let Some(rt) = &self.runtime { rt.updates.borrow_mut().handle(update); }
            }
            AppEvent::ProfileError => self.announce_error("Could not save browser profile".into()),
            AppEvent::Wake => {}
        }
        self.pump();
        for browser in &self.windows { browser.window.request_redraw(); }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(index) = self.windows.iter().position(|b| b.window.id()==id) else { return; };
        if matches!(event,WindowEvent::CloseRequested) { self.close_window(event_loop,index); return; }
        if matches!(event,WindowEvent::RedrawRequested | WindowEvent::Resized(_)) {
            if let Err(error) = self.runtime.as_mut().unwrap().surfaces.activate(&self.windows[index].window) {
                self.startup_error = Some(error.to_string()); event_loop.exit(); return;
            }
        }
        self.pump();
        let browser = &mut self.windows[index];
        browser.event(event);
        let action = browser.window_action.take();
        if browser.restart_for_update { self.restart = true; event_loop.exit(); return; }
        match action {
            Some(windowing::Action::New) => {
                if let Err(e) = self.open_window(event_loop,Url::parse(address::HOME).unwrap()) {
                    self.announce_error(format!("Could not open window: {e}"));
                }
            }
            Some(windowing::Action::Detach(tab)) => self.detach(event_loop,index,tab),
            None => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.windows.iter().any(|b| b.tabs.iter().any(|t|t.view.animating())) {
            self.pump();
            for browser in &self.windows {
                if browser.tabs.iter().any(|t|t.view.animating()) { browser.window.request_redraw(); }
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now()+Duration::from_millis(16)));
        } else { event_loop.set_control_flow(ControlFlow::Wait); }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        let keep_windows:Vec<_> = self.windows.iter().map(|b|b.window.clone()).collect();
        let ready = if let Some(mut rt) = self.runtime.take() {
            for browser in &mut self.windows {
                if rt.surfaces.activate(&browser.window).is_ok() { browser.shutdown(); }
            }
            let ready = rt.updates.borrow_mut().ready.take();
            self.windows.clear();
            drop(rt);
            ready
        } else { None };
        drop(keep_windows);
        self.instance.take();
        if let Some(prepared) = ready {
            match prepared.install() {
                Ok(exe) if self.restart => {
                    if let Err(error) = std::process::Command::new(exe).spawn() {
                        report_error("Update installed; restart liquid manually",&error.to_string());
                    }
                }
                Ok(_) => {}
                Err(error) => report_error("Could not install liquid update",&error.to_string()),
            }
        }
    }
}

struct Browser {
    private: bool,
    gui: egui_glow::EguiGlow,
    tabs: Vec<Tab>,
    selected: usize,
    servo: Servo,
    context: Rc<WindowRenderingContext>,
    window: Rc<Window>,
    delegate: Rc<Delegate>,
    chrome: Chrome,
    profile: Rc<RefCell<Profile>>,
    writer: Rc<profile::Writer>,
    can_save: bool,
    notice: String,
    mouse: Option<egui::Pos2>,
    mouse_in_page: bool,
    pressed: Vec<MouseButton>,
    modifiers: ModifiersState,
    page_focus: bool,
    updates: Rc<RefCell<update::State>>,
    restart_for_update: bool,
    window_action: Option<windowing::Action>,
    dragged_tab: Option<WebViewId>,
    shut_down: bool,
}

impl Browser {
    fn new(event_loop: &ActiveEventLoop, proxy: EventLoopProxy<AppEvent>, window: Rc<Window>,
           runtime: &Runtime, initial: Url, notice: Option<String>) -> Self {
        let size = window.inner_size();
        let size = PhysicalSize::new(size.width.max(1),size.height.max(1));
        let gui = egui_glow::EguiGlow::new(event_loop,runtime.context.glow_gl_api(),None,None,false);
        chrome::style(&gui.egui_ctx);
        let repaint_proxy = proxy.clone();
        gui.egui_ctx.set_request_repaint_callback(move |_| { let _ = repaint_proxy.send_event(AppEvent::Wake); });
        let tab = Tab::new(&runtime.servo,&runtime.context,size,window.scale_factor() as f32,
            runtime.delegate.clone(),initial);
        tab.view.show();
        tab.view.set_focused(false);
        let mut chrome = Chrome::default();
        chrome.sync_address(&tab);
        Self {
            private:runtime.private,gui,tabs:vec![tab],selected:0,servo:runtime.servo.clone(),context:runtime.context.clone(),window,
            delegate:runtime.delegate.clone(),
            chrome,profile:runtime.profile.clone(),writer:runtime.writer.clone(),can_save:runtime.can_save,
            notice:notice.unwrap_or_default(),mouse:None,mouse_in_page:false,pressed:Vec::new(),
            modifiers:ModifiersState::empty(),page_focus:false,updates:runtime.updates.clone(),
            restart_for_update:false,window_action:None,dragged_tab:None,shut_down:false,
        }
    }

    fn take_tab(&mut self, index: usize) -> Option<Tab> {
        if self.tabs.len() == 1 { self.new_tab(); if self.tabs.len()==1 { return None; } }
        let was_active = self.selected == index;
        let tab = self.tabs.remove(index);
        tab.view.set_focused(false);
        tab.view.hide();
        if index < self.selected { self.selected -= 1; }
        if was_active {
            self.selected = index.min(self.tabs.len()-1);
            self.active().view.show();
            self.change_active(false);
        }
        self.dragged_tab = None;
        Some(tab)
    }

    fn replace_initial(&mut self, tab: Tab) {
        self.tabs.clear();
        self.tabs.push(tab);
        self.selected = 0;
        self.active().view.show();
        self.change_active(false);
    }

    fn active(&self) -> &Tab { &self.tabs[self.selected] }

    fn pump(&mut self, messages: Vec<EngineEvent>) {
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
                    dirty |= self.profile.borrow_mut().visit(&tab.url, &tab.label());
                    if index == self.selected {
                        self.chrome.sync_address(tab);
                    }
                }
                EngineEvent::Title(_, title) => {
                    tab.title = title.unwrap_or_default();
                    // Update title without moving a background tab to the top of history.
                    dirty |= self.profile.borrow_mut().update_history_title(&tab.url, &tab.label());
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
        if self.private { return; }
        if self.can_save { self.writer.submit(&self.profile.borrow()); }
        else { self.notice = "Profile not written because it could not be loaded. See README.".into(); }
    }

    fn new_tab(&mut self) {
        if self.tabs.len() >= MAX_TABS { self.notice = "Tab limit reached".into(); return; }
        if self.context.make_current().is_err() { self.notice = "Could not activate OpenGL context".into(); return; }
        self.active().view.set_focused(false);
        self.active().view.hide();
        let size = self.window.inner_size();
        let size = PhysicalSize::new(size.width.max(1),size.height.max(1));
        let tab = Tab::new(&self.servo,&self.context,size,self.window.scale_factor() as f32,
            self.delegate.clone(),Url::parse(address::HOME).unwrap());
        tab.view.show();
        self.tabs.push(tab);
        self.selected = self.tabs.len()-1;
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
        self.active().view.set_focused(self.page_focus && self.window.has_focus());
    }

    fn navigate(&mut self, raw: &str) {
        let search = self.profile.borrow().settings.search;
        match address::resolve_with(raw, search) {
            Ok(url) => {
                let active = &mut self.tabs[self.selected];
                active.url = url.clone();
                active.title.clear();
                active.crash = None;
                active.ready = false;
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
            Command::PrivateWindow => {
                if let Err(error) = features::privacy::launch() { self.notice = format!("Could not launch private window: {error}"); }
            }
            Command::NewWindow => self.window_action = Some(windowing::Action::New),
            Command::BeginDrag(index) => self.dragged_tab = self.tabs.get(index).map(|t|t.view.id()),
            Command::Detach(index) => self.window_action = Some(windowing::Action::Detach(index)),
            Command::Select(index) if index < self.tabs.len() && index != self.selected => {
                self.active().view.set_focused(false);
                self.active().view.hide();
                self.selected = index;
                self.active().view.show();
                self.change_active(false);
            }
            Command::Close(index) if index < self.tabs.len() => {
                if self.tabs.len() == 1 { self.new_tab(); if self.tabs.len()==1 { return; } }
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
                if self.active().crash.is_some() {
                    let url = self.active().url.clone();
                    let size = self.window.inner_size();
                    let size = PhysicalSize::new(size.width.max(1),size.height.max(1));
                    if self.context.make_current().is_ok() {
                        let tab = Tab::new(&self.servo,&self.context,size,self.window.scale_factor() as f32,
                            self.delegate.clone(),url);
                        self.tabs[self.selected] = tab;
                        self.active().view.show();
                        self.change_active(false);
                    }
                } else { self.active().view.reload(); }
            }
            Command::Bookmark if !self.private => {
                let url = self.active().url.clone();
                let title = self.active().label();
                let dirty = self.profile.borrow_mut().toggle_bookmark(&url, &title);
                if dirty { self.save(); }
            }
            Command::Shelf(shelf) => {
                self.chrome.toggle_shelf(shelf);
                self.set_page_focus(false);
            }
            Command::RestartToUpdate => {
                if self.updates.borrow().ready.is_some() {
                    self.restart_for_update = true;
                }
            }
            Command::ToggleSettings => {
                self.chrome.toggle_settings();
                self.set_page_focus(false);
                self.mouse_left();
                self.gui.egui_ctx.memory_mut(|m| {
                    if let Some(id) = m.focused() { m.surrender_focus(id); }
                });
            }
            Command::Settings(mut settings) => {
                if self.private { settings.record_history = false; }
                self.profile.borrow_mut().settings = settings;
                self.save();
            }
            Command::RemoveHistory(url) => {
                if self.profile.borrow_mut().remove_history(&url) { self.save(); }
            }
            Command::ClearHistory => { self.profile.borrow_mut().history.clear(); self.save(); }
            Command::RemoveBookmark(url) => {
                self.profile.borrow_mut().bookmarks.retain(|site| site.url != url);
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
            commands = self.chrome.draw(root, &self.tabs, self.selected, &self.profile.borrow(), &self.notice, &self.updates.borrow(), self.private);
        });
        // Bind the OS window framebuffer (not a tab framebuffer) before egui.
        self.context.prepare_for_rendering();
        self.gui.paint(&self.window);
        self.context.present();
        // Apply commands only after the callbacks from this frame have finished:
        // closing a tab may destroy its framebuffer.
        for command in commands { self.command(command); }
        self.window.set_title(if self.private { "Luminary — Private window".into() } else { format!("{} — Luminary", self.active().label()) }.as_str());
    }

    fn page_point(&self) -> Option<DevicePoint> {
        let rect = self.chrome.viewport?;
        let mouse = self.mouse?;
        Some(DevicePoint::new(mouse.x - rect.min.x, mouse.y - rect.min.y))
    }

    fn over_page(&self) -> bool {
        !self.chrome.settings_open &&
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
        self.active().view.set_focused(focused && self.window.has_focus());
        if focused {
            self.gui.egui_ctx.memory_mut(|memory| {
                if let Some(id) = memory.focused() { memory.surrender_focus(id); }
            });
        }
    }

    fn shortcut(&mut self, key: KeyCode) -> bool {
        let command = if cfg!(target_os = "macos") { self.modifiers.super_key() } else { self.modifiers.control_key() };
        // Browser shortcuts cannot act on the page behind the settings modal.
        if self.chrome.settings_open {
            if command && key == KeyCode::Comma {
                self.command(Command::ToggleSettings);
                return true;
            }
            return false; // Escape and navigation keys belong to egui.
        }
        if command && self.modifiers.shift_key() && key == KeyCode::KeyN {
            self.command(Command::PrivateWindow);
            return true;
        }
        match (command, self.modifiers.alt_key(), key) {
            (true, _, KeyCode::KeyL) => {
                self.set_page_focus(false);
                self.chrome.focus_address = true;
                self.window.request_redraw();
            }
            (true, _, KeyCode::KeyT) => self.command(Command::NewTab),
            (true, _, KeyCode::KeyN) => self.command(Command::NewWindow),
            (true, _, KeyCode::KeyW) => self.command(Command::Close(self.selected)),
            (true, _, KeyCode::KeyR) | (_, _, KeyCode::F5) => self.command(Command::Reload),
            (true, _, KeyCode::KeyH) => self.command(Command::Shelf(chrome::Shelf::History)),
            (true, _, KeyCode::Comma) => self.command(Command::ToggleSettings),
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
                // The application activates and resizes this window's shared surface before dispatch.
                let _ = size;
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
                if state == ElementState::Released {
                    self.pressed.retain(|b| *b != button);
                    if button == MouseButton::Left && let Some(id) = self.dragged_tab.take() {
                        if windowing::outside(self.mouse,self.window.inner_size()) {
                            if let Some(index) = self.tabs.iter().position(|t| t.view.id() == id) {
                                self.window_action = Some(windowing::Action::Detach(index));
                            }
                        }
                    }
                }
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
                if !self.chrome.settings_open && self.page_focus && !toolbar_focused && !response.consumed && self.chrome.viewport.is_some() {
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

impl Browser {
    fn shutdown(&mut self) {
        if self.shut_down { return; }
        self.shut_down = true;
        self.gui.destroy();
        self.tabs.clear();
    }
}
