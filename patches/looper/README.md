# L6max Looper

Build a loop from up to four parts of live audio, MIDI, or both. The first take sets the repeat length for all four parts.

## Install

Use the [patch catalog](https://l6-patches.stavis.me/patch/looper/) with a stock
L6max 1.10 update. Add Looper and download the patched firmware. Looper saves
its projects to the mixer’s microSD card. Keep the mixer’s native sample rate
at 48 kHz when using Looper.

## Controls

![Scene and recorder controls with Part B overdubbing on the display](docs/images/mixer-panel.svg)

## Record your first loop

### Open Looper and start a project

1. From the recorder home screen, press **MENU**, select **Looper**, and press **Confirm/UNDO**.
2. Choose **MENU → Project → Create Empty**. This starts a separate project and keeps existing projects on the card. The new folder is created when you record the first take. Back on the performance screen, leave A armed on **CH1**.

![Looper selected in the recorder menu](docs/images/open-looper.png)
![Create Empty selected in the Project menu](docs/images/create-empty.png)
![Empty Looper, with Part A armed on CH1](docs/images/first-loop.png)

### Record and play

1. Press **REC**. When the red Record lamp lights, play a phrase on CH1. The first take can be 250 ms to 60 s.
2. Press **REC** at the end of the phrase to keep it and start repeating. Wait for **PLAY**. To save and stay stopped, press **Play/Stop** instead and wait for **Take saved**.

![Part A recording the first take](docs/images/first-recording.png)
![Part A playing the first take](docs/images/first-play.png)
![Take saved and Part A ready after finishing with Play/Stop](docs/images/first-saved-stopped.png)

The MIDI and project examples follow **Band Rehearsal**, a saved loop with CH1 audio on A. The example adds MIDI on B, mutes it, then saves and reopens the project. The name appears in **Select Project** and for about one second above the progress bar after selection.

## Set up audio or MIDI

Arm the part and hold **MENU** to open its Setup. Stop playback before changing the source or MIDI routing. To change the source of a recorded part, clear its take first.

### Audio

Choose **Source → CH1–CH8**. CH1–CH4 record mono and CH5–CH8 record stereo. Capture is pre-fader. Use **Level** to adjust the part’s audio playback level.

![Audio Source with CH1 selected](docs/images/audio-source.png)
![Level showing the audio playback level](docs/images/audio-level.png)

### MIDI

To add MIDI to the first audio loop, stop, press **Down** to arm B, and hold **MENU**. Choose **Source → MIDI**, then press **MENU** to return to Setup.

![MIDI selected in the Source list for Part B](docs/images/source-midi.png)
![Setup B showing the MIDI input settings](docs/images/setup-b.png)

Set **Input Port**, **Input Channel**, **Output Port**, and **Output Channel**. **Jack** is the physical MIDI connection and **USB** is USB MIDI. Both routes default to Jack and channel 1. Return to the performance screen with B armed. Each MIDI part holds up to 1,024 messages across all its passes. A drum hit with a Note On and a Note Off uses two messages, so 512 such hits fill a part even before any controller changes. MIDI Clock does not count. Use a separate MIDI part for more hits or record a shorter phrase.

![Input Port offers Jack and USB](docs/images/midi-port.png)
![Input Channel set to channel 1](docs/images/midi-channel.png)
![Output Port and Output Channel farther down Setup B](docs/images/midi-output.png)

## Add a part or overdub

Press **Play/Stop** and wait for **PLAY** if the loop is stopped. Use **Up** or **Down** to arm a part, then press **REC**. In Band Rehearsal, start playing the MIDI phrase when B shows **OVERDUB**. A keeps playing CH1. An empty part gets its first take. Recording on a part that already plays adds to its phrase. **QUEUED** waits for the next repeat. **OVERDUB** records for one repeat, then saves the pass. Wait for **Take saved** before queuing again.

| Screen | REC | Play/Stop |
| --- | --- | --- |
| **QUEUED** | Cancel the queue and keep playing | Cancel the queue and stop |
| **OVERDUB** | Keep the addition so far | Discard the unfinished addition and stop |

You can arm a different part while a pass is queued or recording. The pass stays with the part that shows **QUEUED** or **OVERDUB**. Pressing **REC** with an existing loop stopped starts playback and queues a pass.

If you see **Save failed**, the new pass was not confirmed. A MIDI part over its message limit and an audio overdub that fills its recording buffer both show this message. If it appears just after **OVERDUB** starts on an audio part, note the card model, the input channel, and how long **OVERDUB** stayed on screen. See [diagnosing a failed take](docs/how-it-works.md#diagnosing-a-failed-take).

![B is queued for the next repeat while A plays CH1](docs/images/queued.png)
![B is recording its first MIDI pass while A plays CH1](docs/images/dub.png)
![Take saved confirms that B’s MIDI pass is ready and both parts are playing](docs/images/take-saved.png)

## Mute, undo, and redo

Tap **SCENE A–D** to mute or restore the corresponding part. While playing, **TO MUTE** or **TO PLAY** shows a change due at the next repeat. Tap again before the repeat to cancel. While stopped, mute changes take effect immediately.

![TO MUTE queues B to go silent at the next repeat](docs/images/mute-pending.png)
![TO PLAY queues the muted B to return at the next repeat](docs/images/restore-pending.png)

Press **Confirm/UNDO** on the performance screen to undo the latest saved pass. Press it again to redo. During playback, the change takes effect at a repeat and the affected part briefly shows **UNDO** or **REDO**. A new pass replaces that one step of history.

![UNDO confirms removal of the MIDI pass on B](docs/images/undo.png)
![REDO confirms restoration of the MIDI pass on B](docs/images/redo.png)

## Save and reopen

1. Finished takes save to the card. Press **Play/Stop** to stop and save playback changes. Use **MENU → Project → Save Project** to save edits you made while stopped.
2. While stopped, choose **MENU → Project → Select Project**. Browse with **Up** and **Down**, then press **Confirm/UNDO** to load the highlighted project. It opens stopped. Press **Play/Stop** to start from the beginning. Selecting another project resets undo history.

![Save Project selected in the Project menu](docs/images/save-project.png)
![Select Project showing Band Rehearsal](docs/images/project-picker.png)
![Band Rehearsal opens stopped with A ready and B still muted](docs/images/project-loaded.png)

## Clear a part or exit

### Clear a part

Stop, press **MENU**, and choose **Clear A?** through **Clear D?**, or **Clear All?**. Confirm **Clear** to remove the take from the loaded project and reset undo history. Clearing the last part lets the next take set a new loop length.

![Clear B opens with Cancel selected](docs/images/clear-b.png)
![Part B is empty after confirming Clear](docs/images/after-clear.png)

### Exit Looper

Save pending edits first, then choose **MENU → Exit Looper? → Stop & Exit**. Sound pads keep playing assigned samples in Looper. Mixer scene recall and BOUNCE are available again after exit.

![Exit Looper opens with Stay selected](docs/images/exit-looper.png)
![Back at the recorder home screen](docs/images/recorder-home.png)

If you skip **Create Empty**, Looper uses `LOOPER/DEMO` for the first recording on an empty card. If DEMO already contains a project, open it with **Select Project** or **Play/Stop** before editing it.

[How the patch works](docs/how-it-works.md)
