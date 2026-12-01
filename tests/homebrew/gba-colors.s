// Original MIT-licensed GBA smoke ROM. Draws a green framebuffer with no BIOS calls.
// The unused logo bytes are zero; intended for emulators that skip the boot BIOS.
.syntax unified
.cpu arm7tdmi
.arm
.section .text
.global _start
_start:
    b start
    .org 0xa0
    .ascii "MC SMOKE    "
    .ascii "MC01"
    .ascii "00"
    .byte 0x96
    .org 0xc0
start:
    ldr r0, =0x04000000
    ldr r1, =0x0403
    strh r1, [r0]
    ldr r0, =0x06000000
    ldr r1, =0x03e0
    ldr r2, =38400
fill:
    strh r1, [r0], #2
    subs r2, r2, #1
    bne fill
idle:
    b idle
    .ltorg
