use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Cartridge(String),
    Program(String),
    Unmapped { address: u64, write: bool },
    Misaligned { address: u64, alignment: usize },
    ReadOnly { address: u64 },
    UnsupportedInstruction { pc: u64, instruction: u32 },
    BranchInDelaySlot { pc: u64 },
    ArithmeticOverflow { pc: u64 },
    Syscall { pc: u64 },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cartridge(message) => write!(f, "invalid N64 cartridge: {message}"),
            Self::Program(message) => write!(f, "invalid diagnostic program: {message}"),
            Self::Unmapped { address, write } => write!(
                f,
                "unmapped {} at {address:#018x}; MMIO/TLB are not implemented",
                if *write { "write" } else { "read" }
            ),
            Self::Misaligned { address, alignment } => write!(
                f,
                "address {address:#018x} requires {alignment}-byte alignment"
            ),
            Self::ReadOnly { address } => {
                write!(f, "write to read-only cartridge at {address:#018x}")
            }
            Self::UnsupportedInstruction { pc, instruction } => write!(
                f,
                "unsupported instruction {instruction:#010x} at PC {pc:#018x}"
            ),
            Self::BranchInDelaySlot { pc } => {
                write!(f, "branch in delay slot at PC {pc:#018x} is unsupported")
            }
            Self::ArithmeticOverflow { pc } => write!(f, "integer overflow at PC {pc:#018x}"),
            Self::Syscall { pc } => write!(
                f,
                "SYSCALL at PC {pc:#018x}; exception delivery is not implemented"
            ),
        }
    }
}

impl std::error::Error for Error {}
