//! Reserved implementation crate. No backend has been installed yet.
#![forbid(unsafe_code)]

use luminary_module_api::{
    Cancellation, Descriptor, Module, ModuleError, ModuleResult, PLAYER,
};

#[derive(Default)]
pub struct Backend;

impl Module for Backend {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: PLAYER,
            name: "Luminary Player",
            available: false,
            exclusive_group: None,
        }
    }

    fn start(&mut self, _cancellation: &Cancellation) -> ModuleResult {
        Err(ModuleError::NotImplemented)
    }

    fn stop(&mut self) -> ModuleResult {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_is_explicitly_unavailable() {
        let mut backend = Backend;
        assert!(!backend.descriptor().available);
        assert_eq!(
            backend.start(&Cancellation::default()),
            Err(ModuleError::NotImplemented)
        );
        assert_eq!(backend.stop(), Ok(()));
    }
}
