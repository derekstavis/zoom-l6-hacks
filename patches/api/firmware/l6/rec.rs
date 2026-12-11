// L6 MAIN 1.10 rec bindings.

firmware_symbols! {
    /// Scans and validates candidate recorded WAV tracks.
    pub rec_scan_audio_track_files at 0x8000_35d0;
    /// Handles the Play event.
    pub rec_play_handler at 0x8000_8a08;
    /// Recorder playback callback.
    pub rec_playback_callback at 0x8004_b890;
}

firmware_functions! {
    /// RecPlayCtl `RecStart` callback.
    pub unsafe fn rec_start_callback() at 0x8004_b9a1;
    /// RecPlayCtl `RecStop` callback.
    pub unsafe fn rec_stop_callback(context: *mut u32) at 0x8004_ba41;
}

firmware_variables! {
    pub rec_mode: u32, at 0x8057_8ebc;
    /// The take's folder, such as `A:\RECORDER\240101_000039`, as a
    /// NUL-terminated UTF-16 path; set before `rec_start_callback` runs.
    pub recording_date_directory: u16, at 0x8060_ff80;
    /// Eight-byte key of the selected recording.
    pub rec_selected_key: u8, at 0x8061_01a8;
    /// The Record lamp as level-meter record 0x15; 16 while recording.
    pub rec_record_lamp: u16, at 0x8062_93c6;
}

firmware_symbols! {
    /// Sound-pad assignment worker that `l6_schedule_sound_pad_assignment`
    /// queues.
    pub sound_pad_assignment_worker at 0x8004_9d60;
}

firmware_variables! {
    /// 1 while SD card reader mode is on.
    pub sd_card_reader_mode: u32, at 0x8044_3108;
    /// RecPlayCtl word read under the same semaphore as `rec_mode`.
    pub rec_play_ctl_word: u32, at 0x8057_8ec0;
    /// Signed recorder state byte the play-button path reads: the sound pad
    /// being sampled, or -1 for a recorder take or while idle.
    pub rec_state: i8, at 0x801f_5f00;
    /// The Play/Stop lamp as level-meter record 0x16.
    pub rec_playstop_lamp: u16, at 0x8062_93c8;
    /// The four sound-pad lamps, level-meter records 0x2c-0x2f.
    pub sound_pad_lamps: [u16; 4], at 0x8062_93f4;
}

firmware_functions! {
    /// Recorder WAV rate and recorder sample-based duration conversions.
    pub unsafe fn rec_file_rate() -> u32, at 0x8000_6150;
    /// Native mixer rate consulted by the sound-pad and internal stream paths.
    pub unsafe fn pad_mixer_rate() -> u32, at 0x8000_5eb0;
}

firmware_symbols! {
    /// Opens an assigned pad WAV and checks rate and format.
    pub pad_open_wave at 0x8000_92a0;
    /// Validates the file selected for a sound pad before assignment.
    pub pad_validate_wave at 0x8000_9568;
}
