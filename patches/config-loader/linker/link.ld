ENTRY(config_boot)
SECTIONS {
  . = PAYLOAD_BASE;
  .text : { KEEP(*(.text.config_boot)) *(.text*) *(.rodata*) }
  /* One image-backed root pointer. The table and bank buffer live in the heap. */
  .config_root : { KEEP(*(.data.config_root)) }
  .patch_hooks : { KEEP(*(.patch_hooks)) }
  .state (NOLOAD) : { *(.data*) *(.bss*) }
  ASSERT(SIZEOF(.config_root) == 4, "expected one config-loader root pointer")
  ASSERT(SIZEOF(.state) == 0, "config tables must be allocated from the heap")
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.comment*) }
}
