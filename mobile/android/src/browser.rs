use crate::{address, chrome::{self, Command}, input, AppEvent};
use euclid::Scale;
use servo::{
    CompositionEvent, CompositionState, DevicePoint, EmbedderControl, EmbedderControlId,
    EventLoopWaker, ImeEvent, InputEvent, NavigationRequest, OffscreenRenderingContext,
    PermissionRequest, Preferences, RenderingContext, Servo, ServoBuilder, TouchEvent,
    TouchEventType, TouchId, TouchPointerType, WebView, WebViewBuilder, WebViewDelegate,
    WebViewId, WindowRenderingContext,
};
use std::{cell::RefCell, collections::HashMap, error::Error, path::PathBuf, rc::Rc};
use url::Url;
use winit::{
    dpi::PhysicalSize,
    event::{ElementState, Ime, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoopProxy},
    keyboard::{Key, ModifiersState, NamedKey},
    raw_window_handle::{HasDisplayHandle, HasWindowHandle},
    window::Window,
};

const MAX_TABS: usize = 12;

#[derive(Clone)]
struct Waker(EventLoopProxy<AppEvent>);
impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> { Box::new(self.clone()) }
    fn wake(&self) { let _ = self.0.send_event(AppEvent::Wake); }
}

enum Event {
    Frame(WebViewId),
    Url(WebViewId, Url),
    Title(WebViewId, String),
    Crash(WebViewId),
    Closed(WebViewId),
    Ime(WebViewId, EmbedderControlId),
    HideIme(WebViewId, EmbedderControlId),
}

#[derive(Default)]
struct Delegate(RefCell<Vec<Event>>);
impl WebViewDelegate for Delegate {
    fn notify_new_frame_ready(&self, view: WebView) {
        self.0.borrow_mut().push(Event::Frame(view.id()));
    }
    fn notify_url_changed(&self, view: WebView, url: Url) {
        self.0.borrow_mut().push(Event::Url(view.id(), url));
    }
    fn notify_page_title_changed(&self, view: WebView, title: Option<String>) {
        self.0.borrow_mut().push(Event::Title(view.id(), title.unwrap_or_default()));
    }
    fn notify_crashed(&self, view: WebView, _: String, _: Option<String>) {
        self.0.borrow_mut().push(Event::Crash(view.id()));
    }
    fn notify_closed(&self, view: WebView) {
        self.0.borrow_mut().push(Event::Closed(view.id()));
    }
    fn request_permission(&self, _: WebView, request: PermissionRequest) {
        request.deny();
    }
    fn request_navigation(&self, _: WebView, request: NavigationRequest) {
        if address::is_http(&request.url) || request.url.as_str() == address::HOME
            || matches!(request.url.scheme(), "data" | "blob") {
            request.allow();
        } else {
            request.deny();
        }
    }
    fn show_embedder_control(&self, view: WebView, control: EmbedderControl) {
        if let EmbedderControl::InputMethod(ime) = control {
            self.0.borrow_mut().push(Event::Ime(view.id(), ime.id()));
        }
    }
    fn hide_embedder_control(&self, view: WebView, id: EmbedderControlId) {
        self.0.borrow_mut().push(Event::HideIme(view.id(), id));
    }
}

pub(crate) struct Tab {
    pub view: WebView,
    pub context: Rc<OffscreenRenderingContext>,
    pub url: Url,
    pub title: String,
    pub ready: bool,
    pub crashed: bool,
}
impl Tab {
    pub fn label(&self) -> String {
        if self.url.as_str() == address::HOME { "New tab".into() }
        else if !self.title.is_empty() { self.title.chars().take(80).collect() }
        else { self.url.host_str().unwrap_or("Page").into() }
    }
}

pub(crate) struct Browser {
    pub window: Window,
    gui: egui_glow::EguiGlow,
    context: Rc<WindowRenderingContext>,
    servo: Servo,
    delegate: Rc<Delegate>,
    tabs: Vec<Tab>,
    selected: usize,
    chrome: chrome::Chrome,
    attached: bool,
    page_focus: bool,
    ime: Option<EmbedderControlId>,
    touches: HashMap<u64, DevicePoint>,
    modifiers: ModifiersState,
}

