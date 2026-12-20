// Servo embedding. Each tab owns an independent offscreen rendering context.
use std::{cell::RefCell, rc::Rc};
use euclid::Scale;
use servo::{
    EventLoopWaker, NavigationRequest, OffscreenRenderingContext, PermissionRequest,
    Servo, WebView, WebViewBuilder, WebViewDelegate, WebViewId, WindowRenderingContext,
};
use url::Url;
use winit::{dpi::PhysicalSize, event_loop::EventLoopProxy};
use crate::{address::HOME, AppEvent};

#[derive(Clone)]
pub struct Waker(pub EventLoopProxy<AppEvent>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> { Box::new(self.clone()) }
    fn wake(&self) { let _ = self.0.send_event(AppEvent::Wake); }
}

pub enum EngineEvent {
    Frame(WebViewId),
    Url(WebViewId, Url),
    Title(WebViewId, Option<String>),
    Crash(WebViewId, String),
    Closed(WebViewId),
}
impl EngineEvent {
    pub fn id(&self) -> WebViewId {
        match self { Self::Frame(id) | Self::Url(id,_) | Self::Title(id,_) | Self::Crash(id,_) | Self::Closed(id) => *id }
    }
}
pub type Events = Rc<RefCell<Vec<EngineEvent>>>;

pub struct Delegate {
    pub events: Events,
}

impl WebViewDelegate for Delegate {
    fn notify_new_frame_ready(&self, view: WebView) {
        self.events.borrow_mut().push(EngineEvent::Frame(view.id()));
    }
    fn notify_url_changed(&self, view: WebView, url: Url) {
        self.events.borrow_mut().push(EngineEvent::Url(view.id(), url));
    }
    fn notify_page_title_changed(&self, view: WebView, title: Option<String>) {
        self.events.borrow_mut().push(EngineEvent::Title(view.id(), title));
    }
    fn notify_crashed(&self, view: WebView, reason: String, _backtrace: Option<String>) {
        self.events.borrow_mut().push(EngineEvent::Crash(view.id(), reason));
    }
    fn notify_closed(&self, view: WebView) {
        self.events.borrow_mut().push(EngineEvent::Closed(view.id()));
    }
    fn request_permission(&self, _view: WebView, request: PermissionRequest) {
        // Deliberate default-deny until liquid has per-site permission UI.
        request.deny();
    }
    fn request_navigation(&self, _view: WebView, request: NavigationRequest) {
        // This is also called for inner frames; data/blob/about are needed by
        // real pages. File URLs and external OS protocol handlers are disallowed.
        if crate::address::is_http(&request.url) || request.url.as_str() == HOME || matches!(request.url.scheme(), "data" | "blob") {
            request.allow();
        } else {
            request.deny();
        }
    }
}

pub struct Tab {
    pub view: WebView,
    pub context: Rc<OffscreenRenderingContext>,
    pub url: Url,
    pub title: String,
    pub ready: bool,
    pub crash: Option<String>,
}

impl Tab {
    pub fn new(servo: &Servo, parent: &Rc<WindowRenderingContext>,
               size: PhysicalSize<u32>, scale: f32, delegate: Rc<Delegate>, url: Url) -> Self {
        let context = Rc::new(parent.offscreen_context(size));
        let view = WebViewBuilder::new(servo, context.clone())
            .url(url.clone())
            .delegate(delegate)
            .hidpi_scale_factor(Scale::new(scale))
            .build();
        Self { view, context, url, title: String::new(), ready: false, crash: None }
    }

    pub fn label(&self) -> String {
        if self.url.as_str() == HOME { "New tab".into() }
        else if !self.title.is_empty() { self.title.chars().take(512).collect() }
        else { self.url.host_str().unwrap_or(self.url.scheme()).to_owned() }
    }
}
