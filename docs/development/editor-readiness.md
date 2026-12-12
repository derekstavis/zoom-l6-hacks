# Editor readiness

Editor tests use model-specific startup evidence before starting the USB MIDI
session. Use the stock firmware for the model under test.
[Supported packages](../guides/firmware-packages.md)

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

Use `editor-pad-assignments` and `editor-pad-assignments-fresh` on both models.
Use `l6-editor-pad-playback` for playback through the L6 Editor session.
When changing readiness checks, preserve the protocol assertions and compare
runs with the same state, card, firmware, and backend.
[Editor connection sequence](../firmware/protocols/editor-midi.md#connection-sequence)
