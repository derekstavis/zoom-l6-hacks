ENTRY(knob_changed)
SECTIONS {
  . = PAYLOAD_BASE;
  .text : { KEEP(*(.text.knob_changed)) KEEP(*(.text.*_hook)) KEEP(*(.text.sd_dynamic_initialize)) *(.text*) *(.rodata*) }
  .midi_state : { KEEP(*(.data.knob_dialog_midi)) }
  .patch_hooks : { KEEP(*(.patch_hooks)) }
  .state (NOLOAD) : { *(.data*) *(.bss*) }
  ASSERT(SIZEOF(.midi_state) == 0 || SIZEOF(.midi_state) == 1, "expected one MIDI preference byte")
  ASSERT(SIZEOF(.state) == 0, "patch must not reserve mutable RAM")
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.comment*) }
}
