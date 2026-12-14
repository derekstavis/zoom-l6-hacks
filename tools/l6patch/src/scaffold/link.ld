ENTRY(SCAFFOLD_ENTRY)
SECTIONS {
  . = PAYLOAD_BASE;
  .text : {
    KEEP(*(.text.SCAFFOLD_ENTRY))
    KEEP(*(.rodata.l6_patch_info))
    *(.text*) *(.rodata*)
  }
  .patch_hooks : { KEEP(*(.patch_hooks)) }
  .state (NOLOAD) : { *(.data*) *(.bss*) }
  ASSERT(SIZEOF(.state) == 0, "patch must not reserve mutable RAM")
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.comment*) }
}
