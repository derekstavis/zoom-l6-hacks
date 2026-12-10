# SD configuration example

An experimental demonstration of a patch saving a setting from an SD card.
It does not add a mixer or audio feature.

**Works on** L6max. The demo runs from the SD card and needs
[Patch loader](../patch-loader/README.md), [Custom menus](../menu-loader/README.md), and
[Config loader](../config-loader/README.md) installed in firmware.

Open **System → Set SD preference** to request that the example setting be
saved. Then use **System → Read SD preference** to check it. **Done** means
the setting is on. **Error** means it is off or unavailable. The example
starts with the setting off.

[Development notes](docs/development.md)
