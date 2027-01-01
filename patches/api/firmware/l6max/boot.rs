// Call sites in the L6max MAIN 1.10 boot that host tools model. Heap
// allocation sites are `pvPortMalloc` return addresses as the link register
// holds them, Thumb bit set.

firmware_symbols! {
    /// `xQueueCreateCountingSemaphore`'s allocation: an 80-byte queue with no
    /// item storage.
    pub semaphore_create_alloc_return at 0x8009_09d3;
    /// A queue allocation of 80 bytes plus its item storage.
    pub queue_create_alloc_return at 0x8009_0a63;
    /// `xTaskCreate`'s allocation of the task stack, then of its 148-byte TCB.
    pub task_create_stack_alloc_return at 0x8009_1377;
    pub task_create_tcb_alloc_return at 0x8009_1385;
    /// A 12-byte allocation the boot makes three times; its caller is not
    /// identified.
    pub boot_record_alloc_return at 0x8004_2c47;
    /// Startup's first `fs_mount` call, after which the Patch loader loads
    /// the card's modules.
    pub startup_fs_mount_call at 0x8001_0118;
    /// The recorder's `fs_mount` call for a card inserted while the device
    /// runs, as it handles route-0 event `UiEventId::CARD_INSERTED`. Observed
    /// in QEMU.
    pub card_insert_fs_mount_call at 0x8000_ea24;
    /// The other `fs_mount` call of the function that holds
    /// `card_insert_fs_mount_call`, made when that function refreshes the
    /// media for modes 0 and 2.
    pub media_refresh_fs_mount_call at 0x8000_e9fa;
    /// The card format routine's `fs_mount` call, after it writes the
    /// `ZOOM_L6MAX` volume label.
    pub card_format_fs_mount_call at 0x8000_ebac;
    /// The startup update check's `fs_mount` call, before it looks for an
    /// update file.
    pub update_check_fs_mount_call at 0x8002_bc7e;
}
