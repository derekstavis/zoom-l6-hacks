//! Recorder rate and native pad admission for the fixed-rate profile.
use super::firmware_bindings;
use super::{NATIVE_HZ, uses_native_44k1};
use crate::patch_api::{OffsetHookFrame, function_entry_hook, function_offset_hook};
use firmware_bindings::*;

// Both rate getters are a single MOVW followed by the stock return.
#[function_offset_hook(
    rec_file_rate,
    at = 0,
    displaced_len = 4,
    guard_sha256 = "2012734c285cdea1bba152de4512c43a38bf52b874c274379a5aff0b2cb7556c"
)]
unsafe fn native_recorded_file_rate(frame: &mut OffsetHookFrame) {
    if !uses_native_44k1() {
        return hook_continue();
    }
    frame.r0 = NATIVE_HZ;
    hook_done()
}

#[function_offset_hook(
    pad_mixer_rate,
    at = 0,
    displaced_len = 4,
    guard_sha256 = "2012734c285cdea1bba152de4512c43a38bf52b874c274379a5aff0b2cb7556c"
)]
unsafe fn native_pad_mixer_rate(frame: &mut OffsetHookFrame) {
    if !uses_native_44k1() {
        return hook_continue();
    }
    frame.r0 = NATIVE_HZ;
    hook_done()
}

#[cfg(not(sd_l6))]
#[function_entry_hook(rec_set_source_format)]
unsafe fn native_recorder_source_format(hz: u32, block: u32) {
    hook_continue(if uses_native_44k1() { NATIVE_HZ } else { hz }, block)
}

#[cfg_attr(
    sd_l6,
    function_offset_hook(
        pad_open_wave,
        at = 0xe0,
        displaced_len = 4,
        guard_sha256 = "2012734c285cdea1bba152de4512c43a38bf52b874c274379a5aff0b2cb7556c"
    )
)]
#[cfg_attr(
    not(sd_l6),
    function_offset_hook(
        pad_open_wave,
        at = 0xe0,
        displaced_len = 4,
        guard_sha256 = "2012734c285cdea1bba152de4512c43a38bf52b874c274379a5aff0b2cb7556c"
    )
)]
unsafe fn pad_open_pcm_rate(frame: &mut OffsetHookFrame) {
    if !uses_native_44k1() {
        return hook_continue();
    }
    frame.r0 = NATIVE_HZ;
    hook_done()
}

#[cfg_attr(
    sd_l6,
    function_offset_hook(
        pad_open_wave,
        at = 0x128,
        displaced_len = 4,
        guard_sha256 = "31bc656a302163d6db565ee85853a9b6d517c4559f52047b8818776bc4f4be63"
    )
)]
#[cfg_attr(
    not(sd_l6),
    function_offset_hook(
        pad_open_wave,
        at = 0x128,
        displaced_len = 4,
        guard_sha256 = "31bc656a302163d6db565ee85853a9b6d517c4559f52047b8818776bc4f4be63"
    )
)]
unsafe fn pad_open_float_rate(frame: &mut OffsetHookFrame) {
    if !uses_native_44k1() {
        return hook_continue();
    }
    frame.r2 = NATIVE_HZ;
    hook_done()
}

#[cfg_attr(
    sd_l6,
    function_offset_hook(
        pad_validate_wave,
        at = 0x138,
        displaced_len = 12,
        guard_sha256 = "7e0108e0286d127aea4bb11019791b6e52a5de338aa9a7131fddb1a1962907e2"
    )
)]
#[cfg_attr(
    not(sd_l6),
    function_offset_hook(
        pad_validate_wave,
        at = 0x148,
        displaced_len = 12,
        guard_sha256 = "7e0108e0286d127aea4bb11019791b6e52a5de338aa9a7131fddb1a1962907e2"
    )
)]
unsafe fn pad_assignment_rate(frame: &mut OffsetHookFrame) {
    if !uses_native_44k1() {
        return hook_continue();
    }
    // This block runs only after the stock parser and format checks succeed.
    // Return the native rate's success code without entering file conversion.
    // Return the existing unsupported-rate code for everything else.
    frame.r0 = if frame.r1 == NATIVE_HZ { 0 } else { 5 };
    hook_done()
}

#[cfg_attr(
    sd_l6,
    function_offset_hook(
        rec_scan_audio_track_files,
        at = 0xd6,
        displaced_len = 10,
        guard_sha256 = "cae5d3265c2df2ae12a37c01af9db855a537084e259c6e31a67e9c198970c3c4"
    )
)]
#[cfg_attr(
    not(sd_l6),
    function_offset_hook(
        rec_scan_audio_track_files,
        at = 0xf8,
        displaced_len = 10,
        guard_sha256 = "7903f87a87e26002772ae623e2d0468b162f3e9429442fa4f92ec90b507690d2"
    )
)]
unsafe fn reject_non_native_recorder_track(frame: &mut OffsetHookFrame) {
    // The stock scanner rejects zero rates before publishing a track. Use
    // that path for a non-native track without modifying the WAV on disk.
    if uses_native_44k1() && frame.r0 != NATIVE_HZ {
        frame.r0 = 0;
    }
    hook_continue()
}
