ENTRY(midi_record_start)
SECTIONS {
  . = PAYLOAD_BASE;
  .text : { KEEP(*(.text.midi_record_start)) *(.text*) *(.rodata*) }
  /* One image-backed root pointer. The recorder state lives in the heap. */
  .midi_record_root : { KEEP(*(.data.midi_record_root)) }
  .patch_hooks : { KEEP(*(.patch_hooks)) }
  .state (NOLOAD) : { *(.data*) *(.bss*) }
  ASSERT(SIZEOF(.midi_record_root) == 4, "expected one midi-record root pointer")
  ASSERT(SIZEOF(.state) == 0, "recorder state must be allocated from the heap")
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.comment*) }
}
