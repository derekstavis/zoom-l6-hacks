//! The stock scatter loader reserves and clears this region at boot.
use core::sync::atomic::{
    AtomicU32,
    Ordering::{AcqRel, Acquire, Release},
};

use super::{PART_COUNT, audio::CAPACITY, midi::ClipEvent, project::MIDI_EVENT_LIMIT};

const BYTES: usize = 128 * 1024;

crate::static_buffers! {
    static MEDIA { bytes: BYTES, align: 16 }
}

// Keep the ring size fixed in samples so mono gets twice the capture time.
pub(super) const RING_SAMPLES: u32 = CAPACITY * 2;
pub(super) const OVERDUB_IO_FRAMES: u32 = 1024;
const _: () = assert!(RING_SAMPLES.is_power_of_two());
const CAPTURE_BYTES: usize = (RING_SAMPLES + OVERDUB_IO_FRAMES * 2) as usize * size_of::<f32>();
const CLIP_BYTES: usize = MIDI_EVENT_LIMIT as usize * size_of::<ClipEvent>();

// All four MIDI parts plus the pending replacement are the largest layout.
const _: () = assert!(CAPTURE_BYTES + (PART_COUNT + 1) * CLIP_BYTES <= BYTES);
const _: () = assert!(MIDI_EVENT_LIMIT as usize * size_of::<super::smf::Event>() <= CAPTURE_BYTES);
const _: () = assert!(CAPTURE_BYTES.is_multiple_of(align_of::<f32>()));
const _: () = assert!(BYTES.is_multiple_of(align_of::<ClipEvent>()));

pub(super) fn capture() -> *mut u8 {
    MEDIA.as_mut_ptr()
}

pub(super) fn write_buffer() -> *mut f32 {
    capture().cast::<f32>().wrapping_add(RING_SAMPLES as usize)
}

pub(super) fn pcm(offset_samples: usize) -> *mut f32 {
    MEDIA
        .as_mut_ptr()
        .wrapping_add(CAPTURE_BYTES)
        .cast::<f32>()
        .wrapping_add(offset_samples)
}

/// PCM grows up from capture scratch. Clip slots grow down from the end.
/// Reserve room for one replacement clip besides the configured MIDI parts.
pub(super) fn clip_slots(pcm_samples: usize, midi_parts: usize) -> Result<usize, ()> {
    let slots = if midi_parts == 0 { 0 } else { midi_parts + 1 };
    (midi_parts <= PART_COUNT
        && CAPTURE_BYTES + pcm_samples * size_of::<f32>() + slots * CLIP_BYTES <= BYTES)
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

    pub(super) fn events(&self) -> *mut ClipEvent {
        MEDIA
            .as_mut_ptr()
            .wrapping_add(MEDIA.len() - (self.0 + 1) * CLIP_BYTES)
            .cast()
    }
}

impl Drop for ClipSlot {
    fn drop(&mut self) {
        CLIP_IN_USE.fetch_and(!(1 << self.0), Release);
    }
}
