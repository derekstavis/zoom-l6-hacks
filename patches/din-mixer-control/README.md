# Mixer control over MIDI jack

Control your L6max from a MIDI controller or sequencer through its physical
MIDI IN jack, without a computer. This patch makes **Mixer Control via
MIDI** work on that jack as it already does over USB.

**Works on** L6max. The L6 already handles this with stock firmware and
does not need the patch.

## Use it

1. Connect your controller to the mixer's **MIDI IN** jack. The L6max uses
   a 3.5 mm TRS jack, not a round five-pin DIN socket.
2. Turn on **Menu → Mixer → Mixer Control via MIDI**, or enable the same
   setting in ZOOM L6 Editor.
3. Send Control Change (CC) messages on the mixer's configured MIDI channel.
   The mixer's existing CC assignments still apply.

This patch does not forward MIDI clock or other system messages to the mixer
controls.

[Development notes](docs/development.md)
