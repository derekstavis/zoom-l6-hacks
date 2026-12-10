# Config loader

Lets other patches save preferences that survive a restart. For example,
the configurable [Audio sample rate](../rate-44k1hz/README.md) mode uses it
to remember the rate you choose.

**Works on** L6max. Patches that need Config loader bring it in automatically.
It does not add a menu item or change mixer behavior on its own.

**Reset All Settings** clears patch preferences as well as the mixer’s
ordinary settings.

[Development notes](docs/development.md)
