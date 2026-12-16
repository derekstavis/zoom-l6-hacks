# L6max Looper audio and SD probe results

The first implementation probes used MAIN 1.10 and disposable firmware, state, and cards. The default Looper UI runs the simulated transport. The optional SD playback build uses the verified return path. [Stock audio design](stock-audio-design.md)

The earlier probes below used heap-backed rings. The [fixed workspace results](#fixed-media-workspace) record the current build separately.

## Audio boundary

- The instruction trace saw one mixer entry, one post-AINR return, and one output handoff per complete block in the observed run. At mixer entry, the sample planes start 16 bytes into the input workspace. They use float samples scaled by `2^31`. With CH1 and CH2 driven by separate sweeps and a CH1 fader change, dividing the captured values by `2^31` produced bit-for-bit matches with both stock mono WAVs across two aligned windows totaling 66,000 samples per channel. This probe establishes the mono path for those two channels and leaves stereo mapping and the remaining input channels open.
- In a separate trace, adding distinct left and right signals immediately after the second AINR call reached the stock output handoff. The test used normal stock monitoring and SUB routing. The return appeared on MASTER, MONITOR, and SUB-OUT TDM slots. The aligned CH1 and CH2 track samples still matched their input planes. USB routing, alternate output selections, effects and AINR states outside the fixture, physical hardware, and callback timing headroom remain to be checked. [Stock TDM slot mapping](https://github.com/derekstavis/zoom-l6max-research/blob/main/docs/firmware/model-subsystems.md#recorder-and-audio)

## Mono playback and SD read

A separate firmware diagnostic preserved both stock AINR calls and added one mono clip after the second call. It first ran from a baked fixture and then loaded the same 48 kHz float WAV from `LOOPER/PROBE/A.WAV`. The load ran in recorder task context for this test. It used the stock open, read, close, and allocator routines, checked the WAV header and byte counts, and published the buffer only once ready. The diagnostic used a fixed path and file shape to isolate SD I/O from project discovery and the eventual file format.

| Check | Observed result |
| --- | --- |
| SD load | 48,004 bytes of clip data loaded into a firmware-allocated buffer. |
| Reload | A fresh emulator reopened the clip from a copy of the prior run’s card and passed the same waveform check. The WAV bytes were identical in both card images. |
| Capture at repeat boundaries | 832,000 consecutive frames through 69 wraps of a 12,001-frame fixture, covering every offset in a 64-frame block. The TDM output matched the expected sequence to within 1.21 integer PCM counts after a fixed gain per lane. |
| Stop | The return was silent before and after its scheduled window in the otherwise silent fixture. |
| Truncated media | The worker rejected a WAV short by four frames, published zero bytes, and left the playback cursor at zero. The stock recording continued through its normal stop. |

The trace used plugin-enabled QEMU `da5354aa` and the firmware playback and SD probes used QEMU `592e8d42`. These are executable hash prefixes. The SD fixture and diagnostic MAIN hashes begin with `209d61ba` and `8f8bae2e`. The debugger and plugins establish observed behavior, not physical timing. In particular, the plugin-enabled build executed the diagnostic callback but did not retain its image-backed counter writes. The normal project QEMU build did retain the state and produced the verified audio.

## Recorder ownership

On the existing Looper build, holding **REC + Pad 1** on the Looper screen left the stock recorder stopped and its sampled-pad field unset. After **Stop & Exit** returned to the recorder, the same held chord selected Pad 1 and started the stock recorder. Static inspection shows that the stock pad gesture checks for recorder home before starting a new sample. Retain that stock gate for this gesture. Late queued commands and media-transfer transitions still need independent coverage.

## Integration boundary

The diagnostic replaced the revision-checked veneer copied into relocated audio code with an absolute jump and called the original AINR dispatcher. The diagnostic used the stock REC callback to run the preload experiment in task context. The [integrated SD build](development.md#sd-playback) instead uses a guarded absolute redirect and a dedicated worker. The emulator captured 880,000 consecutive frames across 73 complete repeats of the same 12,001-frame fixture. The output matched within 1.21 integer PCM counts after fitting a fixed gain per lane. An empty card produced zero nonzero output frames. The 32 KiB ring was released on Stop. The stock Quick Bounce and Real-Time Bounce scenarios passed with the playback hook installed and Looper idle.

A second trace compared the input workspace at the frame mixer entry and the post-AINR return. Across 5,615 paired blocks, all twelve planes matched in only 595 blocks. Use a separate capture tap at the frame mixer entry. In MAIN 1.10 its image entry is `0x800fc108`, copied to `0x202276c0`. The first ten bytes contain three complete PC-independent instructions, a register push, a stack adjustment, and a VFP register push. A capture hook at this entry would need to replay them and resume in the relocated code. The existing playback veneer has a different continuation because its displaced instructions already form a terminating absolute jump. A disposable entry hook replayed the mixer prologue and resumed at the relocated continuation. It copied 1,024 consecutive CH1 samples, all of which matched the corresponding stock recorder WAV samples after normalizing the firmware’s float scale.

The sections below document project listing, capture and manifest fallback. The later probes verify stereo channel mapping and the integrated audio and MIDI paths. [SD project design](projects-design.md)

## Live capture and reopen

The integrated entry hook recorded 120,320 CH1 frames on a blank card. The worker created the project directory using the same filesystem search and creation calls as the stock recorder. A fresh emulator reopened the card. Its output matched four complete repeats of the saved WAV within 2.05 integer PCM counts after the fixed gain on each output lane.

Recording a second generation left the first WAV byte-for-byte intact. On a disposable copy, corrupting the second generation's manifest caused a fresh emulator to load the first take. Its output matched three complete repeats within the same error. Filesystem durability during a power cut remains unverified.

Quick Bounce and Real-Time Bounce also passed with both Looper audio hooks installed and Looper idle.

## Named projects

The emulator's native picker displayed the long folder name **Band Rehearsal**. In the focused case, Looper played that project's 500 Hz fixture, created a new timestamped folder, recorded 98,176 frames of an 800 Hz input, and switched back to the original project. Comparing the card images showed that the original manifest and WAV were byte-for-byte unchanged. A separate card with eleven saved projects exercised **Next Page** and **Previous Page** through the same native menu. Repeating the project workflow with a stock Recorder project on the card preserved its ten files byte-for-byte. A fresh emulator played the stock project's 440 Hz test tone from that card. A separate run reserved the expected timestamp in advance and created a new folder with the `_02` suffix. The heap had 154,576 bytes free before opening the picker, 146,112 bytes after spawning the worker, and 113,328 bytes during playback and capture. Saving returned it to 146,112 bytes.

## Four-channel input mapping

A stock-recorder trace with distinct signals on CH1 through CH4 matched the first four pre-fader input planes to the respective mono recorder tracks. After normalization, the first 69,633 frames of each WAV matched its plane sample for sample. The files finalized with about 70,000 frames, below the scenario's default minimum-duration check. The sample comparison establishes the input mapping for those four channels during this run.

## Four-part playback

A disposable project captured separate 400, 600, 800 and 1,000 Hz input tones in Parts A–D. The four mono WAVs each held 95,808 frames. All four tones appeared together on the mixer’s digital output. Muting B removed the 600 Hz tone while the other three played. A fresh emulator reopened the same card with B muted. Tapping Scene B brought its tone back.

A separate stock trace drove each side of CH5–CH8 with a distinct sweep. After dividing the mixer-entry floats by `2^31`, planes 4/5, 6/7, 8/9 and 10/11 matched the left/right channels of stock tracks 5–8 respectively. Each of the eight streams matched for 106,305 consecutive frames, starting at frame 384 in the saved WAV. This establishes the pre-fader stereo input mapping for the Looper capture hook.

The integrated stereo case recorded asymmetric CH5 levels and preserved their left/right separation at the mixer output. An overdub increased both by 6 dB, and a fresh emulator reproduced the resulting levels from the saved project.

A separate session recorded Parts A–D from CH5–CH8. Each saved WAV held 90,432 stereo frames. All eight distinct test tones reached their respective mixer output sides. A fresh emulator reopened Part B muted and restored both of its tones when Scene B was tapped.

## Live MIDI and mixed projects

Separate emulator sessions saved live DIN and USB channel messages as SMF clips, with one tick per 48 kHz audio frame. The MIDI-only case observed a held note released on Stop and at the repeat boundary. It also observed silence while the part was muted, including after restart. The mixed case measured the audio return while the DIN output played the MIDI part. It overdubbed the MIDI part, removed just the new notes with Undo, restored them with Redo, and reopened both parts on a fresh guest.

Corrupting the newest mixed-project manifest on a disposable SD image reopened the previous generation. The direct output still contained the saved audio and original MIDI note, and the MIDI overdub from the corrupt generation stayed silent. Removing that image during playback stopped the audio return in the emulator.

A USB MIDI routing probe recorded only the selected input channel. Playback sent the recorded Control Change on cable 0 with the configured output channel, and the direct USB host received it.


## Playback headroom and SD worker

A disposable emulator card held four three-second stereo parts. While the Looper returned all four and overdubbed Part A, the counters recorded no playback underruns or capture overruns. The smallest buffered count was 960 frames, or 20 ms at 48 kHz. The longest timed storage operation was two scheduler ticks. The allocator's minimum free heap during the pass was 43,592 bytes, and the sampled stack headroom estimates were at least 3,352 bytes for AudioProcess and 4,248 bytes for LoopSD. A single active mono part consumed 16,400 bytes of heap for playback PCM including the allocator header. Playback allocates rings for the other parts when they first need audio. A separate run with two stereo parts and two MIDI parts had no underruns or capture overruns during the stereo overdub. During capture, it reached 23,864 bytes of free heap, all in one block, and an estimated 1,636 bytes of MIDI sender stack headroom. The optimized mixer also reproduced 90,000 consecutive stereo output frames bit-for-bit against the previous firmware on the 12,001-frame fixture, crossing seven loop wraps. These measurements use emulator storage and timing. See [the counters and their limits](development.md#performance-counters).

The stereo card also contained an occupied filename for Part A's next revision. The overdub wrote a later revision and left the occupied file byte-for-byte intact. On a separate card, Save Project before loading DEMO left its nondefault 50% return level and both manifest slots unchanged.

The four stereo tracks contained the same in-phase sine wave, each at 0.95 peak with the Looper levels at 100%. The captured digital output reached full scale and clipped. The Looper retains the stock mixing path and its existing per-part levels. Set lower levels on loud parts to leave room for the other layers and the live inputs.

In a separate normal-firmware run, Play/Stop arrived after Undo committed and before the playback boundary. The old revision was already selected on the card. Redo while stopped restored the newer revision. Changing the return level while playing and pressing Play/Stop from Settings then saved the new level. A diagnostic build delayed the storage task before it claimed Save Project. Ejecting that card and inserting another during the delay released the command slot and preserved both cards' manifests byte-for-byte. A second diagnostic stopped playback while the worker was stalled during refill. The DIN trace recorded both note-offs and sustain release while the worker was still blocked.


## Fixed media workspace

The L6max emulator booted the preview and live packages with a nonzero
pattern across the 128 KiB workspace and a different pattern in the
following 4 KiB. The preview retained both patterns. The live build zeroed
all 128 KiB, and the adjacent 4 KiB retained its original pattern.

The same two-stereo-and-two-MIDI fixture described above was played and
overdubbed on the live build. Free heap was 154,536 bytes before the two
workers started and 142,728 bytes during the stereo overdub and after Stop.
The probe saw no playback underruns or capture overruns. The storage and
MIDI workers together accounted for 11,808 bytes of heap. The live package
hash prefix was `5b8029291b42`. QEMU was `592e8d425902`.
