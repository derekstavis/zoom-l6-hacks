//! L6 and L6max firmware: update packages, and the GUI assets and startup
//! state the host emulator reads from a MAIN image.
//!
//! Keep the code that builds or reads packages in `package` and `update`:
//! the published patch accounting fingerprints those files alone, so other
//! tools here do not invalidate its measurements.
pub mod gui_assets;
mod package;
pub use package::*;
pub mod startup;
pub mod update;
