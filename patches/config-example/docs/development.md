# SD configuration example — development notes

[User guide](../README.md)

Experimental L6max 1.10 example and emulator fixture. Install the built-in
patch loader, menu-loader, and config-loader. Put the example on the SD
card. It registers no firmware hooks.

In System, **Set SD preference** stages true and requests a save without
claiming that the save has finished. **Read SD preference** shows the stock
Done message when the value is true and Error when it is false or unavailable.
The default is false. The emulator case changes the value, confirms NOR
publication, cold boots, and reads true through the loaded SD module.
