# L6max Looper

The Looper records and plays up to four live audio or MIDI parts in a microSD project. The first phrase sets a common repeat length. Each Scene button mutes or restores its part. The default build is a UI preview that simulates the transport, and the optional SD build runs the live engine.

**Works on** L6max MAIN 1.10 at 48 kHz in the emulator. The local firmware build includes [Custom menus](../menu-loader/README.md). See [build and emulator instructions](docs/development.md).

![Annotated emulator mixer panel, with Scene A–D, the recorder controls, and the sound pads highlighted, showing a real Looper OLED frame](docs/images/mixer-panel.png)

## Record and reopen a take on microSD

Build with `--patch looper+sd-playback` and start the emulator with a writable card. Open **Menu → Looper** and leave Part A armed. Record from CH1, or choose another input under **Setup A → Source**. CH1–CH4 record mono and CH5–CH8 record stereo. For MIDI, choose **MIDI** and set the input port and channel, then set the port and channel for playback. Press **REC** and wait for the Record lamp before starting the phrase. The experimental build records a first take from 250 ms to 60 seconds.

- Press **Play/Stop** to save the take and stay stopped, or press **REC** to save and start repeating it.
- After **Take saved**, press **Play/Stop** to play. After a restart, reopen Looper and select the saved project before playing it.
- While playing, arm another part and press **REC** to queue a pass at the next repeat. Recording again on a part adds to its existing phrase. Wait for **Take saved** before queuing another pass.
- Tap a **SCENE** button to mute or restore the corresponding part at the next repeat. Adjust the playback level in that part’s **Setup**. Stop playback to save those changes, or choose **Project → Save Project** while stopped. Loud layers can clip when they play together. Lower their **Level** settings to leave room for the live inputs.
- Use **Confirm/UNDO** to undo or redo the latest pass in the current project session. During playback the change takes effect at a repeat after its save completes.

![Four audio parts playing from an SD project, with Part B muted and Part D armed](docs/images/sd-four-parts.png)

![Audio on Part A and MIDI on Part B playing together from a saved project](docs/images/mixed-playback.png)

### Switch projects

While stopped, tap **MENU → Project → Select Project**. Use **Up** and **Down** to browse and **Confirm** to select a project. Use **Next Page** or **Previous Page** when those rows appear. The performance screen briefly shows the project name and its saved parts are **READY** or **MUTE**. Press **Play/Stop** to hear it.

![Select Project menu with a saved project named Band Rehearsal](tests/emulator/references/project-picker.png)

Choose **MENU → Project → Create Empty** to start another project. Looper uses the mixer clock to name its folder on the card when you record the first take. The other projects remain available in **Select Project**.

