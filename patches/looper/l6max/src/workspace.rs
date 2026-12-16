//! The stock scatter loader reserves and clears this region at boot.
use core::sync::atomic::{
    AtomicU32,
    Ordering::{AcqRel, Acquire, Release},
};

use crate::{firmware::startup_high_zi_row, rust::workspace::startup_zero_fill};

use super::{PART_COUNT, audio::CAPACITY, project::MIDI_EVENT_LIMIT, smf::Event};

const ADDRESS: usize = 0x83be_4000;
const BYTES: usize = 128 * 1024;

#[used]
#[unsafe(link_section = ".patch_workspaces")]
static WORKSPACE: [u8; 76] = startup_zero_fill(
    startup_high_zi_row::ADDRESS as u32,
    ADDRESS as u32,
    BYTES as u32,
    b"2c6812a6ca5dad564692196cd1802a95881a8562a7c1761355ec97be8bfe7500",
);

pub(super) const OVERDUB_IO_FRAMES: u32 = 512;
const CAPTURE_BYTES: usize = ((CAPACITY + OVERDUB_IO_FRAMES) * 2) as usize * size_of::<f32>();
const CLIP_BYTES: usize = MIDI_EVENT_LIMIT as usize * size_of::<Event>();

const _: () = assert!(CAPTURE_BYTES <= BYTES);
const _: () = assert!(CLIP_BYTES <= CAPTURE_BYTES);
const _: () = assert!(ADDRESS.is_multiple_of(align_of::<Event>()));
const _: () = assert!(CAPTURE_BYTES.is_multiple_of(align_of::<f32>()));
const _: () = assert!(BYTES.is_multiple_of(align_of::<Event>()));

pub(super) fn capture() -> *mut u8 {
    ADDRESS as *mut u8
}

pub(super) fn pcm(offset_samples: usize) -> *mut f32 {
    ((ADDRESS + CAPTURE_BYTES) as *mut f32).wrapping_add(offset_samples)
}

/// PCM grows up from capture scratch. Clip slots grow down from the end.
/// Reserve room for one replacement clip besides the configured MIDI parts.
pub(super) fn clip_slots(pcm_samples: usize, midi_parts: usize) -> Result<usize, ()> {
    let slots = if midi_parts == 0 { 0 } else { midi_parts + 1 };
    (midi_parts <= PART_COUNT
        && CAPTURE_BYTES + pcm_samples * size_of::<f32>() + slots * CLIP_BYTES
            <= BYTES)
        .then_some(slots)
        .ok_or(())
}

#[unsafe(link_section = ".data.looper")]
static CLIP_IN_USE: AtomicU32 = AtomicU32::new(0);

pub(super) struct ClipSlot(usize);

impl ClipSlot {
    /// The storage worker is the only acquirer. The MIDI sender can release
    /// a slot after it stops reading that slot, even while the worker runs.
    pub(super) fn acquire(limit: usize) -> Result<Self, ()> {
        let free = !CLIP_IN_USE.load(Acquire) & ((1 << limit) - 1);
        if free == 0 {
            return Err(());
        }
        let index = free.trailing_zeros() as usize;
        CLIP_IN_USE.fetch_or(1 << index, AcqRel);
        Ok(Self(index))
    }

    pub(super) fn events(&self) -> *mut Event {
        (ADDRESS + BYTES - (self.0 + 1) * CLIP_BYTES)
            as *mut Event
    }
}

impl Drop for ClipSlot {
    fn drop(&mut self) {
        CLIP_IN_USE.fetch_and(!(1 << self.0), Release);
    }
}
