# Read mixer values over MIDI

Sync a MIDI controller to the mixer's current settings when it connects.
A motorized fader or an encoder ring can show where a control already is
without anyone having to move that control on the mixer first.

**Works on** L6 and L6max.

## Request the current settings

1. Enable **Mixer Control via MIDI** in ZOOM L6 Editor and check the mixer's
   MIDI channel and Control Change (CC) assignments.
2. Set the controller to send **CC 127** with a value of **64 or higher**
   on that channel. You can send it when the controller connects or assign
   it to a button.
3. Use the replies to update the controller. The patch uses the mixer's
   existing CC assignments and does not change ordinary MIDI controls.

On L6max, **System → Send MIDI State** does the same thing when
the [Custom menus](../menu-loader/README.md) patch is installed. To control an L6max
through the physical MIDI jack, see
[Mixer control over MIDI jack](../din-mixer-control/README.md).

L6 reports up to 54 mapped values. L6max reports up to 94, including global
switches. If a motorized controller echoes movements back to the mixer,
enable its feedback suppression to avoid a loop.

[Development notes](docs/development.md)
