//! What the server drives: one model's device over time. Each model's device
//! answers the host's inputs and reports what the panel, the display, USB
//! and the MIDI jacks show.

use crate::audio_input::AudioInput;
use crate::device::{Carried, Output};
use crate::{Error, Machine};
use std::path::Path;

pub trait Hardware {
    fn model(&self) -> l6fw::Model;
    fn machine(&mut self) -> &mut Machine;
    fn now_ms(&self) -> u64;
    /// Run everything due up to `ms` and return what changed.
    fn advance(&mut self, ms: u64, input: &AudioInput) -> Result<Vec<Output>, Error>;
    /// The rate the audio clock runs at.
    fn audio_rate(&self) -> u32;
    fn powered_off(&self) -> bool;
    /// The main processor resets: what outlives it.
    fn reset(&mut self) -> Result<Carried, Error>;

    /// The host name of control `target`, the input protocol's id.
    fn control_name(&self, target: u32) -> Option<&'static str>;
    /// Whether button `target` exists on the panel's input, or else on
    /// MAIN's; the machine rejects any other.
    fn button_valid(&self, panel: bool, target: u32) -> bool {
        let _ = panel;
        self.control_name(target).is_some()
    }
    fn press(&mut self, control: &str) -> Result<(), Error>;
    fn release(&mut self, control: &str) -> Result<(), Error>;
    /// Encoder `channel` (zero-based) turns `steps` host encoder steps, as
    /// the input protocol carries them; each model's panel decides which
    /// way a positive step turns.
    fn turn(&mut self, channel: usize, steps: i32) -> Result<(), Error>;
    /// A MAIN knob's ADC reading.
    fn set_knob(&mut self, knob: usize, value: u16);
    /// The trace lines the panel's report of control `target`'s press or
    /// release gives, and the key state it leaves in memory.
    fn key_report(&mut self, target: u32, pressed: bool) -> Vec<String>;
    /// The trace lines the panel's report of one encoder detent gives.
    fn detent_report(&self, channel: usize, lower: bool) -> Vec<String>;

    fn midi_from_usb(&mut self, cable: u32, bytes: &[u8]) -> Result<(), Error>;
    fn midi_from_din(&mut self, bytes: &[u8]) -> Result<(), Error>;
    fn take_usb_midi(&mut self, most: usize) -> Vec<[u8; 4]>;
    fn take_din_midi(&mut self) -> Vec<u8>;

    fn usb_running(&self) -> bool;
    fn usb_card_reader(&self) -> Option<&Path>;
    fn usb_stereo_mix(&self) -> bool;
    fn usb_reset(&mut self);
    fn usb_host_connected(&mut self) -> Result<(), Error>;
    fn usb_set_interface(&mut self, interface: u8, alternate: u8);
    fn usb_clock_range(&mut self) -> Result<Vec<u8>, Error>;
    fn usb_clock_current(&mut self) -> Result<u32, Error>;
    fn usb_clock_select(&mut self, hz: u32) -> Result<bool, Error>;
    fn usb_burst(&mut self, sequence: u32, endpoints: u32, data: &[u8]) -> Result<(), i32>;

    fn eject_card(&mut self) -> Result<(), Error>;
    fn insert_card(&mut self, path: &Path) -> Result<(), Error>;

    /// Persist the NOR and RTC in state directory `directory`.
    fn persist_in(&mut self, directory: std::path::PathBuf);
    /// Write the main mix to `path` as QEMU's raw SAI capture.
    fn capture_to(&mut self, _path: &Path) -> Result<(), Error> {
        Ok(())
    }
    /// Log SAI1's sample counts as QEMU does with `L6_AUDIO_SAMPLE_TRACE`.
    fn trace_samples(&mut self) {}
}
