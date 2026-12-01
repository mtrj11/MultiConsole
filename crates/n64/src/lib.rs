//! Original N64 CPU diagnostic prototype. Commercial cartridge boot is not implemented.
mod bus;
mod cartridge;
mod cpu;
mod error;

pub use bus::{Bus, RAM_SIZE};
pub use cartridge::{ByteOrder, Cartridge, Header, MAX_ROM_SIZE};
pub use cpu::{Cpu, Step};
use emulator_core::{Emulator, RunReport, StopReason, System};
pub use error::Error;

pub const PROGRAM_ENTRY: u64 = 0xffff_ffff_8000_0400;
pub const DEMO_RESULT_ADDRESS: u64 = 0xffff_ffff_8000_0200;

/// Sum 1 through 10; store 55 in RAM; stop with BREAK. Entirely original code.
pub const DEMO_WORDS: &[u32] = &[
    0x2408_000a, // addiu t0, zero, 10
    0x2409_0000, // addiu t1, zero, 0
    0x0128_4821, // addu  t1, t1, t0
    0x2508_ffff, // addiu t0, t0, -1
    0x1500_fffd, // bne   t0, zero, loop
    0x0000_0000, // nop (branch delay slot)
    0x3c0a_8000, // lui   t2, 0x8000
    0xad49_0200, // sw    t1, 0x0200(t2)
    0x0000_000d, // break
];

pub fn demo_program() -> Vec<u8> {
    DEMO_WORDS
        .iter()
        .flat_map(|word| word.to_be_bytes())
        .collect()
}

pub struct N64 {
    cpu: Cpu,
    bus: Bus,
    initial_program: Vec<u8>,
    stopped: Option<StopReason>,
}

impl N64 {
    /// Raw, big-endian instructions loaded at a fixed debugger entry point.
    /// This deliberately does not skip cartridge boot and claim compatibility.
    pub fn from_program(program: Vec<u8>) -> Result<Self, Error> {
        if program.is_empty() || !program.len().is_multiple_of(4) {
            return Err(Error::Program(
                "expected a nonempty sequence of big-endian 32-bit instructions".into(),
            ));
        }
        let mut bus = Bus::default();
        bus.load_program(PROGRAM_ENTRY, &program)?;
        Ok(Self {
            cpu: Cpu::new(PROGRAM_ENTRY),
            bus,
            initial_program: program,
            stopped: None,
        })
    }

    pub fn cpu(&self) -> &Cpu {
        &self.cpu
    }
    pub fn bus(&self) -> &Bus {
        &self.bus
    }

    pub fn step(&mut self) -> Result<Step, Error> {
        if let Some(StopReason::Breakpoint { pc, code }) = self.stopped {
            return Ok(Step::Breakpoint { pc, code });
        }
        let result = self.cpu.step(&mut self.bus)?;
        if let Step::Breakpoint { pc, code } = result {
            self.stopped = Some(StopReason::Breakpoint { pc, code });
        }
        Ok(result)
    }
}

impl Emulator for N64 {
    type Error = Error;

    fn system(&self) -> &'static System {
        emulator_core::system("n64").unwrap()
    }

    fn reset(&mut self) {
        self.bus.clear_ram();
        self.bus
            .load_program(PROGRAM_ENTRY, &self.initial_program)
            .expect("previously validated program");
        self.cpu = Cpu::new(PROGRAM_ENTRY);
        self.stopped = None;
    }

    fn run(&mut self, instruction_budget: u64) -> Result<RunReport, Error> {
        if let Some(reason) = &self.stopped {
            return Ok(RunReport {
                instructions: 0,
                reason: reason.clone(),
            });
        }
        for index in 0..instruction_budget {
            if let Step::Breakpoint { pc, code } = self.step()? {
                return Ok(RunReport {
                    instructions: index + 1,
                    reason: StopReason::Breakpoint { pc, code },
                });
            }
        }
        Ok(RunReport {
            instructions: instruction_budget,
            reason: StopReason::InstructionBudget,
        })
    }
}
