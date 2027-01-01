// Call sites in the L6 MAIN 1.20 boot that host tools model. Heap
// allocation sites are `pvPortMalloc` return addresses as the link register
// holds them, Thumb bit set. Traced in QEMU with a plugin on `pvPortMalloc`
// and `vPortFree`.

firmware_symbols! {
    /// The queue allocation semaphores and queues alike make: 80 bytes plus
    /// the item storage.
    pub queue_create_alloc_return at 0x8007_7a2b;
    /// `xTaskCreate`'s allocation of the task stack, then of its 148-byte TCB.
    pub task_create_stack_alloc_return at 0x8007_8337;
    pub task_create_tcb_alloc_return at 0x8007_8343;
    /// A 12-byte allocation the boot makes three times; its caller is not
    /// identified.
    pub boot_record_alloc_return at 0x8003_27a7;
    /// Startup's `fs_mount` call in `recorder_media_refresh`, after which the
    /// Patch loader loads the card's modules.
    pub startup_fs_mount_call at 0x8000_9b90;
    /// `recorder_media_refresh`'s second `fs_mount` call.
    pub media_refresh_fs_mount_call at 0x8000_9bd0;
}
