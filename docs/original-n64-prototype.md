# MultiConsole

> Archived original milestone. Use [the current README](../README.md) for the
> desktop frontend and current toolchain instructions.

An original emulator project written in Rust. The first milestone is a working
**N64 integer CPU diagnostic interpreter**, with a shared interface for future
console cores. **It cannot boot commercial games yet.**

The long-term scope is the N64 generation through Switch 2, including other
console families and handhelds. DS, DSi, and the 3DS family (including 2DS) are
excluded. Supporting every console is a multi-year engineering effort; a console
listed in the catalogue is a roadmap entry, not a working emulator.

## Run on this Windows machine

Rust is installed in `.tools` inside this project. The setup does not modify your
global PATH. From PowerShell in the project directory:

```powershell
.\scripts\dev.ps1 run '--' demo
.\scripts\dev.ps1 run '--' demo --trace
.\scripts\dev.ps1 run '--' systems
.\scripts\dev.ps1 test --workspace
.\scripts\dev.ps1 build --release
```

After building, run the executable directly:

```powershell
.\target\release\multiconsole.exe demo
.\target\release\multiconsole.exe --help
```

On a new Windows machine without Rust, run `.\scripts\setup-rust.ps1` first
(downloads the official Rust GNU toolchain). On any platform with Rust 1.85 or
newer already installed, use ordinary `cargo` commands instead of `dev.ps1`.
The source has no third-party Rust dependencies and uses no unsafe Rust.
When using the PowerShell helper, quote the `'--'` separator as shown so that
PowerShell forwards it to Cargo. Native `cargo` does not need that workaround.

Expected demo output:

```text
N64 CPU diagnostic: sum 1 through 10, write the result to RDRAM, BREAK.
Stopped at BREAK 0 (PC 0xffffffff80000420) after 45 instructions.
PASS: RAM[0xffffffff80000200] = 55.
```

This result comes from executing guest MIPS instructions, including a loop with
branch delay slots, and reading the guest's memory write. It is not a canned
result. The source program is in [examples/sum.asm](examples/sum.asm).

## Commands

| Command | Behavior |
| --- | --- |
| `systems` | Lists current core status and future console targets. |
| `demo [--trace] [--steps COUNT]` | Executes and verifies the original CPU diagnostic. |
| `write-demo PATH` | Exports the 36-byte diagnostic; refuses to overwrite an existing file. |
| `run-program n64 PATH [--trace] [--steps COUNT]` | Loads raw big-endian instructions into RDRAM and executes them. |
| `inspect n64 PATH` | Reads a cartridge header and recognizes `.z64`, `.v64`, or `.n64` byte order from its contents. |
| `run SYSTEM PATH` | Reports that game execution is unavailable. No console currently supports this command. |

Examples:

```powershell
.\scripts\dev.ps1 run '--' write-demo diagnostic.bin
.\scripts\dev.ps1 run '--' run-program n64 diagnostic.bin --trace
.\scripts\dev.ps1 run '--' inspect n64 "C:\Games\example.z64"
```

`run-program` is a debugger facility, not an N64 cartridge loader. Programs begin
at `0xffffffff80000400`, with zeroed registers and 8 MiB of zeroed RAM. Instructions
and data are big-endian. Use KSEG0/KSEG1 addresses for RAM, keep data out of the
program's instructions, and end with `BREAK`. `BREAK` stops the host debugger;
hardware exception delivery is not implemented. There are no operating-system
services, syscalls, video, audio, or controller input.

Execution is bounded: the default is 100,000 instructions, the maximum is
10,000,000, and trace mode is limited to 100,000. The limit counts instructions,
not hardware cycles. Exit codes are 0 for completion, 1 for an input/core error,
and 2 for an exhausted instruction budget. Reaching a budget is not a successful
diagnostic run.

## Implemented

- 32 64-bit general-purpose registers, immutable register zero, HI/LO, and PC.
- A VR4300 integer instruction subset: arithmetic, logic, comparisons, shifts,
  multiplication/division, direct and indirect jumps, branches and branch-likely
  annulment, and aligned byte/halfword/word/doubleword loads and stores.
- 32-bit result sign extension, signed overflow detection, and branch delay slots.
- Big-endian 8 MiB RDRAM and uncached diagnostic access through KSEG0/KSEG1 aliases.
- A read-only cartridge mapping in the bus and a standalone cartridge header reader.
- Byte-order normalization for big-endian, byte-swapped, and little-endian ROMs.
- Step/run/reset interfaces, instruction tracing, bounded execution, and useful faults.
- Unit and integration tests for CPU behavior, the memory bus, cartridge parsing,
  CLI errors, and the complete diagnostic path.

CRC fields are displayed as stored metadata; cartridge checksums are not verified.
The inspector accepts a header-sized file for testing, so inspection does not
prove that a cartridge dump is complete or bootable.

## Not implemented

N64 boot ROM/PIF/CIC handling, CP0, TLB, exceptions and interrupts, floating point,
unaligned merge loads/stores, LL/SC, caches and hardware timing, RSP/RDP, DMA and
peripheral interfaces, graphics, audio, controllers, saves, a desktop GUI, and
all non-N64 cores. Unsupported opcodes and unmapped accesses produce errors.
The prototype is not a full ISA validator; reserved instruction-field behavior
and hardware undefined cases are not conformance-tested.

No firmware, keys, game files, or existing emulator cores are bundled.

## Layout and development

```text
crates/emulator-core   Console catalogue and common execution contract
crates/n64             CPU, bus, cartridge parser, and diagnostic machine
crates/console         Command-line frontend
examples               Original diagnostic assembly listing
docs                   Architecture and staged roadmap
scripts                Local Windows toolchain setup and Cargo wrapper
```

```powershell
.\scripts\dev.ps1 fmt --all '--' --check
.\scripts\dev.ps1 clippy --workspace --all-targets '--' -D warnings
.\scripts\dev.ps1 test --workspace
```

See [the architecture](docs/architecture.md) and [roadmap](docs/roadmap.md).

## References

The integer interpreter is original code developed with the
[NEC VR4300/VR4305/VR4310 User's Manual, chapter 16](https://datasheets.chipdb.org/NEC/Vr-Series/Vr43xx/U10504EJ7V0UMJ1.pdf)
as an instruction reference. The package structure follows
[Cargo workspaces](https://doc.rust-lang.org/cargo/reference/workspaces.html).
Neither reference implies hardware conformance of this prototype.

MIT licensed; see [LICENSE](LICENSE).
