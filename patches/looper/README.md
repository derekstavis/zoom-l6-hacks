# L6max Looper UI preview

Try the controls for a live looper with up to four parts. The preview simulates recording, playback and overdubbing against the firmware clock. You can explore the audio and MIDI settings. The patch does not capture or play sound or MIDI.

**Works on** L6max MAIN 1.10 in the emulator. The local firmware build includes [Custom menus](../menu-loader/README.md). See [build and emulator instructions](docs/development.md).

![Annotated emulator mixer panel, with Scene A–D, the recorder controls, and the sound pads highlighted, showing a real Looper OLED frame](docs/images/mixer-panel.png)

## Start a loop

1. From the recorder home screen, press **MENU**. Select **Looper**, then press **Confirm/UNDO**. From the top item, **Up** wraps to Looper. When you reopen the stock menu, it can remember Looper as the selected item.
2. Press **REC** to begin the first phrase. Press **REC** again at the repeat point to begin simulated playback. The red Record and green Play/Stop lamps show the transport state.
3. Press **Play/Stop** to stop or restart from the beginning. During the first take, **Play/Stop** keeps the phrase and leaves it stopped.

![Empty Looper performance screen with REC Start and Part A selected](tests/emulator/references/empty.png)

A **part** is one independently recorded layer of the loop. Part A could be an audio drum rhythm and Part B a bass phrase played on a MIDI keyboard. The parts share one loop length and can be muted independently. Parts A–D start on mixer channels 1–4, respectively. The OLED shows each part in a column with its source and state. The highlighted letter marks the destination of the next take, and the bar shows where you are in the loop.

## Add a pass

While playing, press **REC**. **WAIT** means the pass will start on the next repeat. **DUB** means the pass is underway. The pass ends after one repeat, and playback continues.

| Screen | REC | Play/Stop |
| --- | --- | --- |
| **WAIT** | Cancel the queued pass | Cancel the queue and stop |
| **DUB** | Keep the addition and continue playback | Discard the unfinished addition and stop |

![The Looper performance screen during a simulated overdub](docs/images/dub.png)

When the transport shows **STOP** or **PLAY**, press **SCENE A**, **B**, **C**, or **D** to select where the next pass goes. You can also use the Scene buttons from Looper settings. During **WAIT** or **DUB**, pressing a different Scene shows **Finish pass first**. Press that Scene again after **PLAY** returns. The highlight shows the recording destination. The state in each column shows which parts are playing.

![Parts A and B are playing while empty Part C is selected for the next pass](docs/images/playing-selected-empty.png)

To build four layers, record the first phrase on A. During **PLAY**, press **SCENE B** and then **REC**. After **WAIT** and **DUB** finish and **PLAY** returns, repeat with **SCENE C**, then **SCENE D**.

![All four part columns show a take, with Part D selected](tests/emulator/references/four-parts.png)

To start a pass from the beginning with the loop stopped, press **REC**. You can also choose the part through **MENU → Record Part**. In that list, the check mark shows the current choice. Confirm returns to the performance screen.

![The native Record Part list with Part A checked](tests/emulator/references/record-part.png)

Select a part with its **SCENE** button, then press **Up** to mute or restore it. While playing, **MUTE>** marks a change that takes effect at the next repeat. Press **Up** again before the repeat to cancel. While stopped, the change is immediate. After muting a part, check the highlighted letter before pressing **REC**. Press the Scene for your intended recording destination if needed. An overdub unmutes its destination when the pass starts, even if you later discard the pass.

![MUTE> in Part D signals a mute or restore scheduled for the next repeat](docs/images/mute-pending.png)

![Part D is muted while the other parts remain ready](tests/emulator/references/mute-d.png)

Press **Confirm/UNDO** on the performance screen to undo the most recent completed pass. Press it again to redo. Undo and redo keep the current mute settings. Finishing a new pass replaces the previous undo. Undo is available after a queued or active pass ends.

## Set up a part

Press **MENU** on the performance screen. Looper settings uses the mixer’s standard list and scroll bar. Highlight **Setup A**, **Setup B**, **Setup C**, or **Setup D**, then press **Confirm**.

![Native Looper settings menu with Record Part, Setup A and Setup B](tests/emulator/references/menu.png)

- **Audio**. Open **Source** and choose **CH1** through **CH8**. Adjust **Level** to try the loop return setting from 0% to 100%.
- **MIDI**. Choose **MIDI** under **Source**. Press **MENU** to return to Setup. Use the **Input Port**, **Output Port**, and channel lists. Choose **Jack** for the physical MIDI connection, or **USB** for USB MIDI.
- **Confirm** selects the highlighted value. **MENU** takes you back one level. Stop playback before editing the source or MIDI routing. If opening **Source** shows **Cannot Use This Function!**, press **MENU** to dismiss the message and clear the part before changing its source.

![The native Source list with CH2 checked](docs/images/audio-source.png)
![Native Input Port list with a check mark on the selected MIDI port](docs/images/midi-port.png)

## Clear a part or exit

To clear a phrase, stop playback and select **Clear A?**, **Clear B?**, **Clear C?**, **Clear D?**, or **Clear All?** in Looper settings. The list opens on **Cancel**. Clearing the final part frees the loop length for the next phrase.

![The native Clear All list with the safe Cancel row highlighted](docs/images/clear.png)

Choose **MENU → Exit Looper? → Stop & Exit** to return to the recorder. **Stay** returns to the performance screen. The simulated parts stay in memory until power-off. The sound pads keep playing assigned samples in Looper mode. Scene A–D select Looper parts while it is open. Exit Looper to recall or save mixer scenes, or to use the stock recorder or **BOUNCE**.

![The native Exit Looper list with the safe Stay row highlighted](tests/emulator/references/exit.png)

The images are completed OLED frames captured from the patched emulator.
