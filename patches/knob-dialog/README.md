# Knobs on display

See large, centered values as you turn a channel knob. The L6max briefly shows
EQ gain in dB, EQ frequency in Hz or kHz, level and send positions as
percentages, and pan as center, left, or right.

**Works on** L6max. The L6 has no display.

## Use it

On the recorder home screen, select a setting with the blue buttons and turn
a channel knob. The popup disappears about two seconds after you stop turning.
Menus and the Looper performance screen keep their own displays. After you
choose **Stop & Exit** in Looper, turn a knob on the home screen to see its value.

Level and send percentages show where the control is set. They are not
measurements of the signal level.

## Values received by MIDI

When knob-dialog is installed in firmware, the popup also appears when a
channel setting changes through **Mixer Control via MIDI**, for example from a
MIDI controller. It shows the same values as turning the knob.

With [Custom menus](../menu-loader/README.md) and
[Config loader](../config-loader/README.md) also installed, choose
**Menu → System → MIDI Knob Values → Hide** when a controller sends a steady
stream of changes, such as a modulated send, and the popup would stay open.
**Show** turns it back on. The choice is saved and starts as **Show**.
Knob-dialog loaded from the SD card shows panel knob turns only.

[Development notes](docs/development.md)
