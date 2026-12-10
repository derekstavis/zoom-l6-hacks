// FreeRTOS bindings for L6 MAIN 1.10.

firmware_functions! {
    pub unsafe fn vTaskStartScheduler() at 0x8007_45b8;
    pub unsafe fn pvPortMalloc(size: usize) -> *mut u8, at 0x8006_de78;
    pub unsafe fn vPortFree(pointer: *mut u8) at 0x8007_3f48;
    pub unsafe fn xTaskIncrementTick() -> i32, at 0x8007_7140;
    /// Unregisters the queue if present, then frees its heap allocation.
    pub unsafe fn vQueueDelete(queue: *mut u8) at 0x8007_40b8;
    /// Stack depth is in 32-bit words. Returns 1 on success and -1 when
    /// either task allocation fails.
    pub unsafe fn xTaskCreate(
        entry: unsafe extern "C" fn(*mut u8),
        name: *const u8,
        stack_words: u16,
        parameter: *mut u8,
        priority: u32,
        handle: *mut *mut u8,
    ) -> i32, at 0x8007_6c60;
    pub unsafe fn xQueueSemaphoreTake(queue: *mut u8, ticks_to_wait: u32) -> i32, at 0x8007_6951;
    pub unsafe fn xQueueGenericSend(
        queue: *mut u8,
        item: *const u8,
        ticks_to_wait: u32,
        copy_position: i32,
    ) -> i32, at 0x8007_63d9;
    pub unsafe fn vPortEnterCritical() at 0x8007_3ec9;
    pub unsafe fn vPortExitCritical() at 0x8007_3f19;
}

firmware_symbols! {
    /// Moves the current task to a delayed or suspended list.
    pub prvAddCurrentTaskToDelayedList at 0x8006_d338;
    /// The heap_4 arena's first block header.
    pub heap_first_block at 0x808e_2fe0;
    /// The heap_4 end-marker block; the arena ends here.
    pub heap_end_block at 0x8095_ffd0;
}

firmware_variables! {
    pub mut pxCurrentTCB: *mut u8, at 0x808e_291c;
    /// One 20-byte list per priority, 32 priorities.
    pub mut pxReadyTasksLists: [[u32; 5]; 32], at 0x808e_2920;
    pub mut uxTopReadyPriority: u32, at 0x801f_9038;
    /// Increments as tasks are created and deleted.
    pub mut uxTaskNumber: u32, at 0x801f_903c;
    pub mut uxCurrentNumberOfTasks: u32, at 0x801f_9044;
    pub mut xSchedulerRunning: u32, at 0x801f_9048;
    pub mut uxSchedulerSuspended: u32, at 0x801f_904c;
    pub mut xTickCount: u32, at 0x801f_9050;
    pub mut pxDelayedTaskList: *mut u8, at 0x801f_9054;
    pub mut pxOverflowDelayedTaskList: *mut u8, at 0x801f_9058;
    pub mut xYieldPending: u32, at 0x801f_905c;
    pub mut xNextTaskUnblockTime: u32, at 0x801f_9064;
    pub mut xPendedTicks: u32, at 0x801f_9068;
    pub mut xNumOfOverflows: u32, at 0x801f_906c;
    pub mut xPendingReadyList: [u32; 5], at 0x801f_9070;
    pub mut xSuspendedTaskList: [u32; 5], at 0x801f_9084;
    pub mut xDelayedTaskList1: [u32; 5], at 0x801f_912c;
    pub mut xDelayedTaskList2: [u32; 5], at 0x801f_9140;
    pub mut uxCriticalNesting: u32, at 0x801f_6090;
    /// Followed by `xMinimumEverFreeBytesRemaining` and the successful
    /// allocation and free counts.
    pub mut xFreeBytesRemaining: u32, at 0x801f_9020;
}

firmware_functions! {
    pub unsafe fn vTaskPrioritySet(task: *mut u8, priority: u32) at 0x8007_4440;
    pub unsafe fn xQueueReceive(queue: *mut u8, item: *mut u8, ticks_to_wait: u32) -> i32, at 0x8007_6710;
    pub unsafe fn xQueueCreateCountingSemaphore(max_count: u32, initial_count: u32) -> *mut u8, at 0x8007_6318;
}

firmware_symbols! {
    /// Non-blocking queue receive that decrements `main_event_queue_pending`.
    pub fw_queue_receive at 0x8004_83d0;
    pub fw_queue_send at 0x8004_83f8;
}

firmware_variables! {
    /// The heap_4 end-marker pointer.
    pub mut pxEnd: *mut u8, at 0x801f_901c;
}
