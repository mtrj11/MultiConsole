# Architecture

> Historical original-core design. See [README](../README.md) and
> [CHECKPOINT](../CHECKPOINT.md) for the current frontend integration.

## Independent cores

`emulator-core` defines console metadata and an `Emulator` trait. `n64` implements
that trait, and the CLI depends on both. Future cores should live in separate
crates and reuse host interfaces only where the hardware semantics actually fit.
There is no universal CPU or GPU implementation that can cover these systems.

The catalogue intentionally separates **CPU prototype**, **planned**, and
**research**. Registering a console does not implement it. There is one executable
core today, and it runs only CPU diagnostic programs.

## N64 diagnostic execution

1. `N64::from_program` validates raw instructions and copies them into RDRAM at
   offset `0x400`.
2. `Cpu::step` fetches a big-endian instruction at the current PC.
3. The decoder reads operands, executes the supported instruction, and commits
   the new CPU state only on success.
4. A checked store performs its complete memory write or returns an error.
5. `N64::run` stops on BREAK, an error, or the caller's instruction budget.

The demo uses the same execution path as a user-supplied diagnostic. Its expected
result is checked by the frontend after the guest has stopped.

The PC and next-PC pair represents a pending delay slot. A branch executes the
following instruction before transferring control. Untaken likely branches
annul the delay slot. A branch inside a delay slot is rejected. Faults retain
the original PC and pending branch; there is no CP0 exception-vector transfer.
BREAK is a sticky debugger stop in the machine wrapper, cleared by reset.

For simplicity, each instruction uses a temporary CPU snapshot before committing
state. This favors debuggability over speed. There is no JIT, cycle accuracy,
instruction scheduling, or CPU pipeline timing.

## Memory boundary

The bus accepts KSEG0 (`0x80000000`–`0x9fffffff`) and KSEG1
(`0xa0000000`–`0xbfffffff`) virtual addresses, with sign-extended 64-bit forms.
It also accepts zero-extended versions as a diagnostic convenience. Other virtual
segments fail instead of being incorrectly mirrored into RAM.

| Physical range | Behavior |
| --- | --- |
| `0x00000000`–`0x007fffff` | 8 MiB RDRAM |
| `0x10000000`–`0x13ffffff` | Read-only inserted cartridge, bounded by image size |
| All other addresses | Explicit unmapped error |

The cartridge bus facility and parser can be used separately. The current `N64`
diagnostic wrapper does not insert or boot a cartridge. Header entry points are
metadata, not instructions to jump into an image.

## Host interface evolution

Add timestamped video frames, audio samples, controller state, and save storage
when the corresponding guest devices are implemented. The current API does not
invent blank frames or silent audio that could be mistaken for working devices.
Keep debugger instruction budgets separate from future device clocks.

Before adding persistent save states, define a versioned format that records
all device state and identifies the cartridge. Before adding a GUI, implement
a tested frame path so that it displays actual emulated output.

## Verification limits

Current tests cover selected instruction semantics and an end-to-end synthetic
diagnostic. They do not establish game compatibility or whole-CPU conformance.
Division by zero has deterministic debugger behavior, but hardware edge cases,
reserved encodings, multiplier/divider timing, and mode restrictions need a
hardware-oriented test suite before compatibility claims.
