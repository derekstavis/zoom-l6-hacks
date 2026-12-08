# Selectable native sample rate

Experimental firmware-only patch for L6max MAIN 1.10. The builder
includes config-loader and menu-loader. Do not combine it with
[rate-44k1hz](../rate-44k1hz/README.md) or a host-selected USB-rate patch.
The L6 has no firmware menu and still uses the separate fixed-rate patch.

Open **Menu → System → Sample Rate** and choose **44.1kHz** or **48kHz**.
The stock-style **Restart to apply?** prompt defaults to **No**.

- **Yes** saves the preference and shuts down through the stock Power path.
  After the mixer turns off, press Power to start it again.
- **No** saves the preference and keeps the mixer running at its current
  rate. The rate list returns without a success popup.
- **Menu** goes back without saving the choice.

An **Error!** notification means the save or shutdown request failed. Stop the
recorder before selecting a rate.

At boot, an absent or invalid preference preserves stock 48 kHz behavior.
In native 44.1 kHz mode, USB advertises only 44.1 kHz, new WAV recordings are
44.1 kHz, and supported native pads play without conversion. Changing rates
does not migrate a project or rewrite existing WAVs. The 48 kHz route keeps
stock media behavior.

The patch reuses the stock confirmation renderer with a heap-backed window
and its own input handlers. It never enters the firmware updater or factory
reset flow. The firmware chooses the active rate once per boot. The patch
waits for the stock UI autosave event to confirm persistence before requesting
shutdown, normally within one 10-second period.

```sh
cargo l6patch firmware STOCK_DIR OUTPUT_DIR --patch rate-select
```

Physical hardware and Akai MPC compatibility are not qualified.
