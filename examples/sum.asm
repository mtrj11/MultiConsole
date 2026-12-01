# Original raw MIPS diagnostic; explanatory listing, not a cartridge ROM.
# The equivalent words are embedded as DEMO_WORDS in crates/n64/src/lib.rs.
# Export those bytes using: multiconsole write-demo diagnostic.bin
# Entry: 0xffffffff80000400. Initial registers/RAM: zero.
# Result: 32-bit big-endian 55 at 0xffffffff80000200.

        .set noreorder
        addiu $t0, $zero, 10
        addiu $t1, $zero, 0
loop:
        addu  $t1, $t1, $t0
        addiu $t0, $t0, -1
        bne   $t0, $zero, loop
        nop                         # Branch delay slot
        lui   $t2, 0x8000
        sw    $t1, 0x0200($t2)
        break                       # Stop the diagnostic debugger
