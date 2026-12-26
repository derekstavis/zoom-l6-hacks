// L6max MAIN 1.10 DSP and effect callback bindings.

/// Size of the shared stock effect workspace in bytes.
pub const DSP_EFFECT_WORKSPACE_BYTES: usize = 0x000b_b800;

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
    /// Pre-fader input planes, observed at the entry to the live mixer.
    pub dsp_live_input_planes: [f32; 768], at 0x2000_e410;

    /// Adjacent left and right native-scale float planes, 64 frames each.
    pub mut dsp_live_ainr_planes: [f32; 128], at 0x2001_1010;

    /// Fixed shared DSP state region cleared and reused by the stock effect selector.
    /// Use `.address()` to access it in place; reading this variable would copy 768 KB.
    pub mut dsp_effect_workspace: [u8; DSP_EFFECT_WORKSPACE_BYTES], at 0x80d0_0000;
    /// The EQ coefficients the audio task applies between blocks, three `f32`;
    /// the identity filter at neutral.
    pub dsp_eq_coefficients: [f32; 3], at 0x2001_5588;
}

firmware_symbols! {
    /// Runtime address of the copied frame mixer entry.
    pub dsp_live_frame_mixer_runtime at 0x2022_76c0;
    pub audio_ring_consumer at 0x8001_49b0;
}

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
