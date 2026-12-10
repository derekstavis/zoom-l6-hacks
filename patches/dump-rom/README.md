# Memory dump

Saves a copy of the L6max's internal flash, boot ROM, and working memory to
the SD card. This is useful if you need to collect diagnostic files. It is
not a backup of your songs or sound pads.

**Works on** L6max. Requires
[Custom menus](../menu-loader/README.md) to show the command in System.

## Save a dump

1. Insert an SD card with about **69 MiB** free and stop recording or playback.
2. Choose **System → Dump ROM** and leave the card in until the result appears.
3. Find the `L6MAX_*.BIN` files and `L6MAX_DUMP.TXT` at the root of the card.

A new dump replaces earlier files with the same names.

[Development notes and file map](docs/development.md)
