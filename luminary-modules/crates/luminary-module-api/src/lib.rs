//! Shared Rust contract for trusted, compile-time Luminary modules.
#![forbid(unsafe_code)]

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub const API_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ModuleId(pub &'static str);

pub const VPN: ModuleId = ModuleId("luminary-vpn");
pub const PLAYER: ModuleId = ModuleId("luminary-player");
pub const ZAPRET: ModuleId = ModuleId("luminary-zapret");

/// Exclusive resource claims are coordinated by the host, not by web content.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExclusiveGroup {
    Network,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Descriptor {
    pub id: ModuleId,
    pub name: &'static str,
    pub available: bool,
    pub exclusive_group: Option<ExclusiveGroup>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModuleError {
    NotImplemented,
    Cancelled,
    /// Use a fixed, sanitized message; never include credentials or user URLs.
    Failed(&'static str),
}

pub type ModuleResult = Result<(), ModuleError>;

/// Cooperative cancellation of a pending start. Backend operations need deadlines
/// and must observe this token; a token cannot forcibly interrupt blocking I/O.
#[derive(Clone, Debug, Default)]
pub struct Cancellation(Arc<AtomicBool>);

impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// A module instance belongs to a dedicated host worker, never the UI thread.
/// start returns Ok only once the real service is ready.
/// stop must be idempotent and recover partial starts; Ok means resources are
/// actually released. On error the host reserves exclusive resources.
pub trait Module: Send + 'static {
    fn descriptor(&self) -> Descriptor;
    fn start(&mut self, cancellation: &Cancellation) -> ModuleResult;
    fn stop(&mut self) -> ModuleResult;
}
