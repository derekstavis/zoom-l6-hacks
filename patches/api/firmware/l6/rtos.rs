// FreeRTOS bindings for L6 MAIN 1.20.

firmware_functions! {
    pub unsafe fn vTaskStartScheduler() at 0x8007_5c78;
    pub unsafe fn pvPortMalloc(size: usize) -> *mut u8, at 0x8006_f538;
    pub unsafe fn vPortFree(pointer: *mut u8) at 0x8007_5608;
    pub unsafe fn xTaskIncrementTick() -> i32, at 0x8007_8800;
    /// Unregisters the queue if present, then frees its heap allocation.
    pub unsafe fn vQueueDelete(queue: *mut u8) at 0x8007_5778;
    /// Stack depth is in 32-bit words. Returns 1 on success and -1 when
    /// either task allocation fails.
    pub unsafe fn xTaskCreate(
        entry: unsafe extern "C" fn(*mut u8),
        name: *const u8,
        stack_words: u16,
        parameter: *mut u8,
        priority: u32,
        handle: *mut *mut u8,
    ) -> i32, at 0x8007_8320;
    pub unsafe fn xQueueSemaphoreTake(queue: *mut u8, ticks_to_wait: u32) -> i32, at 0x8007_8011;
    pub unsafe fn xQueueGenericSend(
        queue: *mut u8,
        item: *const u8,
        ticks_to_wait: u32,
        copy_position: i32,
    ) -> i32, at 0x8007_7a99;
    pub unsafe fn vPortEnterCritical() at 0x8007_5589;
    pub unsafe fn vPortExitCritical() at 0x8007_55d9;
}

firmware_symbols! {
    /// Moves the current task to a delayed or suspended list.
    pub prvAddCurrentTaskToDelayedList at 0x8006_e9f8;
    /// The heap_4 arena's first block header.
    pub heap_first_block at 0x807d_0460;
    /// The heap_4 end-marker block; the arena ends here.
    pub heap_end_block at 0x8084_d450;
}

firmware_variables! {
    pub mut pxCurrentTCB: *mut u8, at 0x807c_fd9c;
    /// One 20-byte list per priority, 32 priorities.
    pub mut pxReadyTasksLists: [[u32; 5]; 32], at 0x808e_2920;
    pub mut uxTopReadyPriority: u32, at 0x800e_6048;
    /// Increments as tasks are created and deleted.
    pub mut uxTaskNumber: u32, at 0x800e_604c;
    pub mut uxCurrentNumberOfTasks: u32, at 0x800e_6054;
    pub mut xSchedulerRunning: u32, at 0x800e_6058;
    pub mut uxSchedulerSuspended: u32, at 0x800e_605c;
    pub mut xTickCount: u32, at 0x800e_6060;
    pub mut pxDelayedTaskList: *mut u8, at 0x800e_6064;
    pub mut pxOverflowDelayedTaskList: *mut u8, at 0x800e_6068;
    pub mut xYieldPending: u32, at 0x800e_606c;
    pub mut xNextTaskUnblockTime: u32, at 0x800e_6074;
    pub mut xPendedTicks: u32, at 0x800e_6078;
    pub mut xNumOfOverflows: u32, at 0x800e_607c;
    pub mut xPendingReadyList: [u32; 5], at 0x801f_9070;
    pub mut xSuspendedTaskList: [u32; 5], at 0x801f_9084;
    pub mut xDelayedTaskList1: [u32; 5], at 0x801f_912c;
    pub mut xDelayedTaskList2: [u32; 5], at 0x801f_9140;
    pub mut uxCriticalNesting: u32, at 0x800e_3094;
    /// Followed by `xMinimumEverFreeBytesRemaining` and the successful
    /// allocation and free counts.
    pub mut xFreeBytesRemaining: u32, at 0x800e_6030;
}

firmware_functions! {
    pub unsafe fn vTaskPrioritySet(task: *mut u8, priority: u32) at 0x8007_5b00;
    pub unsafe fn xQueueReceive(queue: *mut u8, item: *mut u8, ticks_to_wait: u32) -> i32, at 0x8007_7dd0;
    pub unsafe fn xQueueCreateCountingSemaphore(max_count: u32, initial_count: u32) -> *mut u8, at 0x8007_79d8;
}

firmware_symbols! {
    /// Non-blocking queue receive that decrements `main_event_queue_pending`.
    pub fw_queue_receive at 0x8004_98f8;
    pub fw_queue_send at 0x8004_9920;
}

firmware_variables! {
    /// The heap_4 end-marker pointer.
    pub mut pxEnd: *mut u8, at 0x800e_602c;
}
