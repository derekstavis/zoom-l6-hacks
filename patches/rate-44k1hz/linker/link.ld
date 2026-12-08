ENTRY(select_native_audio_clock)
SECTIONS {
  . = PAYLOAD_BASE;
  .text : { KEEP(*(.text.select_native_audio_clock)) *(.text*) *(.rodata*) }
  .rate_state : { KEEP(*(.data.rate_select)) }
  .rate_dialog : { KEEP(*(.data.rate_dialog)) }
  .patch_hooks : { KEEP(*(.patch_hooks)) }
  .state (NOLOAD) : { *(.data*) *(.bss*) }
  ASSERT(SIZEOF(.rate_state) == 0 || SIZEOF(.rate_state) == 2, "expected the two menu state bytes")
  ASSERT(SIZEOF(.rate_dialog) == 0 || SIZEOF(.rate_dialog) == 4, "expected one menu dialog pointer")
  ASSERT(SIZEOF(.state) == 0, "Native audio must not allocate patch state")
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.comment*) }
}
