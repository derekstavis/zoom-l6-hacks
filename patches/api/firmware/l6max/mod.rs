// Shared typed firmware API for L6max MAIN 1.10 patches.

#[path = "../stored.rs"]
mod stored;
pub use stored::*;
mod fs;
pub use fs::*;
mod nor;
pub use nor::*;
mod cfg;
pub use cfg::*;
mod sys;
pub use sys::*;
mod boot;
pub use boot::*;
mod rtos;
pub use rtos::*;
mod midi;
pub use midi::*;
mod dsp;
pub use dsp::*;
mod mixer;
pub use mixer::*;
mod mixer_layout;
pub use mixer_layout::*;
mod rec;
pub use rec::*;
mod panel;
pub use panel::*;
mod gui;
pub use gui::*;
mod gui_layout;
pub use gui_layout::*;
mod menu;
pub use menu::*;
mod usb;
pub use usb::*;
mod usb_descriptors;
pub use usb_descriptors::*;
