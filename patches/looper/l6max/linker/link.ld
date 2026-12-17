ENTRY(looper_open)
SECTIONS {
  . = PAYLOAD_BASE;
  .text : {
    KEEP(*(.text.looper_open))
    KEEP(*(.text.looper_panel_event))
    KEEP(*(.text.patch_hook))
    KEEP(*(.text.generated_hook_*))
    KEEP(*(.rodata.l6_patch_info))
    *(.text*) *(.rodata*)
  }
  .looper_data : { KEEP(*(.data.looper)) }
  .patch_workspace_slots : { KEEP(*(.patch_workspace_slots)) }
  .patch_hooks : { KEEP(*(.patch_hooks)) }
  .patch_workspaces : { KEEP(*(.patch_workspaces)) }
  .state (NOLOAD) : { *(.data*) *(.bss*) }
  ASSERT(SIZEOF(.state) == 0, "looper state must be image-backed")
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.comment*) }
}
