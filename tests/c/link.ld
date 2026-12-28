/* Linker script for freestanding 32-bit targets run in crates/sim. */
ENTRY(_start)

SECTIONS
{
    . = 0x10000;

    /* Code and any constant pools or islands placed inside .text. */
    .text : {
        *(.text._start)
        *(.text .text.*)
        *(.init .fini)
    }

    /* Separate pages keep read-only and writable segments disjoint. OpenRISC has
       the largest ones, of 8 KiB. */
    . = ALIGN(0x2000);
    .rodata : {
        *(.rodata .rodata.* .srodata .srodata.*)
    }

    . = ALIGN(0x2000);
    .data : {
        *(.data .data.* .sdata .sdata.*)
    }

    . = ALIGN(16);
    .bss : {
        *(.bss .bss.* .sbss .sbss.*)
        *(COMMON)
    }

    /* crates/sim allocates the 1 MiB stack ending at vb_stack_top itself,
       so advance the location counter without emitting an overlapping segment. */
    . = ALIGN(0x2000);
    . = . + 0x100000;
    vb_stack_top = .;

    /* Plain assignments (not PROVIDE) so the symbols are always emitted. */
    vb_output = 0x10000000;
    vb_exit   = 0x10000004;

    /DISCARD/ : {
        *(.comment)
        *(.note.*)
        *(.eh_frame .eh_frame.*)
    }
}
