ENTRY(select_native_audio_clock)
SECTIONS {
  . = PAYLOAD_BASE;
  .text : { KEEP(*(.text.select_native_audio_clock)) *(.text*) *(.rodata*) }
  .patch_hooks : { KEEP(*(.patch_hooks)) }
  .state (NOLOAD) : { *(.data*) *(.bss*) }
  ASSERT(SIZEOF(.state) == 0, "Native audio must not allocate patch state")
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.comment*) }
}
