//! Recorder rate and native pad admission for the fixed-rate profile.
use super::NATIVE_HZ;
use super::firmware_bindings;
use crate::patch_api::{OffsetHookFrame, function_entry_hook, function_offset_hook};
use firmware_bindings::*;

mod hook_catalog {
    #[cfg(sd_l6)]
    define_function_hooks! {
        firmware_bindings;
            native_audio_clock_select {
                displaced_len: 6,
                guard_sha256: "0daca8cc1e99ac4b3769cbbf03b65d8a76c4ba6990d85226bafc0e1e3cd70540",
                continuation: Linear,
                dynamic_dispatch: false,
            };
            usb_start_initializer {
                displaced_len: 6,
                guard_sha256: "c491f9d0d5ade2131f039d6b654db2b0a00b4382a4f357bb9c7c0c09f1633d0a",
                continuation: RelocatedBl,
                dynamic_dispatch: false,
            };
        rec_file_rate {
            displaced_len: 4,
            guard_sha256: "2012734c285cdea1bba152de4512c43a38bf52b874c274379a5aff0b2cb7556c",
            continuation: Linear,
            dynamic_dispatch: false,
        };
        pad_mixer_rate {
            displaced_len: 4,
            guard_sha256: "2012734c285cdea1bba152de4512c43a38bf52b874c274379a5aff0b2cb7556c",
            continuation: Linear,
            dynamic_dispatch: false,
        };
        rec_scan_audio_track_files {
            displaced_len: 4,
            guard_sha256: "cfa045938b57940b57930f97cd7cdf3e1a8c3b1ddb72c2609b95b97c1b1921ed",
            continuation: Linear,
            dynamic_dispatch: false,
        };
        pad_open_wave {
            displaced_len: 4,
            guard_sha256: "0e4b5c54b92046f6e6029e62297a90d43bc7500861568003efeb4590ae3fd7af",
            continuation: Linear,
            dynamic_dispatch: false,
        };
        pad_validate_wave {
            displaced_len: 4,
            guard_sha256: "fac13c086c1fddb3d5789c3c3f74ee3bfd41f63d0113d8b3be045999cf939b0b",
            continuation: Linear,
            dynamic_dispatch: false,
        };
    }
    #[cfg(not(sd_l6))]
    define_function_hooks! {
        firmware_bindings;
            native_audio_clock_select {
                displaced_len: 6,
                guard_sha256: "0daca8cc1e99ac4b3769cbbf03b65d8a76c4ba6990d85226bafc0e1e3cd70540",
                continuation: Linear,
                dynamic_dispatch: false,
            };
            usb_start_initializer {
                displaced_len: 6,
                guard_sha256: "ac5f9f404c185b63455840b694d263e74180288446f5119ac30114ee3b233e26",
                continuation: RelocatedBl,
                dynamic_dispatch: false,
            };
        rec_file_rate {
            displaced_len: 4,
            guard_sha256: "2012734c285cdea1bba152de4512c43a38bf52b874c274379a5aff0b2cb7556c",
            continuation: Linear,
            dynamic_dispatch: false,
        };
        pad_mixer_rate {
            displaced_len: 4,
            guard_sha256: "2012734c285cdea1bba152de4512c43a38bf52b874c274379a5aff0b2cb7556c",
            continuation: Linear,
            dynamic_dispatch: false,
        };
        rec_set_source_format {
            displaced_len: 4,
            guard_sha256: "5464ab1e520782081974e172252ee2de268e873b709bb4ac70ca6b0e6ab9bfd5",
            continuation: Linear,
            dynamic_dispatch: false,
        };
        rec_scan_audio_track_files {
            displaced_len: 4,
            guard_sha256: "cfa045938b57940b57930f97cd7cdf3e1a8c3b1ddb72c2609b95b97c1b1921ed",
            continuation: Linear,
            dynamic_dispatch: false,
        };
        pad_open_wave {
            displaced_len: 4,
            guard_sha256: "0e4b5c54b92046f6e6029e62297a90d43bc7500861568003efeb4590ae3fd7af",
            continuation: Linear,
            dynamic_dispatch: false,
        };
        pad_validate_wave {
            displaced_len: 4,
            guard_sha256: "fac13c086c1fddb3d5789c3c3f74ee3bfd41f63d0113d8b3be045999cf939b0b",
            continuation: Linear,
            dynamic_dispatch: false,
        };
    }
}

// Both rate getters are a single MOVW followed by the stock return.
#[function_offset_hook(
    rec_file_rate,
    at = 0,
    displaced_len = 4,
    guard_sha256 = "2012734c285cdea1bba152de4512c43a38bf52b874c274379a5aff0b2cb7556c"
)]
unsafe fn native_recorded_file_rate(frame: &mut OffsetHookFrame) {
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
    frame.r0 = NATIVE_HZ;
    hook_done()
}

#[cfg(not(sd_l6))]
#[function_entry_hook(rec_set_source_format)]
unsafe fn native_recorder_source_format(_hz: u32, block: u32) {
    hook_continue(NATIVE_HZ, block)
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
    if frame.r0 != NATIVE_HZ {
        frame.r0 = 0;
    }
    hook_continue()
}
