use core::{
    ptr,
    sync::atomic::{Ordering, fence},
};

mod fir;
use fir::{Coefficients, History, MIXER_STEP, USB_STEP};

use super::firmware_bindings;
use crate::patch_api::{function_entry_hook, function_offset_hook};
use firmware_bindings::*;

// These static-only sites belong to this experiment. Keeping them local
// leaves the resident SD loader's dispatch catalog and payload unchanged.
mod hook_catalog {
    macro_rules! sites {
        ($init_guard:literal) => {
            define_function_hooks! {
                firmware_bindings;
                usb_start_initializer {
                    displaced_len: 6,
                    guard_sha256: $init_guard,
                    continuation: RelocatedBl,
                    dynamic_dispatch: false,
                };
                usb_capture_from_mixer {
                    displaced_len: 4,
                    guard_sha256: "90d0f4dca8b9cfa14674e9ea1f57cd8990bc17f089a15557bb19199796fb4535",
                    continuation: Linear,
                    dynamic_dispatch: false,
                };
                usb_playback_to_mixer {
                    displaced_len: 4,
                    guard_sha256: "0bf2f0f22f48d7b3a00d2ac4c72c695aabb41c89885b95b1acef3634c4f4f6db",
                    continuation: Linear,
                    dynamic_dispatch: false,
                };
            }
        };
    }
    #[cfg(sd_l6)]
    sites!("c491f9d0d5ade2131f039d6b654db2b0a00b4382a4f357bb9c7c0c09f1633d0a");
    #[cfg(not(sd_l6))]
    sites!("ac5f9f404c185b63455840b694d263e74180288446f5119ac30114ee3b233e26");
}

#[cfg(sd_l6)]
const CAPTURE_CHANNELS: usize = 12;
#[cfg(not(sd_l6))]
const CAPTURE_CHANNELS: usize = 14;
const PLAYBACK_CHANNELS: usize = 4;
const BLOCK: usize = 64;
const USB_HZ: u32 = 44_100;
const MIXER_HZ: u32 = 48_000;

#[repr(C)]
struct Converter {
    // First field lets the stock rate-list pointer also locate the state. The
    // USB control handler reads only these two immutable words.
    rates: [u32; 2],
    capture: Capture,
    playback: Playback,
    coefficients: Coefficients,
}

struct Capture {
    phase: usize,
    active: bool,
    history: History<CAPTURE_CHANNELS>,
    scratch: [f32; BLOCK * CAPTURE_CHANNELS],
}

struct Playback {
    phase: usize,
    history: History<PLAYBACK_CHANNELS>,
    pull: [f32; BLOCK * PLAYBACK_CHANNELS],
}

#[cfg_attr(
    sd_l6,
    function_offset_hook(
        usb_start_initializer,
        at = 6,
        displaced_len = 4,
        guard_sha256 = "a89ed90db0c23f45d06864d4c8ea2ae9e9371126ff31894029007c87c409f59f"
    )
)]
#[cfg_attr(
    not(sd_l6),
    function_offset_hook(
        usb_start_initializer,
        at = 6,
        displaced_len = 4,
        guard_sha256 = "c391ae5541cd5095c33e5c181a27bfea8c3d1bb17b111d7bc611f3117fd3acb4"
    )
)]
unsafe fn usb_prepare_converter() {
    // Called from USB initialization before the stack first serves requests.
    // The initialized firmware table restores the stock pointer on boot.
    // Keep the stock profile if allocation fails.
    unsafe {
        if usb_audio_clock_rates.read() == [1, usb_audio_stock_rates.address() as u32] {
            let raw = pvPortMalloc(size_of::<Converter>()).cast::<Converter>();
            if !raw.is_null() {
                ptr::write_bytes(raw, 0, 1);
                if (*raw).coefficients.decode() {
                    (*raw).rates = [MIXER_HZ, USB_HZ];
                    (*raw).playback.phase = MIXER_STEP;
                    fence(Ordering::Release);
                    usb_audio_clock_rates.write([2, raw as u32]);
                } else {
                    vPortFree(raw.cast());
                }
            }
        }
    }
    hook_continue()
}

unsafe fn converter() -> *mut Converter {
    let [count, list] = unsafe { usb_audio_clock_rates.read() };
    if count == 2 && list != 0 && list != usb_audio_stock_rates.address() as u32 {
        list as *mut Converter
    } else {
        ptr::null_mut()
    }
}

#[function_entry_hook(usb_capture_from_mixer)]
pub unsafe fn usb_capture_convert(input: *const f32, frames: usize) {
    unsafe {
        let raw = converter();
        if raw.is_null() {
            return hook_continue(input, frames);
        }
        let state = &mut (*raw).capture;
        if usb_audio_rate_hz.read() != USB_HZ || frames != BLOCK {
            state.active = false;
            return hook_continue(input, frames);
        }
        if !state.active {
            state.history.clear();
            state.phase = 0;
            state.active = true;
        }

        let mut produced = 0;
        for i in 0..frames {
            state.history.push(input.add(i * CAPTURE_CHANNELS));
            state.phase += USB_STEP;
            if state.phase >= MIXER_STEP {
                state.phase -= MIXER_STEP;
                state.history.capture(
                    &(*raw).coefficients,
                    state.phase,
                    state.scratch.as_mut_ptr().add(produced * CAPTURE_CHANNELS),
                );
                produced += 1;
            }
        }
        // Publish the 58 or 59 frames produced on this mixer callback.
        // Rebatching to 64 leaves the stock USB consumer a whole mixer
        // callback behind on some phases, where it can read stale frames.
        call_original!(usb_capture_from_mixer, state.scratch.as_ptr(), produced);
    }
    hook_done()
}

#[function_entry_hook(usb_playback_to_mixer)]
pub unsafe fn usb_playback_convert(output: *mut f32, frames: usize) {
    unsafe {
        let raw = converter();
        if raw.is_null() {
            return hook_continue(output, frames);
        }
        let state = &mut (*raw).playback;
        if usb_audio_rate_hz.read() != USB_HZ || frames != BLOCK {
            state.phase = MIXER_STEP;
            return hook_continue(output, frames);
        }
        if state.phase == MIXER_STEP {
            state.phase = 0;
            state.history.clear();
        }
        let needed = (state.phase + frames * USB_STEP) / MIXER_STEP;
        // An empty stock ring can leave output untouched.
        ptr::write_bytes(state.pull.as_mut_ptr(), 0, needed * PLAYBACK_CHANNELS);
        call_original!(usb_playback_to_mixer, state.pull.as_mut_ptr(), needed);

        let mut next = state.pull.as_ptr();
        for i in 0..frames {
            state.history.playback(
                &(*raw).coefficients,
                MIXER_STEP - state.phase,
                output.add(i * PLAYBACK_CHANNELS),
            );
            state.phase += USB_STEP;
            if state.phase >= MIXER_STEP {
                state.phase -= MIXER_STEP;
                state.history.push(next);
                next = next.add(PLAYBACK_CHANNELS);
            }
        }
    }
    hook_done()
}
