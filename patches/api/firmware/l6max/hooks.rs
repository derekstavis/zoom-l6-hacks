// Hookable L6max MAIN 1.10 function entries and loader metadata.

define_function_hooks! {
    dsp_live_frame_mixer {
        displaced_len: 10,
        guard_sha256: "f785c9f81202db27e3a055a9f96f22b531f193870867916f5f897fd099508c9d",
        continuation: AbsoluteLinear(crate::firmware::dsp_live_frame_mixer_runtime::ADDRESS),
        dynamic_dispatch: false,
    };
    dsp_live_ainr_veneer {
        displaced_len: 10,
        guard_sha256: "15e90d4a5ad98f574f192879d326db04051c2c6c76c1a69acc1eaa92e5aff3cf",
        continuation: AbsoluteTail,
        dynamic_dispatch: false,
    };
    fs_mount {
        displaced_len: 4,
        guard_sha256: "cfa045938b57940b57930f97cd7cdf3e1a8c3b1ddb72c2609b95b97c1b1921ed",
        continuation: Linear,
        dynamic_dispatch: false,
    };
    sys_main_startup_initialize {
        displaced_len: 4,
        guard_sha256: "07f4993f36ec2892ba7daa618956f411293bf2fc693e4a3a2aebb9abd0c2ea04",
        continuation: Linear,
        dynamic_dispatch: false,
    };
    midi_in {
        displaced_len: 4,
        guard_sha256: "ba42a0ffa6ad2f1fed1a57c4268d425270224d416926807254d0b9b20f921efc",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    mixer_apply_channel_parameter {
        displaced_len: 4,
        guard_sha256: "48117e0eeae09544e6701eda1b9d74942930a0abe6425b20b2152b34eb815c9f",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    dsp_stream_callback {
        displaced_len: 4,
        guard_sha256: "90d0f4dca8b9cfa14674e9ea1f57cd8990bc17f089a15557bb19199796fb4535",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    dsp_effect_processing_dispatch {
        displaced_len: 8,
        guard_sha256: "89573dba1a6d64bae13def4d8fb836dd6a62e2e808e1557583a43ab0e59d51b6",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    dsp_effect_workspace_clear {
        displaced_len: 4,
        guard_sha256: "76ec330a358f97b9b7c3a577a461f97ec7d7ef19b6bb25ea9d988c82a13d7b25",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    mixer_set_efx_type {
        displaced_len: 4,
        guard_sha256: "7eae2449bb96f680058601cdadbe8dc619abd27106ed2ebb7f3bdbdd7986df0e",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    mixer_apply_effect_type {
        displaced_len: 4,
        guard_sha256: "737d21ab96d81780dcfdb407fe8c753b445433b5edeb879afa1e28f29e847bbf",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    mixer_apply_effect_type_from_mixer {
        displaced_len: 4,
        guard_sha256: "156ea7cc34a56ce90c531f3788a6f02cab7ca5ce10fd09d004e65408d74ff599",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    rec_play_start_callback {
        displaced_len: 6,
        guard_sha256: "a8f15d4890025d07dcc510d06e44a592c054a41e28bb3ed1a68a79d1c915fde6",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    rec_play_stop_callback {
        displaced_len: 4,
        guard_sha256: "8171b1abec743fbec469239f56b25000f392712d4b58933e1cea2fff94726b2f",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    rec_start_callback {
        displaced_len: 6,
        guard_sha256: "f14800822781d0e786bb1629bd5b16bba41dfb32b77ff9e2a9e1c103689a737d",
        continuation: RelocatedBl,
        dynamic_dispatch: true,
    };
    rec_stop_callback {
        displaced_len: 4,
        guard_sha256: "8171b1abec743fbec469239f56b25000f392712d4b58933e1cea2fff94726b2f",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    panel_handle_main_button_event {
        displaced_len: 4,
        guard_sha256: "f1231a43486723ba9f8f321e7c7721e9cf5fab829d4319788572fe84e4bb067c",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    l6max_tap_press_handler {
        displaced_len: 4,
        guard_sha256: "2fbccadb605d6b64f6c861ee86093ac997c730539c2bc7e2b83d9e6a9dc150e2",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    l6max_panel_select_parameter_mode {
        displaced_len: 4,
        guard_sha256: "62298fb3842d96cf081ef787289cfff05489d6d382f442edcc38b0ee99a6b95f",
        continuation: PushCbz,
        dynamic_dispatch: true,
    };
    l6max_encoder_ring_pattern_apply {
        displaced_len: 4,
        guard_sha256: "90d0f4dca8b9cfa14674e9ea1f57cd8990bc17f089a15557bb19199796fb4535",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    midi_uart_rcv_msg_task {
        displaced_len: 4,
        guard_sha256: "a30a13e40c913a9c20c780f50b9e3c685038c53dca0f06a916ca7dad691d1a70",
        continuation: Linear,
        dynamic_dispatch: false,
    };
    menu_window_enter {
        displaced_len: 6,
        guard_sha256: "3f981f5fbcae31261277517379fddb40dff81ff1aaee572bbf1e09e33317ffbe",
        continuation: Linear,
        dynamic_dispatch: false,
    };
    usb_midi_queue_send {
        displaced_len: 4,
        guard_sha256: "f1231a43486723ba9f8f321e7c7721e9cf5fab829d4319788572fe84e4bb067c",
        continuation: Linear,
        dynamic_dispatch: true,
    };
    din_midi_queue_send {
        displaced_len: 4,
        guard_sha256: "f1231a43486723ba9f8f321e7c7721e9cf5fab829d4319788572fe84e4bb067c",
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
        guard_sha256: "ac5f9f404c185b63455840b694d263e74180288446f5119ac30114ee3b233e26",
        continuation: RelocatedBl,
        dynamic_dispatch: false,
    };
    mixer_apply_midi_parameter {
        displaced_len: 4,
        guard_sha256: "4c33d9a1dcec70399e1173a735e0dd3cb517f070d3404f0fdcad5df3b31a521f",
        continuation: Linear,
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
    cfg_autosave {
        displaced_len: 4,
        guard_sha256: "786310059ff15d98b8baca34aa01d418624572826d4de8f02f892a475ad2eac0",
        continuation: Linear,
        dynamic_dispatch: false,
    };
    gui_confirmation_draw {
        displaced_len: 4,
        guard_sha256: "d88b5c05c4bfbe559c824f2637a750b85bd65ba239167522cf718753c7f5f834",
        continuation: Linear,
        dynamic_dispatch: false,
    };
    cfg_runtime_init {
        displaced_len: 4,
        guard_sha256: "4c33d9a1dcec70399e1173a735e0dd3cb517f070d3404f0fdcad5df3b31a521f",
        continuation: Linear,
        dynamic_dispatch: false,
    };
    cfg_bank_load {
        displaced_len: 4,
        guard_sha256: "25ab4500d49822a9cbf8d068b2823a1f42f7f6b1ad4c6db6025e8b14eaad1b74",
        continuation: Linear,
        dynamic_dispatch: false,
    };
    cfg_write_bank {
        displaced_len: 4,
        guard_sha256: "90d0f4dca8b9cfa14674e9ea1f57cd8990bc17f089a15557bb19199796fb4535",
        continuation: Linear,
        dynamic_dispatch: false,
    };
    cfg_set_setup_required {
        displaced_len: 4,
        guard_sha256: "467a9877bfc912848d8c1b87c9dc53a4d6fb6fd5b437651d110b830e2a34adf9",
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
