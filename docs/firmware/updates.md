# Firmware update behavior

[Documentation index](../README.md)

Use the supported package for the model under test.
[Firmware package guide](../guides/firmware-packages.md)

## Checksum and signing

Both supported package layouts use a 32-bit additive checksum for the MAIN section.
`l6fw repack --recompute-checksum` updates that value after an edit; a lossless
repack preserves the stored checksum. The known application check is an
integrity check. Additional validation by the physical bootloader remains
unverified.

## Replacement installer model

The emulator uses a replacement installer for the SD-to-NOR step. The native
persistent UI enables it when a card is attached; headless tools use
`--update-bootloader`. It operates on isolated or explicitly selected device
state, requires the matching `L6.BIN` or `L6max.BIN` on the card, validates the
supported package layout, and preserves boot and calibration/settings regions.
The installer reads the SD card without modifying it.

| Model | Update handoff exercised by the emulator | Installed and preserved regions |
| --- | --- | --- |
| LiveTrak L6 | The test driver sets the update marker in stopped MAIN NOR and starts the guest with the matching package on the card. The installer clears its marker after a successful installation. | The installer writes the MAIN and packaged panel data and the packaged portion of resource NOR. It preserves the boot region and the rest of resource NOR, including both settings banks. |
| LiveTrak L6max | The application validates the package and presents Execute/Cancel. Execute leaves the marker and requests a power cycle. The installer runs on the next start. | The installer copies the contiguous application region into MAIN NOR, preserving boot, calibration, and settings. The application programs the panel when its version differs. |

### L6max application handoff

The [official update guide](https://zoomcorp.com/media/documents/L6max_Firmware_Update_Guide_EN.pdf)
describes the device's update controls and indicators.

```sh
cargo run -p l6max-gui -- /path/to/qemu-system-arm \
  --state-dir emulator/state/update-device --sd-image /path/to/card.img \
  --update-bootloader
```

Select Execute in the L6max firmware UI, power off using the emulated
device controls, then start the device again with the same state and card.
For both models, the installer accepts an unpartitioned FAT volume or the
first FAT partition in an MBR.

### L6max application behavior

Observed on MAIN 1.10 under QEMU:

- At startup the application checks `L6max.BIN` on the card. It rejects
  an invalid package (`system_mode` 1) and starts up as usual. It offers
  a valid package of another version in the Firmware Update dialog
  (mode 6), which shows the installed and offered versions, such as
  `1.10 -> 1.15`. A valid package of the running version starts up as if
  it were absent.
- Execute shows "Please restart.". The update marker reaches MAIN NOR only
  when holding Power powers the device off; the Power key's hold event
  and the power-off event follow 1 s into the press.
- The installer keeps the marker after installing. The next start finds it
  (mode 4), shows the busy overlay and clears it.
- Every start programs the panel when its flash does not hold the panel
  version MAIN NOR carries, a blank panel included.
- System > Firmware shows the SYSTEM and BOOT versions (`??.??` for none)
  and a checksum: the MAIN section's byte sum as four hex digits, a dash,
  and the low byte of the panel image's 32-bit word sum, `3A9D-60` for
  the stock images.

## Validation and limits

```sh
cargo run --offline --locked -p l6test -- run \
  --config config.toml --case boot.firmware-update --model all
```

The campaign uses disposable state and media. The L6 member checks a matching
stock install, the installed firmware, and preserved storage. The L6max members
check checksum rejection and installation after the application handoff. For
patched images, use `--case patching.patched-update`.

Physical bootloader acceptance, recovery, signature policy, and interrupted
updates remain unverified. The replacement installer models application
installation at startup. BOOT replacement and flash operation timing are
outside its scope. See [firmware revision maintenance](../development/firmware-revisions.md).
