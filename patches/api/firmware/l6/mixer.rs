// L6 MAIN 1.20 mixer bindings.

firmware_functions! {
    pub unsafe fn mixer_get_eq_frequency(channel: u32, band: u32) -> u32, at 0x8000_6020;
    pub unsafe fn mixer_get_eq_gain(channel: u32, band: u32) -> u32, at 0x8000_6038;
    pub unsafe fn mixer_get_aux(channel: u32, bus: u32) -> u32, at 0x8000_6178;
    pub unsafe fn mixer_get_efx(channel: u32, bus: u32) -> u32, at 0x8000_5ff0;
    pub unsafe fn mixer_get_pan(channel: u32) -> u32, at 0x8000_60b8;
    pub unsafe fn mixer_get_level(channel: u32) -> u32, at 0x8000_5fd0;
    pub unsafe fn mixer_channel_index(channel: u32) -> u32, at 0x8004_1ff0;
}

firmware_symbols! {
    /// Mixer EQ setter; DIN class-2 groups 0, 2 and 3 reach it.
    pub mixer_set_eq at 0x8003_f958;
    /// Mixer setter DIN class-2 group 1 reaches.
    pub mixer_din_setter_1 at 0x8003_f890;
    /// Mixer setter DIN class-2 groups 4 and 5 reach.
    pub mixer_din_setter_4 at 0x8003_edb0;
    /// Mixer setter DIN class-2 group 6 reaches.
    pub mixer_din_setter_6 at 0x8003_f618;
    /// Mixer setter DIN class-2 group 7 reaches.
    pub mixer_din_setter_7 at 0x8003_f060;
    /// Mixer setter DIN class-2 group 8 reaches.
    pub mixer_din_setter_8 at 0x8003_efa8;
    /// Another mixer setter the DIN dispatch monitor counts.
    pub mixer_setter at 0x8003_ece0;
}

firmware_variables! {
    /// Mixer state, 0x7e bytes.
    pub mixer_state: u8, at 0x8032_ddca;
    /// Further mixer state, 6 bytes.
    pub mixer_state_tail: u8, at 0x8032_de9a;
}

firmware_functions! {
    /// Selects a stock audio PLL preset and runs the audio clock setup.
    pub unsafe fn native_audio_clock_select(hz: u32, mode: u32) at 0x8001_abe0;
}
