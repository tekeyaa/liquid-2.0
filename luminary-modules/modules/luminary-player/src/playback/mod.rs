use std::path::PathBuf;
use crate::upscale::{Source, RenderStats, RtxScale, Size};

#[cfg(windows)]
pub mod mpv;

pub type SessionId = u64;

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Idle,
    Loading,
    Playing,
    Paused,
    Ended,
    Error(String),
}

#[derive(Clone, Debug)]
pub enum Action {
    /// Start an idle decoder and verify its IPC interface.
    Prepare,
    Open { path: PathBuf, volume: f64, muted: bool, repeat: bool },
    Stop,
    Pause(bool),
    Seek(f64),
    Volume(f64),
    Mute(bool),
    Repeat(bool),
    SetUpscale { enabled: bool, revision: u32 },
    UpscaleStats { revision: u32 },
    SetRtx { scale: Option<RtxScale>, revision: u32 },
}

#[derive(Clone, Debug)]
pub enum Update {
    Ready,
    Loaded,
    Paused(bool),
    Position(f64),
    Duration(Option<f64>),
    Volume(f64),
    Muted(bool),
    Buffering(bool),
    Ended,
    Failed(String),
    Warning(String),
    VideoSource(Option<Source>),
    VideoFps(Option<f64>),
    UpscaleApplied { revision: u32, enabled: bool, ok: bool },
    UpscaleStats { revision: u32, stats: Option<RenderStats> },
    UpscaleSuspended { revision: u32, ok: bool },
    RtxApplied { revision: u32, enabled: bool, ok: bool },
    RtxSuspended { revision: u32, ok: bool },
    NativeD3d11(bool),
    VideoOutput(Option<Size>),
    DroppedFrames(Option<u64>),
}

#[derive(Clone, Debug)]
pub struct Event {
    pub session: SessionId,
    pub update: Update,
}

/// Implementations enqueue commands without waiting on I/O; poll delivers engine events.
pub trait PlaybackPort {
    fn send(&mut self, session: SessionId, action: Action) -> Result<(), String>;
    fn poll(&mut self) -> Option<Event>;
}

#[derive(Clone, Debug)]
pub struct PlayerState {
    pub session: SessionId,
    pub phase: Phase,
    pub position: f64,
    pub duration: Option<f64>,
    pub volume: f64,
    pub muted: bool,
    pub repeat: bool,
    pub buffering: bool,
    pub warning: Option<String>,
    paused: bool,
}
impl Default for PlayerState {
    fn default() -> Self {
        Self { session: 0, phase: Phase::Idle, position: 0., duration: None,
            volume: 70., muted: false, repeat: false, buffering: false, warning: None, paused: false }
    }
}
impl PlayerState {
    pub fn begin(&mut self) -> SessionId {
        self.session = self.session.wrapping_add(1);
        self.phase = Phase::Loading;
        self.position = 0.;
        self.duration = None;
        self.buffering = false;
        self.warning = None;
        self.paused = false;
        self.session
    }
    pub fn stop(&mut self) {
        self.begin();
        self.phase = Phase::Idle;
    }
    pub fn active(&self) -> bool {
        matches!(self.phase, Phase::Playing | Phase::Paused)
    }
    pub fn apply(&mut self, event: Event) -> bool {
        if event.session != self.session || matches!(self.phase, Phase::Idle | Phase::Error(_) | Phase::Ended) {
            return false;
        }
        match event.update {
            Update::Loaded => self.phase = if self.paused { Phase::Paused } else { Phase::Playing },
            Update::Paused(p) => {
                self.paused = p;
                if self.active() { self.phase = if p { Phase::Paused } else { Phase::Playing }; }
            }
            Update::Position(p) if p.is_finite() => self.position = p.max(0.),
            Update::Duration(d) => self.duration = d.filter(|v| v.is_finite() && *v > 0.),
            Update::Volume(v) if v.is_finite() => self.volume = v.clamp(0., 100.),
            Update::Muted(m) => self.muted = m,
            Update::Buffering(b) => self.buffering = b,
            Update::Ended => { self.phase = Phase::Ended; self.buffering = false; }
            Update::Failed(e) => { self.phase = Phase::Error(e); self.buffering = false; }
            Update::Warning(e) => self.warning = Some(e),
            _ => {}
        }
        true
    }
}
