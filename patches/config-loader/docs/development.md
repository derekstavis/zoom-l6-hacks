# Config loader — development notes

[User guide](../README.md)

Experimental built-in utility for L6max MAIN 1.10. It provides a shared
preference table for firmware patches and loaded SD modules. It does not add
menu items or change the audio rate by itself. Install the provider in
firmware, not on the SD card.

The stock settings code addresses its live and saved mirrors directly. Config
loader reads the stock payload directly into the firmware's buffer. A failed
read reaches the stock defaults path. On save it passes the stock worker's
buffer directly to the NOR driver, just as stock does. It does not add
protection against overlapping updates to that buffer. The 764-byte heap
allocation holds the preference table and extension write/readback buffers
only. The installed image holds the heap pointer. No unclassified settings
byte or hard-coded spare RAM address is used.

The stock load path still selects the active bank. Config loader stores a
256-byte, versioned, checksummed page at bank offset `0x1e00`, leaving the
final 256-byte page free to grow into. Stock's payload ends at `0x17e4` and
is unchanged. The save worker preserves the preference
page across ordinary stock settings changes, writes and verifies it before
publishing the new marker, and keeps the previous bank if publication fails.
Removing config-loader leaves stock settings readable. A subsequent stock save
erases the extension. Reset All Settings clears the patch preferences along
with the stock ones.

Declare typed keys with the shared patch runtime:

```rust
use patch_api::config::{Config, ConfigError};

config_keys! {
    namespace "my-patch";
    ENABLED: bool = { id: 1, schema: 1, default: false };
}

unsafe fn enable() -> Result<(), ConfigError> {
    // Run on a task after settings init, not on the audio or interrupt path.
    let config = unsafe { Config::connect()? };
    let enabled = ENABLED.read(&config)?;
    if !enabled {
        ENABLED.stage(&config, true)?;
        config.request_save()?;
    }
    Ok(())
}
```

Use the client package name as the namespace and keep the key ID and schema
version stable. The macro hashes the namespace at compile time with 32-bit
FNV-1a. Each 12-byte record stores the hash, key ID, schema and value in the
same layout in RAM and NOR. The package catalog checks its names for hash
collisions. Types can be `bool`, `u32`, or an enum implementing
`ConfigValue` with explicit stored values. An absent key returns its
declared default. An invalid stored value returns `InvalidValue`.
`stage` and `reset` edit RAM. `request_save` queues the stock settings worker.
Check `status` for `Ready` before reporting a save. Status is shared across
clients, not a per-key completion receipt.

Declarations are constants and do not register or allocate a slot. The
shared table holds 20 staged or saved keys. It retains saved keys even if
their SD module is absent. Stage returns `Rejected` when the table is full.
Menu actions use the same typed interface as any other task.

Firmware clients declare config-loader as a firmware dependency and find it
in the linked identity ring. An SD client uses that same ring through the
updated Patch loader's registry. Install config-loader and Patch loader in
firmware, then put the client in the SD bundle. If either service link is
missing, connection returns `Unavailable`. There is no dependency on opening
the menu. Keys needed before SD mount still require a built-in client.

Build it with `cargo l6patch firmware STOCK_DIR OUTPUT_DIR --patch config-loader`.
The `config-loader-stock-save` emulator case edits a stock preference and
checks it after a cold restart. The rate-select case also checks that a stock
save carries the patch preference into the next bank. The SD configuration
example exercises the same typed API from a hook-free SD module.
Host tests fault the same
bank commit routine at the marker and old-bank erase boundaries. These are
simulated NOR failures, not physical power cuts. The stock-save case uses
first-boot setup because the stock `l6nor` settings catalog intentionally
rejects images with modified settings-bank routines.

L6 is not supported yet. Its emulator can read a prepared resource NOR image
but does not currently model the erase and program operations needed to
qualify this writer.
