// These settings hooks are static only. Keep them out of the SD loader
// hook catalog so installing config-loader does not change its ABI.
define_function_hooks! {
    firmware_bindings;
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
}
