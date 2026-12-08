mod patch_api {
    pub mod config {
        pub use patch_hook_macros::ConfigValue;

        pub trait ConfigValue: Copy {
            fn encode(self) -> u32;
            fn decode(raw: u32) -> Option<Self>;
        }
    }
}

use patch_api::config::ConfigValue;

const STOCK_HZ: u32 = 48_000;

#[derive(Clone, Copy, Debug, PartialEq, ConfigValue)]
#[repr(u32)]
enum SampleRate {
    Hz48000 = STOCK_HZ,
    Hz44100 = 44_100,
}

#[test]
fn uses_explicit_values_and_rejects_unknown_encodings() {
    assert_eq!(SampleRate::Hz44100.encode(), 44_100);
    assert_eq!(SampleRate::Hz48000.encode(), 48_000);
    assert_eq!(SampleRate::decode(44_100), Some(SampleRate::Hz44100));
    assert_eq!(SampleRate::decode(48_000), Some(SampleRate::Hz48000));
    assert_eq!(SampleRate::decode(0), None);
    assert_eq!(SampleRate::decode(44_101), None);
}
