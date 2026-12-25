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
    /// runs, as it handles route-0 event `UI_EVENT_CARD_INSERTED`. Observed
    /// in QEMU.
    pub card_insert_fs_mount_call at 0x8000_ea24;
}
