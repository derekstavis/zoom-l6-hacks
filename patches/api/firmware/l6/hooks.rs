// Hookable L6 MAIN 1.20 function entries and loader metadata.

define_function_hooks! {
    fs_mount {
        displaced_len: 4,
        guard_sha256: "cfa045938b57940b57930f97cd7cdf3e1a8c3b1ddb72c2609b95b97c1b1921ed",
        continuation: Linear,
        dynamic_dispatch: false,
    };
    // `push {r7, lr}` and the `bl` after it.
    sys_l6_initialize_and_start_scheduler {
        displaced_len: 6,
        guard_sha256: "636678da09f27b02344ed40e40c39576748e14b46f617ee18d37f9dbdb2c8370",
        continuation: RelocatedBl,
        dynamic_dispatch: false,
    };
    midi_in {
        displaced_len: 4,
        guard_sha256: "25ab4500d49822a9cbf8d068b2823a1f42f7f6b1ad4c6db6025e8b14eaad1b74",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    rec_start_callback {
        displaced_len: 6,
        guard_sha256: "68f71b1f638b882e1c5eb1f9f8a832614a9d366d09c8c938e043db989ebf21a9",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    rec_stop_callback {
        displaced_len: 4,
        guard_sha256: "8171b1abec743fbec469239f56b25000f392712d4b58933e1cea2fff94726b2f",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    midi_send {
        displaced_len: 4,
        guard_sha256: "0bf2f0f22f48d7b3a00d2ac4c72c695aabb41c89885b95b1acef3634c4f4f6db",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    din_midi_queue_send {
        displaced_len: 4,
        guard_sha256: "0bf2f0f22f48d7b3a00d2ac4c72c695aabb41c89885b95b1acef3634c4f4f6db",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    usb_midi_endpoint_send {
        displaced_len: 4,
        guard_sha256: "90d0f4dca8b9cfa14674e9ea1f57cd8990bc17f089a15557bb19199796fb4535",
        continuation: Linear,
        dynamic_dispatch: true,
    };

    // Additional guarded entry windows for static patches.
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
