ENTRY(midi_record_start)
SECTIONS {
  . = PAYLOAD_BASE;
  .text : { KEEP(*(.text.midi_record_start)) *(.text*) *(.rodata*) }
  /* The MAIN image is read-only on L6: the firmware build keeps its root in
     a reserved RAM word (midi_record_root) and this section is empty. */
  .midi_record_root : { KEEP(*(.data.midi_record_root)) }
  .patch_hooks : { KEEP(*(.patch_hooks)) }
  .state (NOLOAD) : { *(.data*) *(.bss*) }
  ASSERT(SIZEOF(.midi_record_root) == 0, "the L6 MAIN image is read-only")
  ASSERT(SIZEOF(.state) == 0, "recorder state must be allocated from the heap")
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.comment*) }
}
