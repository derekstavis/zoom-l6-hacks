# Audio sample rate

Choose 44.1 kHz for the whole mixer or just for USB audio. Which mode to use
depends on whether you need to keep playing existing 48 kHz recordings and
pad files.

| Mode | Models | What changes |
| --- | --- | --- |
| **Exclusive 44.1 kHz** | L6, L6max | Inputs, outputs, recording, sound pads, and USB all run at 44.1 kHz. Existing 48 kHz recordings and pad files will not play in this mode. |
| **Configurable 44.1 / 48 kHz** | L6max | Choose the mixer's rate in its menu and restart to apply it. The mixer starts at 48 kHz until you save a choice. |
| **USB only 44.1 kHz** | L6, L6max | The USB host can choose 44.1 or 48 kHz while the mixer, recorder, and pads stay at 48 kHz. Converting USB audio at 44.1 kHz uses more processing and memory than the other modes. |

## Change the rate on L6max

With **Configurable 44.1 / 48 kHz** installed, go to
**Menu → System → Sample Rate**. **Yes** saves and starts the restart
process. **No** saves for the next restart without interrupting the current
session. **Menu** cancels without saving.

## Keep your recordings and pads

Recordings need to match the mixer's current rate. At 44.1 kHz, use
compatible 44.1 kHz pad files. At 48 kHz, the normal rules for loading pad
samples apply. The patch does not convert existing recordings for you. Use
a separate card or copies of your media while experimenting.

If you only need 44.1 kHz on USB and want your existing SD media to behave
as before, choose **USB only 44.1 kHz**. Stop USB playback and recording before changing the rate on the host.

[Development notes](docs/development.md)
