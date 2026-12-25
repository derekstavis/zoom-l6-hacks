// L6max MAIN 1.10 DSP and effect callback bindings.

/// Size of the shared stock effect workspace in bytes.
pub const DSP_EFFECT_WORKSPACE_BYTES: usize = 0x000b_b800;

/// Frames in one effect block. The effect callback's descriptor points at a
/// planar stereo `f32` buffer of two such planes: the mixed effect send in,
/// the wet signal out.
pub const DSP_EFFECT_BLOCK_FRAMES: usize = 64;
/// The live mixer's native float scale: a full-scale sample is 2^31.
pub const DSP_NATIVE_FULL_SCALE: f32 = 2_147_483_648.0;
/// `dsp_live_input_planes` holds one 64-frame plane per mixer strip, in
/// `MIXER_CHANNEL_INDEX` order: a stereo channel's left, then right.
pub const DSP_LIVE_INPUT_PLANES: usize = 12;
/// Effect descriptor offsets: the planar buffer pointer, the pointer to the
/// control target's pointer, and the per-frame control source.
pub const DSP_EFFECT_DESCRIPTOR_BUFFER: u32 = 4;
pub const DSP_EFFECT_DESCRIPTOR_CONTROL_LINK: u32 = 28;
pub const DSP_EFFECT_DESCRIPTOR_CONTROL_SOURCE: u32 = 32;
/// Stored EFX types whose stock callbacks are the Room and Spring effects.
pub const MIXER_EFX_TYPE_ROOM: u32 = 1;
pub const MIXER_EFX_TYPE_SPRING: u32 = 2;
/// Stored EFX types whose TIME the TAP button sets: Delay and Echo.
pub const MIXER_EFX_TYPE_DELAY: u32 = 3;
pub const MIXER_EFX_TYPE_ECHO: u32 = 4;
/// The stored EFX type of EFX TYPE's first position, which has no parameters
/// in the Effect Parameter menu; TAP starts and stops a lamp pattern on it.
pub const MIXER_EFX_TYPE_FIRST_POSITION: u32 = 5;
/// The index in `mixer_efx_params` of Delay's and Echo's TIME, in ms.
pub const MIXER_EFX_DELAY_TIME: u32 = 6;
pub const MIXER_EFX_ECHO_TIME: u32 = 8;
/// TIME in the factory settings, in ms.
pub const MIXER_EFX_TIME_DEFAULT_MS: u16 = 504;

firmware_functions! {
    /// Live frame mixer entry, copied to OCRAM during initialization.
    pub unsafe fn dsp_live_frame_mixer() at 0x800f_c108;

    /// Image veneer copied to OCRAM, where the live mixer calls the two
    /// in-place AINR planes. The hook continuation replays its stock tail.
    pub unsafe fn dsp_live_ainr_veneer(input: *mut f32, output: *mut f32, plane: u32) -> u32,
        at 0x8010_4de4;

    /// Dispatches effect processing through the relocated mixer effect selector.
    /// The last argument requests a refresh of the effect setup from the
    /// selected type's stored parameters.
    pub unsafe fn dsp_effect_processing_dispatch(
        bus: u32,
        effect_type: u32,
        parameter_0: u32,
        parameter_1: u32,
        refresh: u32,
    ) at 0x8000_3c58;

    /// Audio-path helper invoked before the active effect callback; it reads its stream state from globals.
    pub unsafe fn dsp_stream_callback() at 0x8006_6180;

    /// Clears the shared stock effect workspace before publishing an effect callback.
    pub unsafe fn dsp_effect_workspace_clear() at 0x8002_4678;

    /// Room effect callback selected by L6max MAIN 1.10.
    pub unsafe fn dsp_room_effect_callback(
        effect_context: *mut u8,
        effect_descriptor: *mut u8,
    ) at 0x8010_5928;

    /// Spring effect callback selected by L6max MAIN 1.10.
    pub unsafe fn dsp_spring_effect_callback(
        effect_context: *mut u8,
        effect_descriptor: *mut u8,
    ) at 0x8010_7090;
}

firmware_variables! {
    /// The effect callback the audio path calls for each block, which
    /// `dsp_stream_callback` refreshes for the selected effect type.
    pub mut dsp_active_effect_callback: u32, at 0x202a_6f20;

    /// Pre-fader input planes, observed at the entry to the live mixer.
    pub dsp_live_input_planes: [f32; 768], at 0x2000_e410;

    /// Adjacent left and right native-scale float planes, 64 frames each.
    pub mut dsp_live_ainr_planes: [f32; 128], at 0x2001_1010;

    /// Fixed shared DSP state region cleared and reused by the stock effect selector.
    /// Use `.address()` to access it in place; reading this variable would copy 768 KB.
    pub mut dsp_effect_workspace: [u8; DSP_EFFECT_WORKSPACE_BYTES], at 0x80d0_0000;
    /// Channel 1's HIGH shelf as the audio task applies it between blocks:
    /// three `f32` coefficients of a first-order shelf, unity at DC. Other
    /// bands and channels do not change it. Observed in QEMU.
    pub dsp_eq_coefficients: [f32; 3], at 0x2001_5588;
}

firmware_symbols! {
    /// Runtime (Thumb) addresses of the Room and Spring effect callbacks,
    /// copied to OCRAM, as `dsp_active_effect_callback` holds them.
    pub dsp_room_effect_callback_runtime at 0x2028_0ab9;
    pub dsp_spring_effect_callback_runtime at 0x2028_2221;
    /// Runtime address of the copied frame mixer entry.
    pub dsp_live_frame_mixer_runtime at 0x2022_76c0;
    pub audio_ring_consumer at 0x8001_49b0;
}
