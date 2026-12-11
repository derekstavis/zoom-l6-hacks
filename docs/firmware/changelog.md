# Firmware changelog

[Current model compatibility](../guides/model-compatibility.md) · [Firmware overview](README.md)

The emulator, patch builder, and revision-specific diagnostics are qualified
against one stock MAIN revision per model. Release differences belong here.

## LiveTrak L6

### 1.20 from 1.10

Zoom added a microSD write-speed test in L6 Editor 2.1.0 and corrected
a startup condition where a cable in INPUT 6 R could force INPUT 5 to stereo.
[Zoom 1.20 release announcement](https://zoomcorp.com/en/jp/news/l6_v120/)

- MAIN grew by 6,152 bytes. The MAIN reset vector remained `0x80001415`.
  The panel 1.00 component and packaged resource region were byte-identical.
- The initialized MAIN block moved to `0x800e2400`. QEMU recognizes the
  1.20 startup copy table and maps writable RAM from `0x800e0000` to
  `0x80200000` for that layout. The patch and diagnostic bindings use the
  relocated code and data, including the SD loader registry at `0x800e0000`.
- The current Editor connection uses the 2.1.0.0 version payload. The decoded
  internal EQ index used by the L6 dispatch test changed from `0x5c` to
  `0x5e`. See the [Editor protocol](protocols/editor-midi.md#connection-sequence).
- The builder defaults to update version 1.25 for L6. Browser and SD modules
  target 1.20. The emulator installer preserves existing resource-NOR
  settings banks beyond the packaged resource bytes.

Use a fresh state directory when qualifying 1.20. An existing state boots its
installed firmware until updated through the emulator installer. See
[installation details](updates.md) and [remaining verification work](../development/firmware-revision-followups.md).

The previous L6 fixtures, address notes, and readiness investigations are
available in the tooling tree at commit `65535b3f`.

### 1.10 from 1.00

Zoom added selectable audio-interface channel configurations for DAW
compatibility and reported minor fixes. [Zoom 1.10 release announcement](https://zoomcorp.com/en/gb/news/l6_v110/)

## LiveTrak L6max

### 1.10 from 1.00

Zoom added USB audio interface output-level adjustment and an option to apply
internal effects to SUB-MIX and MIX MINUS. The tooling builds patched L6max
updates as 1.15 by default.
[Zoom L6max version history](https://zoomcorp.com/documents/3875/L6max_System_Software_Version_History_110_en.pdf)
