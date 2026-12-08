ENTRY(select_44k1)
SECTIONS {
  . = PAYLOAD_BASE;
  .text : {
    KEEP(*(.text.select_44k1))
    KEEP(*(.text.patch_hook))
    *(.text*) *(.rodata*)
  }
  .rate_state : { KEEP(*(.data.rate_select)) }
  .rate_dialog : { KEEP(*(.data.rate_dialog)) }
  .patch_hooks : { KEEP(*(.patch_hooks)) }
  .state (NOLOAD) : { *(.data*) *(.bss*) }
  ASSERT(SIZEOF(.rate_state) == 2, "expected only the boot latch and outstanding menu save flag")
  ASSERT(SIZEOF(.rate_dialog) == 4, "expected one heap dialog pointer")
  ASSERT(SIZEOF(.state) == 0, "unexpected rate-select mutable state")
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.comment*) }
}