On first entry, Looper uses `LOOPER/DEMO` as the default location for a first recording. If DEMO already has a saved project, use **Select Project** to load it before saving settings, clearing parts, or recording into it. **Play/Stop** also loads DEMO when it contains a take. To start another loop, choose **Create Empty**. You can follow the exercises below with the UI preview. [Build and emulator instructions](docs/development.md#sd-playback)

## Start a loop

1. From the recorder home screen, press **MENU**. Select **Looper**, then press **Confirm/UNDO**. From the top item, **Up** wraps to Looper. When you reopen the stock menu, it can remember Looper as the selected item.
2. The highlighted heading shows the armed part, which will receive the next pass. Leave A armed for this example. If a different part is armed, press **Down** to move right or **Up** to move left until A’s heading is highlighted. The selection wraps at either end.
3. Press **REC** to begin the first phrase. Press **REC** again at the repeat point to keep the phrase and start playback. The red Record and green Play/Stop lamps show the transport state.
4. Press **Play/Stop** to stop or restart from the beginning. During the first take, **Play/Stop** keeps the phrase and leaves it stopped.

![Empty Looper performance screen with Part A armed](tests/emulator/references/empty.png)

A **part** is one independently recorded layer of the loop. Part A could be an audio drum rhythm and Part B a bass phrase played on a MIDI keyboard. The parts share one loop length and can be muted independently. Parts A–D start on mixer channels 1–4, respectively. Each column shows the part’s source and current playback state. The top strip shows the transport icon, the progress bar, and an `MM:SS` clock. During the first take the clock counts up. During playback and overdubbing it resets at each repeat. Stopping returns it to `00:00`.

## Add a pass

While playing, arm a part with **Up** or **Down**, then press **REC**. **QUEUED** in B’s column means B will start recording at the next repeat. **OVERDUB** means the pass is underway. The pass ends after one repeat, and playback continues.

| Screen | REC | Play/Stop |
| --- | --- | --- |
| **QUEUED** | Cancel the queued pass | Cancel the queue and stop |
| **OVERDUB** | Keep the addition and continue playback | Discard the unfinished addition and stop |

You can arm the next part during **QUEUED** or **OVERDUB**. Below, B owns the current pass and C is armed for the next one. B shows **EMPTY** while queued because it has no completed take yet. During its overdub, its playback row is blank until the pass completes. Press **REC** after **OVERDUB** clears to queue C.

![Part B is queued while Part C is armed for the next pass](docs/images/queued.png)
![Part B is overdubbing while Part C is armed for the next pass](docs/images/dub.png)

### Practice building four layers

1. Start with A’s first phrase playing. Press **Down** to arm B, then press **REC** to queue it.
2. While B is queued or overdubbing, press **Down** to arm C. When B’s **OVERDUB** clears, press **REC** to queue C.
3. While C is queued or overdubbing, press **Down** to arm D. When C’s **OVERDUB** clears, press **REC** to queue D.
4. After D’s **OVERDUB** clears, press **Play/Stop**. All four columns should show **READY**.

![All four part columns show a take, with Part D selected](tests/emulator/references/four-parts.png)

To start a pass from the beginning with the loop stopped, press **REC**. You can also choose the part through **MENU → Record Part**. In that list, the check mark shows the current choice. Confirm returns to the performance screen.

![The native Record Part list with Part A checked](tests/emulator/references/record-part.png)

## Bring layers in and out

From the performance screen, tap **SCENE A–D** to mute or restore that part. During playback, **TO MUTE** or **TO PLAY** shows the upcoming change below the current playback state. At the next repeat, the current state updates and the upcoming change clears. Tap the same Scene again to cancel, or press **Play/Stop** to cancel pending changes and stop. While stopped, the change is immediate. An empty part has nothing to mute. You can record or discard a pass on a muted part and it stays muted. Tap its Scene when you’re ready to hear it.

To try this after the four-layer exercise, leave D armed. Press **Play/Stop** to restart the loop, then tap **SCENE A**. A shows **PLAY** and **TO MUTE** until the next repeat. D stays armed throughout.

![Part A shows PLAY and TO MUTE while its mute is pending](docs/images/mute-pending.png)

![Part A is now muted while Part D stays armed](docs/images/mute-applied.png)

Press **Confirm/UNDO** on the performance screen to undo the most recent completed pass. Press it again to redo. An outlined **UNDO** or **REDO** briefly appears in the affected layer’s column. Undo and redo keep the current mute settings. Finishing a new pass replaces the previous undo. Undo is available after a queued or active pass ends.

## Set up a part

Stop playback before changing a part’s source or MIDI routing. Changing the source of a recorded part requires clearing its take. If **Source** shows **Cannot Use This Function!**, press **MENU** to dismiss the message.

Hold **MENU** on the performance screen to open Setup for the armed part. For example, arm D and hold **MENU** until **Setup D** appears. A tap opens the main Looper settings list. From that list, highlight **Setup A**, **Setup B**, **Setup C**, or **Setup D**, then press **Confirm**.

![Setup D opened directly by holding MENU while D is armed](tests/emulator/references/setup-d-hold.png)

![Native Looper settings menu with Record Part, Setup A and Setup B](tests/emulator/references/menu.png)

- **Audio**. Open **Source** and choose **CH1** through **CH8**. Adjust **Level** to try the loop return setting from 0% to 100%.
- **MIDI**. Choose **MIDI** under **Source**. Press **MENU** to return to Setup. Use the **Input Port**, **Output Port**, and channel lists. Choose **Jack** for the physical MIDI connection, or **USB** for the MIDI IN/OUT port over USB. A MIDI part captures one input channel and can play on a different output channel. The Looper saves channel messages, including notes, control changes and pitch bend, with up to 1,024 messages in one part. An over-limit pass leaves the previous saved phrase available.
- **Confirm** selects the highlighted value. **MENU** takes you back one level.

![The native Source list with CH2 checked](docs/images/audio-source.png)
![Native Input Port list with a check mark on the selected MIDI port](docs/images/midi-port.png)

## Clear a part or exit

To clear a phrase, stop playback and select **Clear A?**, **Clear B?**, **Clear C?**, **Clear D?**, or **Clear All?** in Looper settings. The list opens on **Cancel**. Clearing the final part frees the loop length for the next phrase.

![The native Clear All list with the safe Cancel row highlighted](docs/images/clear.png)

Choose **MENU → Exit Looper? → Stop & Exit** to return to the recorder. **Stay** returns to the performance screen. The UI preview keeps its simulated parts in memory until power-off. The live build keeps saved parts on the card. The sound pads keep playing assigned samples in Looper mode. Exit Looper to recall or save mixer scenes, or to use the stock recorder or **BOUNCE**.

![The native Exit Looper list with the safe Stay row highlighted](tests/emulator/references/exit.png)

The images are completed OLED frames captured from the patched emulator.
