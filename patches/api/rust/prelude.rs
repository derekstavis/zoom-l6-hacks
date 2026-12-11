//! Shared imports for target patch modules.

pub use crate::firmware::*;
pub use super::file::File;
pub use super::sync::{Semaphore, critical_section, spawn_task};
pub use super::{
    OffsetHookFrame, function_call_post_hook, function_call_pre_hook, function_entry_hook,
    function_offset_hook,
};
