# L6max Looper UI preview

Try the controls for a two-part live looper. The preview simulates recording, playback and overdubbing against the firmware clock. You can explore the audio and MIDI settings. The patch does not capture or play sound or MIDI.

**Works on** L6max MAIN 1.10 in the emulator. The local firmware build includes [Custom menus](../menu-loader/README.md). See [build and emulator instructions](docs/development.md).

![Annotated emulator mixer panel, with Scene A and B, the recorder controls, and the sound pads highlighted, showing a real Looper OLED frame](docs/images/mixer-panel.png)

## Start a loop

1. From the recorder home screen, press **MENU**. Select **Looper**, then press **Confirm/UNDO**. From the top item, **Up** wraps to Looper. When you reopen the stock menu, it can remember Looper as the selected item.
2. Press **REC** to begin the first phrase. Press **REC** again at the repeat point to begin simulated playback. The red Record and green Play/Stop lamps show the transport state.
3. Press **Play/Stop** to stop or restart from the beginning. During the first take, **Play/Stop** keeps the phrase and leaves it stopped.

![Empty Looper performance screen with REC Start and Part A selected](tests/emulator/references/empty.png)

A **part** is one independently recorded layer of the loop. Part A could be an audio drum rhythm and Part B a bass phrase played on a MIDI keyboard. Both parts repeat together and can be muted independently. Part A starts on channel 1 and Part B on channel 2. The arrow marks the destination of the next take, and the bar shows where you are in the loop.

## Add a pass

While playing, press **REC**. **WAIT** means the pass will start on the next repeat. **DUB** means the pass is underway. The pass ends after one repeat, and playback continues.

| Screen | REC | Play/Stop |
| --- | --- | --- |
| **WAIT** | Cancel the queued pass | Cancel the queue and stop |
| **DUB** | Keep the addition and continue playback | Discard the unfinished addition and stop |

![The Looper performance screen during a simulated overdub](docs/images/dub.png)

To choose where the next pass goes, press **SCENE A** or **SCENE B**. The arrow moves immediately. You can do this while stopped or playing, including from the Looper settings menu. A pass that is queued or in progress stays on the part you already chose.

![Part B selected with Scene B while the saved first take remains on Part A](tests/emulator/references/target-b.png)

To start a pass from the beginning with the loop stopped, press **REC**. You can also choose the part through **MENU → Record Part**. In that list, the check mark shows the current choice. Confirm returns to the performance screen.

![The native Record Part list with Part A checked](tests/emulator/references/record-part.png)

Press **Up** to mute or restore A and **Down** to mute or restore B. While playing, the change takes effect at the next repeat. Press the same button again before the repeat to cancel. While stopped, the change is immediate.

Press **Confirm/UNDO** on the performance screen to undo the most recent completed pass. Press it again to redo. Finishing a new pass replaces the previous undo. Undo is available after a queued or active pass ends.

## Set up a part

Press **MENU** on the performance screen. Looper settings uses the mixer’s standard list and scroll bar. Highlight **Setup A** or **Setup B**, then press **Confirm**.

![Native Looper settings menu with Record Part, Setup A and Setup B](tests/emulator/references/menu.png)

- **Audio**. Open **Source** and choose **CH1** through **CH8**. Adjust **Level** to try the loop return setting from 0% to 100%.
- **MIDI**. Choose **MIDI** under **Source**. Press **MENU** to return to Setup. Use the **Input Port**, **Output Port**, and channel lists. Choose **Jack** for the physical MIDI connection, or **USB** for USB MIDI.
- **Confirm** selects the highlighted value. **MENU** takes you back one level. Stop playback before editing the source or MIDI routing. If opening **Source** shows **Cannot Use This Function!**, press **MENU** to dismiss the message and clear the part before changing its source.

![The native Source list with CH2 checked](docs/images/audio-source.png)
![Native Input Port list with a check mark on the selected MIDI port](docs/images/midi-port.png)

## Clear a part or exit

To clear a phrase, stop playback and select **Clear A?**, **Clear B?**, or **Clear All?** in Looper settings. The list opens on **Cancel**. Clearing the final part frees the loop length for the next phrase.

![The native Clear All list with the safe Cancel row highlighted](docs/images/clear.png)

Choose **MENU → Exit Looper? → Stop & Exit** to return to the recorder. **Stay** returns to the performance screen. The simulated parts stay in memory until power-off. Stock sound-pad playback and Scenes C and D remain available in Looper mode. Scene A and B select parts while Looper is open. Exit Looper to recall or save those mixer scenes, or to use the stock recorder or **BOUNCE**.

![The native Exit Looper list with the safe Stay row highlighted](tests/emulator/references/exit.png)

The images are completed OLED frames captured from the patched emulator.
