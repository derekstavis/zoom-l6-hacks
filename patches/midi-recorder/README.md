# Record MIDI with takes

Save the MIDI that reaches your mixer while the recorder runs, next to the
take's audio files, so you can line up a performance's notes and mixer moves
with its recording in a DAW.

**Works on** L6 and L6max, built into the firmware or loaded from the SD
card.

## Use it

1. Record a take as usual with the recorder's **REC** button.
2. Play your MIDI gear, sequence from your computer, or work the mixer.
3. Stop the take. Next to its WAV files, the take's folder on the SD card
   now holds one MIDI file for each source that sent something:

   | L6max file | L6 file | What it holds |
   | --- | --- | --- |
   | `MIDI_IN_01.mid` | `MIDI_IN.MID` | Messages arriving at the **MIDI IN** jack |
   | `USB_MIDI_01.mid` | `USB_MIDI.MID` | Messages your computer sends to the mixer's MIDI port over USB |
   | `MIXER_01.mid` | `MIXER.MID` | The mixer's own moves, as the messages it sends ZOOM L6 Editor for them |

   The names follow the take's WAV files: numbered on L6max, as in
   `MASTER_01.wav`, and unnumbered on L6, as in `MASTER.WAV`.

A take with no MIDI gets no MIDI files. MIDI IN and mixer moves are recorded
without a computer connected.

## What the files contain

- Standard MIDI Files (format 0, one track), which every DAW opens.
- Note, Control Change, Program Change, pressure and pitch bend messages, on
  the channels they arrived on. MIDI clock, other system messages and SysEx
  are not saved.
- Timing that matches the recording: each file starts with the take and ends
  where its audio ends, so a file imported at the start of the take's audio
  puts every event where it happened. On L6 the timing comes from the mixer's
  clock rather than the recording itself, and can be a few milliseconds off. The files declare 120 BPM; a DAW shows
  them at that tempo unless you conform them to your project's.
- If MIDI arrives faster than the card can take it for a long time, the
  recorder keeps the audio and drops MIDI; the file then says how many
  messages were lost.

## Good to know

- On L6max, connecting a computer by USB shows a USB CABLE message. Wait for
  it to close before you start or stop a take: a button press while it shows
  is lost.
- Only recorder takes save MIDI: not playback, sampling a sound pad, or a
  bounce. On L6max a take added to a project after a bounce is numbered
  like its tracks, as in `MIDI_IN_02.mid` next to `TRACK01_02.wav`.
- Mixer moves are saved as the messages the mixer sends for them, so which
  moves appear follows the mixer's MIDI settings.

[Development notes](docs/development.md)
