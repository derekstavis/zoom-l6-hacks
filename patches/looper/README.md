# L6max Looper UI preview

Try the controls for a live looper with up to four parts. The preview simulates recording, playback and overdubbing against the firmware clock. You can explore the audio and MIDI settings. The patch does not capture or play sound or MIDI.

**Works on** L6max MAIN 1.10 in the emulator. The local firmware build includes [Custom menus](../menu-loader/README.md). See [build and emulator instructions](docs/development.md).

![Annotated emulator mixer panel, with Scene A–D, the recorder controls, and the sound pads highlighted, showing a real Looper OLED frame](docs/images/mixer-panel.png)

## Start a loop

1. From the recorder home screen, press **MENU**. Select **Looper**, then press **Confirm/UNDO**. From the top item, **Up** wraps to Looper. When you reopen the stock menu, it can remember Looper as the selected item.
2. **ARM A** means part A is ready to receive the next pass. Leave A armed for this example. If a different part is armed, press **Down** to move right or **Up** to move left until you see **ARM A**. The selection wraps at either end.
3. Press **REC** to begin the first phrase. Press **REC** again at the repeat point to begin simulated playback. The red Record and green Play/Stop lamps show the transport state.
4. Press **Play/Stop** to stop or restart from the beginning. During the first take, **Play/Stop** keeps the phrase and leaves it stopped.

![Empty Looper performance screen with Part A armed](tests/emulator/references/empty.png)

A **part** is one independently recorded layer of the loop. Part A could be an audio drum rhythm and Part B a bass phrase played on a MIDI keyboard. The parts share one loop length and can be muted independently. Parts A–D start on mixer channels 1–4, respectively. The OLED shows each part in a column with its source and state. The highlighted letter marks the destination of the next take. In the upper right, the play triangle means the loop is running and the stop square means it’s stopped. The bar above the four parts shows where you are in the loop.

## Add a pass

While playing, arm a part with **Up** or **Down**, then press **REC**. **WAIT B**, for example, means B will start recording at the next repeat. **DUB B** means B is recording. The pass ends after one repeat, and playback continues.

| Screen | REC | Play/Stop |
| --- | --- | --- |
| **WAIT** | Cancel the queued pass | Cancel the queue and stop |
| **DUB** | Keep the addition and continue playback | Discard the unfinished addition and stop |

You can arm the next part during **WAIT** or **DUB**. In the first screen below, the dashed line at the bottom of B’s column marks a queued pass. It becomes solid when **DUB B** starts. B still shows `--` because it has no completed take yet. C stays armed throughout. Press **REC** after the play triangle returns to queue C.

![Part B is queued while Part C is armed for the next pass](docs/images/queued.png)
![Part B is overdubbing while Part C is armed for the next pass](docs/images/dub.png)

### Practice building four layers

1. Start with A’s first phrase playing. Press **Down** to arm B, then press **REC** to queue it.
2. While **WAIT B** or **DUB B** is on screen, press **Down** to arm C. When the play triangle returns, press **REC** to queue C.
3. During **WAIT C** or **DUB C**, press **Down** to arm D. When the play triangle returns, press **REC** to queue D.
4. After D completes and the play triangle returns, press **Play/Stop**. All four columns should show **READY**.

![All four part columns show a take, with Part D selected](tests/emulator/references/four-parts.png)

To start a pass from the beginning with the loop stopped, press **REC**. You can also choose the part through **MENU → Record Part**. In that list, the check mark shows the current choice. Confirm returns to the performance screen.

![The native Record Part list with Part A checked](tests/emulator/references/record-part.png)

## Bring layers in and out

From the performance screen, tap **SCENE A–D** to mute or restore that part. During playback, the upcoming **MUTE** or **PLAY** label blinks inside four steady corners. At the next repeat, the corners disappear and the label stays visible. Tap the same Scene again to cancel, or press **Play/Stop** to cancel pending changes and stop. While stopped, the change is immediate. An empty part has nothing to mute. You can record or discard a pass on a muted part and it stays muted. Tap its Scene when you’re ready to hear it.

To try this after the four-layer exercise, leave D armed. Press **Play/Stop** to restart the loop, then tap **SCENE A**. A’s **MUTE** label blinks until the next repeat. D stays armed throughout.

![Corner marks bracket Part A’s MUTE label while its mute is pending](docs/images/mute-pending.png)

![Part A is now muted while Part D stays armed](docs/images/mute-applied.png)

Press **Confirm/UNDO** on the performance screen to undo the most recent completed pass. Press it again to redo. Undo and redo keep the current mute settings. Finishing a new pass replaces the previous undo. Undo is available after a queued or active pass ends.

## Set up a part

Stop playback before changing a part’s source or MIDI routing. Changing the source of a recorded part requires clearing its take. If **Source** shows **Cannot Use This Function!**, press **MENU** to dismiss the message.

Press **MENU** on the performance screen. Looper settings uses the mixer’s standard list and scroll bar. Highlight **Setup A**, **Setup B**, **Setup C**, or **Setup D**, then press **Confirm**.

![Native Looper settings menu with Record Part, Setup A and Setup B](tests/emulator/references/menu.png)

- **Audio**. Open **Source** and choose **CH1** through **CH8**. Adjust **Level** to try the loop return setting from 0% to 100%.
- **MIDI**. Choose **MIDI** under **Source**. Press **MENU** to return to Setup. Use the **Input Port**, **Output Port**, and channel lists. Choose **Jack** for the physical MIDI connection, or **USB** for USB MIDI.
- **Confirm** selects the highlighted value. **MENU** takes you back one level.

![The native Source list with CH2 checked](docs/images/audio-source.png)
![Native Input Port list with a check mark on the selected MIDI port](docs/images/midi-port.png)

## Clear a part or exit

To clear a phrase, stop playback and select **Clear A?**, **Clear B?**, **Clear C?**, **Clear D?**, or **Clear All?** in Looper settings. The list opens on **Cancel**. Clearing the final part frees the loop length for the next phrase.

![The native Clear All list with the safe Cancel row highlighted](docs/images/clear.png)

Choose **MENU → Exit Looper? → Stop & Exit** to return to the recorder. **Stay** returns to the performance screen. The simulated parts stay in memory until power-off. The sound pads keep playing assigned samples in Looper mode. Exit Looper to recall or save mixer scenes, or to use the stock recorder or **BOUNCE**.

![The native Exit Looper list with the safe Stay row highlighted](tests/emulator/references/exit.png)

The images are completed OLED frames captured from the patched emulator.
