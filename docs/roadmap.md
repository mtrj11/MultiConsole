# Roadmap

> Historical original-core roadmap. The active frontend plan is in
> [CHECKPOINT](../CHECKPOINT.md).

The goal is an original Rust emulator spanning console families from the N64 era
through Switch 2. This is a portfolio of emulator cores, not a single short
implementation. There is no promise of complete support or a completion date.
Modern consoles require major CPU/GPU, operating-system, and synchronization
work; their catalogue entries are research goals.

## Milestone 1: N64 CPU diagnostic prototype — implemented

- Shared core contract and capability catalogue.
- Integer interpreter subset, big-endian memory, and cartridge inspection.
- Original executable diagnostic, tracing, and regression tests.

**Acceptance:** the guest sums 1 through 10 and writes 55 to RDRAM in 45
instructions. This milestone does not boot N64 cartridges.

## Milestone 2: N64 system foundation

- Expand CPU conformance tests, including reserved encodings and mode behavior.
- Implement CP0, architectural exceptions, interrupts, and the TLB.
- Add unaligned memory operations, LL/SC, floating point, and missing instructions.
- Model PIF/CIC boot behavior and the cartridge-to-RAM boot path.
- Add memory-mapped interfaces, DMA, interrupt routing, and a device scheduler.

**Acceptance:** boot a documented, redistributable N64 homebrew test image using
the real guest memory map. Record which tests pass and which instructions/devices
are missing. Do not equate the CPU diagnostic with this milestone.

## Milestone 3: N64 video, input, and audio

- Implement RSP execution and the required RDP operations.
- Implement VI output, SI controller communication, and AI audio.
- Add a desktop window displaying emulated frames, keyboard/gamepad input,
  and an audio output buffer.
- Implement cartridge save devices and reliable persistent saves.

**Acceptance:** a small homebrew program boots, draws its own frames, responds to
input, and plays its own audio. Keep reference captures and regression fixtures.

## Milestone 4: N64 compatibility and performance

- Maintain per-title compatibility records based on actual tests.
- Improve timing, graphics correctness, floating point, and peripheral behavior.
- Profile before introducing a JIT or accelerated rendering.
- Add save states only after all relevant device state is represented.

**Acceptance:** named, tested software runs with documented limitations. Avoid
an unqualified claim of supporting all N64 games.

## Later cores

Use the N64 experience to choose the next original core. A sensible candidate is
GBA or an N64-generation peer; this is a future decision, not implementation.

| Family | Target catalogue |
| --- | --- |
| Nintendo | N64, GBC, GBA, GameCube, Wii, Wii U, Switch, Switch 2 |
| Sony | PlayStation, PS2, PSP, PS3, Vita, PS4, PS5 |
| Microsoft | Xbox, Xbox 360, Xbox One, Xbox Series X/S |
| Sega | Saturn, Dreamcast |
| SNK | Neo Geo Pocket / Color |
| Bandai | WonderSwan / Color |
| Nokia | N-Gage |

The catalogue includes N64-generation peers even if released before N64. It is
a starting scope, not an exhaustive historical inventory: obscure systems,
plug-and-play devices, microconsoles, and hardware revisions need explicit
scoping later. The long-term ambition can expand without pretending those cores
already exist. DS, DSi, and 3DS-family systems remain excluded.

Do not infer modern-console feasibility from an older core. Switch 2 remains a
research target with no boot path, compatibility claim, or schedule.
