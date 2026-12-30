// L6 MAIN 1.20 rec bindings.

#[allow(unused_imports)]
use super::*;

firmware_symbols! {
    /// Scans and validates candidate recorded WAV tracks.
    pub rec_scan_audio_track_files at 0x8000_3660;
    /// Handles the Play event.
    pub rec_play_handler at 0x8000_8b38;
    /// Recorder playback callback.
    pub rec_playback_callback at 0x8004_cf50;
}

firmware_functions! {
    /// RecPlayCtl `RecStart` callback.
    pub unsafe fn rec_start_callback() at 0x8004_d061;
    /// RecPlayCtl `RecStop` callback.
    pub unsafe fn rec_stop_callback(context: *mut u32) at 0x8004_d101;
}

firmware_variables! {
    pub rec_mode: RecMode, at 0x8046_5ebc;
    /// The take's folder, such as `A:\RECORDER\240101_000039`, as a
    /// NUL-terminated UTF-16 path; set before `rec_start_callback` runs.
    /// The routine that sets it stores a NUL in its last unit, 255.
    pub recording_date_directory: [u16; 256], at 0x804f_cf80;
    /// Key of the selected recording.
    pub rec_selected_key: [u8; 8], at 0x804f_d1a8;
    /// The Record lamp as level-meter record 0x15.
    pub rec_record_lamp: Lamp, at 0x8051_63c6;
}

firmware_symbols! {
    /// Sound-pad assignment worker that `l6_schedule_sound_pad_assignment`
    /// queues.
    pub sound_pad_assignment_worker at 0x8004_b360;
}

firmware_variables! {
    /// 1 while SD card reader mode is on.
    pub sd_card_reader_mode: u32, at 0x8033_0108;
    /// RecPlayCtl word read under the same semaphore as `rec_mode`.
    pub rec_play_ctl_word: u32, at 0x8046_5ec0;
    /// Signed recorder state byte the play-button path reads: the sound pad
    /// being sampled, or -1 for a recorder take or while idle.
    pub rec_state: i8, at 0x800e_2f00;
    /// The Play/Stop lamp as level-meter record 0x16.
    pub rec_playstop_lamp: Lamp, at 0x8051_63c8;
    /// The four sound-pad lamps, level-meter records 0x2c-0x2f.
    pub sound_pad_lamps: [Lamp; 4], at 0x8051_63f4;
}

firmware_functions! {
    /// Recorder WAV rate and recorder sample-based duration conversions.
    pub unsafe fn rec_file_rate() -> u32, at 0x8000_61e0;
    /// Native mixer rate consulted by the sound-pad and internal stream paths.
    pub unsafe fn pad_mixer_rate() -> u32, at 0x8000_5f40;
}

firmware_symbols! {
    /// Opens an assigned pad WAV and checks rate and format.
    pub pad_open_wave at 0x8000_93d0;
    /// Validates the file selected for a sound pad before assignment.
    pub pad_validate_wave at 0x8000_9698;
}

/// The recorder's state. A newtype: the firmware may store states this
/// API does not name.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RecMode(pub u32);

impl RecMode {
    pub const STOPPED: Self = Self(0);
    /// While a take records.
    pub const RECORDING: Self = Self(1);
    /// Once playback runs.
    pub const PLAYING: Self = Self(2);
}

/// A lamp, as its level-meter record holds it.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Lamp(pub u16);

impl Lamp {
    pub const OFF: Self = Self(0);
    /// Lit; the Record lamp while recording.
    pub const ON: Self = Self(16);
    /// The Record lamp and the sampled pad's lamp while a pad samples: lit,
    /// pulsing.
    pub const PULSING: Self = Self(0x0310);
}
/// When the real-time clock reads 2024-01-01 00:00:00, in guest time after
/// reset: a take started at 9.1 s is named `240101_000008` in QEMU.
pub const RTC_EPOCH_MS: u64 = 1000;
/// `rec_state` while no sound pad is being sampled.
pub const REC_STATE_IDLE: i8 = -1;

/// Recorder playback plays the project's MASTER.WAV this many dB from file
/// level, with MASTER at its centre: a 0.25 tone plays at -22.5 dB and a
/// take's -23.5 dB main mix at -34 dB, the levels the L6 recorder cases
/// expect of QEMU. Whether MASTER scales it is not observed.
pub const REC_PLAYBACK_DB: f32 = -10.5;

firmware_symbols! {
    // Hook sites: call instructions and points inside functions.
    /// The `pad_open_wave` instruction that loads a PCM file's rate.
    pub pad_open_wave_pcm_rate at 0x8000_94b0;
    /// The `pad_open_wave` instruction that loads a float file's rate.
    pub pad_open_wave_float_rate at 0x8000_94f8;
    /// The `pad_validate_wave` block that converts a file whose rate is not
    /// the native one, after the parser and format checks succeed.
    pub pad_validate_wave_rate at 0x8000_97d0;
    /// The point in `rec_scan_audio_track_files` that checks a track's rate.
    pub rec_scan_track_rate at 0x8000_3736;
}
