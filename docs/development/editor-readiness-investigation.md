# Editor readiness

The current stock revisions are L6 1.20 and L6max 1.10. The Editor setup uses
model-specific startup evidence before attempting its complete USB MIDI
session.

- The prepared-state case waits for the model's boot-ready signal. A running USB
  controller establishes attach readiness. An identity reply establishes the
  first protocol step. The global settings response and application-version
  acknowledgement establish that the Editor session is usable.
- The fresh-state case exercises first-boot handling. L6 uses the panel sweep
  and startup-mode lamp. L6max checks the rendered Date/Time and Battery Type
  screens. Keep the measured L6 interval between its confirmation presses
  until a replacement predicate is verified on fresh state.
- Both cases assert file enumeration and pad assignment. The L6 playback case
  verifies SAI output from an Editor-assigned file. On-device L6max navigation
  has separate rendered-pixel checks.

On Capela the headless `editor-pad-assignments` and
`editor-pad-assignments-fresh` cases passed on both current stock packages,
and `l6-editor-pad-playback` passed on L6. Runner, firmware, and QEMU
identities are in [current readiness evidence](test-readiness-results.md).

Preserve the protocol assertions while changing readiness checks. Compare
the exact state and card fingerprints and keep the covered backend in the
result. See the [editor protocol](../firmware/protocols/editor-midi.md) for
the 1.20 version handshake.
