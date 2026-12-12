// L6 MAIN 1.20 dsp bindings.

firmware_symbols! {
    pub sai1_rx_dma_callback at 0x8003_3b20;
    pub audio_input_block_semaphore_callback at 0x8001_84a8;
    pub audio_staging_ring_producer at 0x8001_2738;
    pub audio_process_block_consumer at 0x8001_0a48;
    pub dsp_stream_callback at 0x8005_1158;
}

firmware_variables! {
    /// The EQ coefficients the audio task applies between blocks, three `f32`;
    /// the identity filter at neutral.
    pub dsp_eq_coefficients: [f32; 3], at 0x2001_6510;
}
