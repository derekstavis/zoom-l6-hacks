// L6max MAIN 1.10 DSP and effect callback bindings.

#[allow(unused_imports)]
use super::*;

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
/// The start of the descriptor an effect callback is given: only the fields
/// the stock callbacks were seen to use are named.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct EffectDescriptor {
    pub reserved_0: u32,
    /// A planar stereo buffer of `DSP_EFFECT_BLOCK_FRAMES` frames a plane.
    pub buffer: Ptr<f32>,
    pub reserved_8: [u32; 5],
    /// Where the control target's pointer is.
    pub control_link: Ptr<Ptr<u32>>,
    /// The control's per-frame source.
    pub control_source: Ptr<u32>,
}

const _: () = {
    use core::mem::offset_of;
    assert!(offset_of!(EffectDescriptor, buffer) == 4);
    assert!(offset_of!(EffectDescriptor, control_link) == 28);
    assert!(offset_of!(EffectDescriptor, control_source) == 32);
};

/// An effect callback, as `dsp_active_effect_callback` holds one.
pub type EffectCallback = unsafe extern "C" fn(context: *mut u8, descriptor: *mut EffectDescriptor);

/// A stored EFX type, as `mixer_efx_type` holds it and the mixer's effect
/// functions take it. A newtype rather than an enum: patches add their own.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EfxType(pub u32);

impl EfxType {
    pub const HALL: Self = Self(0);
    /// The stock callbacks of Room and Spring are the Room and Spring effects.
    pub const ROOM: Self = Self(1);
    pub const SPRING: Self = Self(2);
    /// The TAP button sets the TIME of Delay and Echo.
    pub const DELAY: Self = Self(3);
    pub const ECHO: Self = Self(4);
    /// EFX TYPE's first position, which has no parameters in the Effect
    /// Parameter menu; TAP starts and stops a lamp pattern on it.
    pub const FIRST_POSITION: Self = Self(5);
}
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
        effect_type: EfxType,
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
        effect_descriptor: *mut EffectDescriptor,
    ) at 0x8010_5928;

    /// Spring effect callback selected by L6max MAIN 1.10.
    pub unsafe fn dsp_spring_effect_callback(
        effect_context: *mut u8,
        effect_descriptor: *mut EffectDescriptor,
    ) at 0x8010_7090;
}

firmware_variables! {
    /// The effect callback the audio path calls for each block, which
    /// `dsp_stream_callback` refreshes for the selected effect type.
    pub mut dsp_active_effect_callback: Callback<EffectCallback>, at 0x202a_6f20;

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

firmware_functions! {
    /// The Room and Spring effect callbacks' copies in OCRAM, which
    /// `dsp_active_effect_callback` holds.
    pub unsafe fn dsp_room_effect_callback_runtime(
        effect_context: *mut u8,
        effect_descriptor: *mut EffectDescriptor,
    ) at 0x2028_0ab8;
    pub unsafe fn dsp_spring_effect_callback_runtime(
        effect_context: *mut u8,
        effect_descriptor: *mut EffectDescriptor,
    ) at 0x2028_2220;
    /// The copy of `dsp_live_frame_mixer` in OCRAM.
    pub unsafe fn dsp_live_frame_mixer_runtime() at 0x2022_76c0;
}

firmware_symbols! {
    pub audio_ring_consumer at 0x8001_49b0;
}