fn size(window: &Window) -> PhysicalSize<u32> {
    let s = window.inner_size();
    PhysicalSize::new(s.width.max(1), s.height.max(1))
}

impl Browser {
    pub fn new(el: &ActiveEventLoop, proxy: EventLoopProxy<AppEvent>, data_dir: PathBuf)
        -> Result<Self, Box<dyn Error>> {
        let window = el.create_window(Window::default_attributes().with_title("Luminary"))?;
        let context = Rc::new(WindowRenderingContext::new(
            el.display_handle()?, window.window_handle()?, size(&window)
        ).map_err(|e| std::io::Error::other(format!("{e:?}")))?);
        context.make_current().map_err(|e| std::io::Error::other(format!("{e:?}")))?;
        let mut prefs = Preferences::default();
        prefs.viewport_meta_enabled = true;
        let mut opts = servo::Opts::default();
        opts.config_dir = Some(data_dir);
        let servo = ServoBuilder::default().opts(opts).preferences(prefs)
            .event_loop_waker(Box::new(Waker(proxy.clone()))).build();
        let gui = egui_glow::EguiGlow::new(el, context.glow_gl_api(), None, None, false);
        chrome::style(&gui.egui_ctx);
        gui.egui_ctx.set_request_repaint_callback(move |_| { let _ = proxy.send_event(AppEvent::Wake); });
        let mut b = Self {
            window, gui, context, servo, delegate: Rc::new(Delegate::default()),
            tabs: vec![], selected: 0, chrome: Default::default(), attached: true,
            page_focus: false, ime: None, touches: HashMap::new(), modifiers: ModifiersState::empty(),
        };
        b.new_tab();
        b.window.request_redraw();
        log::info!("Mobile renderer ready");
        Ok(b)
    }

    fn tab(&self, url: Url) -> Tab {
        let context = Rc::new(self.context.offscreen_context(size(&self.window)));
        let view = WebViewBuilder::new(&self.servo, context.clone())
            .url(url.clone()).delegate(self.delegate.clone())
            .hidpi_scale_factor(Scale::new(self.window.scale_factor() as f32)).build();
        Tab { view, context, url, title: String::new(), ready: false, crashed: false }
    }

    fn new_tab(&mut self) {
        if self.tabs.len() >= MAX_TABS { return; }
        self.cancel_touches();
        self.unfocus();
        if let Some(tab) = self.tabs.get(self.selected) { tab.view.hide(); }
        let tab = self.tab(Url::parse(address::HOME).unwrap());
        self.tabs.push(tab);
        self.selected = self.tabs.len() - 1;
        self.tabs[self.selected].view.show();
        self.sync_address();
        #[cfg(feature = "smoke-test")]
        log::info!("SMOKE_TAB_COUNT_{}", self.tabs.len());
    }

    fn active(&self) -> &Tab { &self.tabs[self.selected] }

    fn sync_address(&mut self) {
        self.chrome.address = if self.active().url.as_str() == address::HOME {
            String::new()
        } else { self.active().url.to_string() };
        self.chrome.error.clear();
    }

    fn unfocus(&mut self) {
        self.page_focus = false;
        self.ime = None;
        self.window.set_ime_allowed(false);
        if let Some(tab) = self.tabs.get(self.selected) { tab.view.set_focused(false); }
    }

    fn cancel_touches(&mut self) {
        let touches = std::mem::take(&mut self.touches);
        if let Some(tab) = self.tabs.get(self.selected) {
            for (id, point) in touches {
                tab.view.notify_input_event(InputEvent::Touch(TouchEvent::new(
                    TouchEventType::Cancel, TouchId(id as i32), point.into(), TouchPointerType::Touch
                )));
            }
        }
    }

