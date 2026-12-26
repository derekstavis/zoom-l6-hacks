//! L6 and L6max firmware update packages.
//!
//! Keep the code that builds or reads packages in `package` and `update`:
//! the published patch accounting fingerprints those files alone, so other
//! tools here do not invalidate its measurements.
mod package;
pub use package::*;
pub mod update;
