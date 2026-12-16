# L6max Looper

Build a loop from up to four parts of live audio, MIDI, or both. The first take sets the repeat length for all four parts.

**Availability.** The experimental live build, `looper+sd-playback`, runs at 48 kHz in the L6max MAIN 1.10 emulator with a writable microSD image. The `looper` build simulates the controls without recording or saving. The steps below use the live build. [Build and run in the emulator](docs/how-it-works.md#build-and-run-in-the-emulator)

## Record your first loop

1. From the recorder home screen, press **MENU**, select **Looper**, and press **Confirm/UNDO**.
2. In the live build, choose **MENU → Project → Create Empty** to start a new loop and keep any projects already on the card. When you return to the performance screen, the highlighted heading shows the armed part. Leave A armed on **CH1** for this take.
3. Press **REC**. When the red Record lamp lights, play a phrase on CH1. The first take can be 250 ms to 60 s.
4. At the end of the phrase, press **REC** to keep it and start repeating. Wait for **PLAY**. To keep the take and stay stopped, press **Play/Stop** instead and wait for **Take saved**.

![Empty Looper, with Part A armed on CH1](docs/images/first-loop.png)

The remaining screenshots follow **Band Rehearsal**, a saved loop with CH1 audio on A. The example adds MIDI on B, mutes it, then saves and reopens the project. The name appears in **Select Project** and for about one second above the progress bar after selection.

## Set up audio or MIDI

Arm the part and hold **MENU** to open its Setup. Stop playback before changing the source or MIDI routing. To change the source of a recorded part, clear its take first.

- **Audio.** Choose **Source → CH1–CH8**. CH1–CH4 record mono and CH5–CH8 record stereo. Capture is pre-fader. Use **Level** to adjust the part’s audio playback level.
- **MIDI.** To add MIDI to the first audio loop, stop, press **Down** to arm B, and hold **MENU**. Choose **Source → MIDI**, then press **MENU** to return to Setup. Set **Input Port**, **Input Channel**, **Output Port**, and **Output Channel**. **Jack** is the physical MIDI connection and **USB** is USB MIDI. Both routes default to Jack and channel 1. Return to the performance screen with B armed. Each MIDI part holds up to 1,024 messages across all its passes.

![Setup B after selecting MIDI, with the input port and channel settings visible](docs/images/setup-b.png)

## Add a part or overdub

Press **Play/Stop** and wait for **PLAY** if the loop is stopped. Use **Up** or **Down** to arm a part, then press **REC**. In Band Rehearsal, start playing the MIDI phrase when B shows **OVERDUB**. A keeps playing CH1. An empty part gets its first take. Recording on a part that already plays adds to its phrase. **QUEUED** waits for the next repeat. **OVERDUB** records for one repeat, then saves the pass. Wait for **Take saved** before queuing again.

| Screen | REC | Play/Stop |
| --- | --- | --- |
| **QUEUED** | Cancel the queue and keep playing | Cancel the queue and stop |
| **OVERDUB** | Keep the addition so far | Discard the unfinished addition and stop |

You can arm a different part while a pass is queued or recording. The pass stays with the part that shows **QUEUED** or **OVERDUB**. Pressing **REC** with an existing loop stopped starts playback and queues a pass.

![B is queued for the next repeat while A plays CH1](docs/images/queued.png)
![B is recording its first MIDI pass while A plays CH1](docs/images/dub.png)
![A and B are both playing after the MIDI pass is saved](docs/images/mixed-playback.png)

## Mute, undo, and redo

Tap **SCENE A–D** to mute or restore the corresponding part. While playing, **TO MUTE** or **TO PLAY** shows a change due at the next repeat. Tap again before the repeat to cancel. While stopped, mute changes take effect immediately.

Press **Confirm/UNDO** on the performance screen to undo the latest saved pass. Press it again to redo. During playback, the change takes effect at a repeat and the affected part briefly shows **UNDO** or **REDO**. A new pass replaces that one step of history.

![Part B still shows PLAY, with TO MUTE queued for the next repeat](docs/images/mute-pending.png)

## Save, reopen, or exit

- **Save.** Finished takes save to the card. Press **Play/Stop** to stop and save playback changes. Use **MENU → Project → Save Project** to save changes you made while stopped before switching projects or exiting.
- **Reopen.** While stopped, choose **MENU → Project → Select Project**. Browse with **Up** and **Down**, and press **Confirm/UNDO** to load a project. The project opens stopped. Press **Play/Stop** to start from the beginning. Selecting another project resets undo history.
- **Start fresh or clear.** **Create Empty** starts a separate project. Its folder is created when you record the first take. To erase a part from the loaded project, stop and choose **Clear A?** through **Clear D?**, or **Clear All?**. Clearing resets undo history. Clearing the last part lets the next take set a new loop length.
- **Exit.** Choose **MENU → Exit Looper? → Stop & Exit** to return to the recorder. Save pending edits first. Sound pads keep playing assigned samples in Looper. Mixer scene recall and BOUNCE are available again after exit.

![Select Project showing Band Rehearsal](docs/images/project-picker.png)
![Band Rehearsal opens stopped with A ready and B still muted](docs/images/project-loaded.png)

If you skip **Create Empty**, Looper uses `LOOPER/DEMO` for the first recording on an empty card. If DEMO already contains a project, open it with **Select Project** or **Play/Stop** before editing it.

[Panel button layout](docs/images/mixer-panel.png) · [How the patch works](docs/how-it-works.md)
