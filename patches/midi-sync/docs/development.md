# MIDI sync patch — development notes

[User guide](../README.md)

The patch provides separate profiles for L6 1.20 and L6max 1.10:

- [L6max](l6max.md): eight strips and six global settings.
- [L6](l6.md): six strips and nine mapped groups.

Each profile has its own payload, linker script, and CPU simulator. Its
firmware declarations and guarded entry site come from the matching
[shared firmware profile](../../api/README.md). The request predicate and volatile
message reader are shared in [`common/sync_request.rs`](../common/sync_request.rs).
The builder selects the profile from the firmware image.

## Validation

Use the profile-specific validation notes for the corresponding firmware and
CPU simulator. Emulator scenarios are listed in the repository's
[testing guide](../../../docs/development/testing.md); each result is scoped to its
firmware, fixture, and backend.
