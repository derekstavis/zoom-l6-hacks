// Guarded native-rate hooks shared by the fixed and selectable L6max profiles.
macro_rules! l6max_native_rate_hooks {
    ($($extra:tt)*) => {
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
            $($extra)*
        }
    };
}