    fn change_tab(&mut self, index: usize) {
        if index >= self.tabs.len() || index == self.selected { return; }
        self.cancel_touches();
        self.unfocus();
        self.active().view.hide();
        self.selected = index;
        self.active().view.show();
        self.sync_address();
        #[cfg(feature = "smoke-test")]
        log::info!("SMOKE_SELECTED_TAB_{}", self.selected);
    }

    fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() { return; }
        if self.tabs.len() == 1 { self.new_tab(); }
        if self.selected == index {
            let other = if index == 0 { 1 } else { index - 1 };
            self.change_tab(other);
        }
        self.tabs.remove(index);
        if index < self.selected { self.selected -= 1; }
    }

    pub fn pump(&mut self) {
        if !self.attached { return; }
        if self.context.make_current().is_err() { return; }
        self.servo.spin_event_loop();
        let events = std::mem::take(&mut *self.delegate.0.borrow_mut());
        for event in events {
            let id = match &event {
                Event::Frame(id) | Event::Url(id, _) | Event::Title(id, _) | Event::Crash(id)
                    | Event::Closed(id) | Event::Ime(id, _) | Event::HideIme(id, _) => *id,
            };
            let Some(i) = self.tabs.iter().position(|tab| tab.view.id() == id) else { continue; };
            match event {
                Event::Frame(_) => { self.tabs[i].ready = true; },
                Event::Url(_, url) => {
                    #[cfg(feature = "smoke-test")]
                    match url.host_str() {
                        Some("example.com") => log::info!("SMOKE_URL_EXAMPLE_COM"),
                        Some("example.org") => log::info!("SMOKE_URL_EXAMPLE_ORG"),
                        _ => {}
                    }
                    self.tabs[i].url = url;
                    if i == self.selected && !self.chrome.editing { self.sync_address(); }
                }
                Event::Title(_, title) => {
                    #[cfg(feature = "smoke-test")]
                    if title == "Example Domain" {
                        match self.tabs[i].url.host_str() {
                            Some("example.com") => log::info!("SMOKE_HTTPS_EXAMPLE_COM"),
                            Some("example.org") => log::info!("SMOKE_HTTPS_EXAMPLE_ORG"),
                            _ => {}
                        }
                    }
                    self.tabs[i].title = title;
                }
                Event::Crash(_) | Event::Closed(_) => {
                    self.tabs[i].crashed = true;
                    if i == self.selected { self.unfocus(); }
                }
                Event::Ime(_, control) if i == self.selected && self.page_focus => {
                    self.ime = Some(control);
                    self.window.set_ime_allowed(true);
                }
                Event::HideIme(_, control) if i == self.selected && self.ime == Some(control) => {
                    self.ime = None;
                    self.window.set_ime_allowed(false);
                }
                _ => {}
            }
        }
        self.window.request_redraw();
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Navigate => match address::resolve(&self.chrome.address) {
                Ok(url) => {
                    self.unfocus();
                    if self.active().crashed {
                        let tab = self.tab(url);
                        self.tabs[self.selected] = tab;
                        self.active().view.show();
                    } else {
                        self.active().view.load(url);
                    }
                    self.chrome.editing = false;
                    self.chrome.error.clear();
                }
                Err(error) => self.chrome.error = error.into(),
            },
            Command::Back if self.active().view.can_go_back() => { self.active().view.go_back(1); },
            Command::Forward if self.active().view.can_go_forward() => { self.active().view.go_forward(1); },
            Command::Reload => {
                if self.active().crashed {
                    let tab = self.tab(self.active().url.clone());
                    self.tabs[self.selected] = tab;
                    self.active().view.show();
                } else { self.active().view.reload(); }
            }
            Command::New => self.new_tab(),
            Command::Select(i) => self.change_tab(i),
            Command::Close(i) => self.close_tab(i),
            _ => {}
        }
    }

    fn draw(&mut self) {
        if !self.attached || self.context.make_current().is_err() { return; }
        if self.window.inner_size().width == 0 || self.window.inner_size().height == 0 { return; }
        let mut commands = Vec::new();
        self.gui.run(&self.window, |root| {
            commands = self.chrome.draw(root, &self.tabs, self.selected, MAX_TABS);
        });
        self.context.prepare_for_rendering();
        self.gui.paint(&self.window);
        self.context.present();
        if self.page_focus && self.ime.is_some() && !self.chrome.editing {
            self.window.set_ime_allowed(true);
        }
        if self.chrome.editing {
            self.page_focus = false;
            self.active().view.set_focused(false);
            self.ime = None;
        }
        for command in commands { self.command(command); }
    }

    pub fn event(&mut self, event: WindowEvent) {
        if !self.attached { return; }
        if matches!(event, WindowEvent::RedrawRequested) { self.draw(); return; }
        let response = self.gui.on_window_event(&self.window, &event);
        if response.repaint { self.window.request_redraw(); }
        match event {
            WindowEvent::Resized(s) if s.width > 0 && s.height > 0 => {
                self.context.resize(s);
                self.window.request_redraw();
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::Touch(t) => {
                let viewport = self.chrome.viewport;
                let screen = egui::pos2(t.location.x as f32, t.location.y as f32);
                if t.phase == TouchPhase::Started {
                    if self.chrome.tabs_open || !viewport.is_some_and(|r| r.contains(screen)) 
                        || self.active().crashed { return; }
                    self.page_focus = true;
                    self.gui.egui_ctx.memory_mut(|m| {
                        if let Some(id) = m.focused() { m.surrender_focus(id); }
                    });
                    self.active().view.set_focused(true);
                    self.chrome.editing = false;
                } else if !self.touches.contains_key(&t.id) { return; }
                let Some(rect) = viewport else { self.cancel_touches(); return; };
                let point = DevicePoint::new(screen.x - rect.min.x, screen.y - rect.min.y);
                let kind = match t.phase {
                    TouchPhase::Started => TouchEventType::Down,
                    TouchPhase::Moved => TouchEventType::Move,
                    TouchPhase::Ended => TouchEventType::Up,
                    TouchPhase::Cancelled => TouchEventType::Cancel,
                };
                if matches!(t.phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                    self.touches.remove(&t.id);
                } else { self.touches.insert(t.id, point); }
                self.active().view.notify_input_event(InputEvent::Touch(TouchEvent::new(
                    kind, TouchId(t.id as i32), point.into(), TouchPointerType::Touch
                )));
                self.pump();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed && matches!(event.logical_key, Key::Named(NamedKey::GoBack | NamedKey::BrowserBack)) {
                    if self.chrome.tabs_open { self.chrome.tabs_open = false; }
                    else if self.active().view.can_go_back() { self.command(Command::Back); }
                } else if self.page_focus && !self.chrome.editing && !self.chrome.tabs_open && !response.consumed {
                    self.active().view.notify_input_event(InputEvent::Keyboard(input::keyboard(&event, self.modifiers)));
                }
                self.pump();
            }
            WindowEvent::Ime(Ime::Commit(data)) if self.page_focus && !self.chrome.editing => {
                self.active().view.notify_input_event(InputEvent::Ime(ImeEvent::Composition(
                    CompositionEvent { state: CompositionState::End, data }
                )));
                self.pump();
            }
            WindowEvent::Focused(false) => { self.cancel_touches(); self.unfocus(); }
            _ => {}
        }
    }

    pub fn suspend(&mut self) {
        if !self.attached { return; }
        self.cancel_touches();
        self.unfocus();
        if let Err(error) = self.context.take_window() { log::error!("Surface detach failed: {error:?}"); }
        self.attached = false;
    }

    pub fn resume(&mut self) -> Result<(), Box<dyn Error>> {
        if !self.attached {
            self.context.set_window(self.window.window_handle()?, size(&self.window))
                .map_err(|e| std::io::Error::other(format!("{e:?}")))?;
            self.attached = true;
            self.context.resize(size(&self.window));
        }
        self.pump();
        Ok(())
    }

    pub fn shutdown(&mut self) {
        if self.attached && self.context.make_current().is_ok() { self.gui.destroy(); }
        self.tabs.clear();
        self.servo.spin_event_loop();
    }
}
