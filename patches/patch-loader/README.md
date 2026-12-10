# Patch loader

Use selected patches from an SD card instead of building them all permanently
into your mixer. Patch loader itself is installed once through a normal
firmware update. Keep it installed when you swap SD patches.

**Works on** L6 and L6max. Patch loader is included when you select an
**SD card** patch or an effect replacement.

## Swap or remove SD patches

Replace the old `PATCHES` folder rather than merging it with a new one.
Leftover patches can conflict and be skipped. Restart after changing or
removing SD patches. Removing the card alone does not stop a patch that is
already running.

Only install patches you trust. The loader can skip incompatible or damaged
files, but it cannot make an untrusted patch safe.

[Development notes](docs/development.md)
