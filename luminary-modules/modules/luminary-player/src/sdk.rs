//! SDK lifecycle adapter. Native UI is a separate trusted process; no GUI on the SDK worker.
use luminary_module_api::{Cancellation, Descriptor, Module, ModuleError, ModuleResult, PLAYER};

#[cfg(windows)]
mod windows;

#[derive(Default)]
pub struct Backend {
    #[cfg(windows)]
    inner: windows::ProcessBackend,
}

// SDK 0.1.0 examples register the absent backend as a value.
// Keep source compatibility but make actual discovery explicit.
#[allow(non_upper_case_globals)]
pub const Backend: Backend = Backend {
    #[cfg(windows)]
    inner: windows::ProcessBackend::empty(),
};

impl Backend {
    /// Discover trusted binaries next to the host executable. Call off the UI thread;
    /// no process is launched. Missing installation is represented as Unavailable.
    pub fn discover() -> Self {
        #[cfg(windows)]
        { Self { inner: windows::ProcessBackend::discover() } }
        #[cfg(not(windows))]
        { Self::default() }
    }
}

impl Module for Backend {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: PLAYER,
            name: "Luminary Player",
            available: {
                #[cfg(windows)]
                { self.inner.available() }
                #[cfg(not(windows))]
                { false }
            },
            exclusive_group: None,
        }
    }

    fn start(&mut self, cancellation: &Cancellation) -> ModuleResult {
        if cancellation.is_cancelled() { return Err(ModuleError::Cancelled); }
        #[cfg(windows)]
        { self.inner.start(cancellation) }
        #[cfg(not(windows))]
        { Err(ModuleError::NotImplemented) }
    }

    fn stop(&mut self) -> ModuleResult {
        #[cfg(windows)]
        { self.inner.stop() }
        #[cfg(not(windows))]
        { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unconfigured_registration_is_safe_and_unavailable() {
        let mut backend = Backend::default();
        let d = backend.descriptor();
        assert_eq!(d.id, PLAYER);
        assert_eq!(d.name, "Luminary Player");
        assert_eq!(d.exclusive_group, None);
        assert!(!d.available);
        assert_eq!(backend.start(&Cancellation::default()), Err(ModuleError::NotImplemented));
        assert_eq!(backend.stop(), Ok(()));
        assert_eq!(backend.stop(), Ok(()));
    }
    #[test]
    fn cancelled_start_never_spawns() {
        let mut backend = Backend::default();
        let cancel = Cancellation::default();
        cancel.cancel();
        assert_eq!(backend.start(&cancel), Err(ModuleError::Cancelled));
    }
    #[test]
    fn sdk_legacy_value_remains_unavailable() {
        let backend = Backend;
        assert!(!backend.descriptor().available);
    }
}
