//! Browser-independent player contract. No UI, decoder or operating system dependency.
pub mod playback;
pub mod queue;

mod sdk;
pub use sdk::Backend;

pub mod upscale;
