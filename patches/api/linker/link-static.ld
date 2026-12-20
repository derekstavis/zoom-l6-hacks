/* Static composed firmware units. Writable statics are image-backed: the
   MAIN image is loaded into RAM, so initialized data and zeroed BSS bytes are
   part of the payload and are reset on every boot. */
ENTRY(0)
SECTIONS {
  . = PAYLOAD_BASE;
  .text : {
    KEEP(*(.rodata.l6_patch_info))
    KEEP(*(.text.*_hook))
    *(.text*)
    *(.rodata*)
  }
  .state : {
    . = ALIGN(4);
    __module_data_start = .;
    *(.data*)
    *(.bss*)
    *(COMMON)
    . = ALIGN(4);
    /* Keep the section PROGBITS so objcopy writes the zeroed BSS bytes. */
    LONG(0)
    __module_data_end = .;
  }
  .patch_hooks : { KEEP(*(.patch_hooks)) }
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.comment*) }
}
