//! Interpreter for a subset of the VR4300 integer instruction set.
//! Exceptions are reported to the debugger; CP0 exception vectors are not emulated.
use crate::{Bus, Error};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Continue,
    Breakpoint { pc: u64, code: u32 },
}

#[derive(Debug, Clone)]
pub struct Cpu {
    registers: [u64; 32],
    pub hi: u64,
    pub lo: u64,
    pc: u64,
    next_pc: u64,
    delay_slot: bool,
}

fn sign32(value: u32) -> u64 {
    value as i32 as i64 as u64
}

impl Cpu {
    pub fn new(entry: u64) -> Self {
        Self {
            registers: [0; 32],
            hi: 0,
            lo: 0,
            pc: entry,
            next_pc: entry.wrapping_add(4),
            delay_slot: false,
        }
    }

    pub fn pc(&self) -> u64 {
        self.pc
    }
    pub fn registers(&self) -> &[u64; 32] {
        &self.registers
    }
    pub fn in_delay_slot(&self) -> bool {
        self.delay_slot
    }

    fn set(&mut self, register: usize, value: u64) {
        if register != 0 {
            self.registers[register] = value;
        }
    }

    pub fn step(&mut self, bus: &mut Bus) -> Result<Step, Error> {
        let instruction = u32::from_be_bytes(bus.read(self.pc)?);
        // Commit register/PC state only after the instruction succeeds.
        // Stores perform one checked write and have no later fallible operation.
        let mut candidate = self.clone();
        let outcome = candidate.execute(instruction, bus)?;
        *self = candidate;
        Ok(outcome)
    }

    fn branch(&mut self, taken: bool, likely: bool, target: u64) {
        if taken {
            self.next_pc = target;
            self.delay_slot = true;
        } else if likely {
            self.pc = self.next_pc;
            self.next_pc = self.next_pc.wrapping_add(4);
        } else {
            self.delay_slot = true;
        }
    }

    fn execute(&mut self, instruction: u32, bus: &mut Bus) -> Result<Step, Error> {
        let pc = self.pc;
        let opcode = instruction >> 26;
        let rs = ((instruction >> 21) & 31) as usize;
        let rt = ((instruction >> 16) & 31) as usize;
        let rd = ((instruction >> 11) & 31) as usize;
        let shift = (instruction >> 6) & 31;
        let function = instruction & 63;
        let immediate = instruction as u16;
        let signed = immediate as i16 as i64 as u64;
        let a = self.registers[rs];
        let b = self.registers[rt];
        let address = a.wrapping_add(signed);
        let target = pc.wrapping_add(4).wrapping_add(signed.wrapping_shl(2));
        let unsupported = || Error::UnsupportedInstruction { pc, instruction };
        let overflow = || Error::ArithmeticOverflow { pc };

        let control_flow =
            matches!(opcode, 1..=7 | 20..=23) || (opcode == 0 && matches!(function, 8 | 9));
        if self.delay_slot && control_flow {
            return Err(Error::BranchInDelaySlot { pc });
        }
        self.pc = self.next_pc;
        self.next_pc = self.next_pc.wrapping_add(4);
        self.delay_slot = false;

        match opcode {
            0 => match function {
                0x00 => self.set(rd, sign32((b as u32) << shift)), // SLL / NOP
                0x02 => self.set(rd, sign32((b as u32) >> shift)),
                0x03 => self.set(rd, sign32(((b as i32) >> shift) as u32)),
                0x04 => self.set(rd, sign32((b as u32) << (a & 31))),
                0x06 => self.set(rd, sign32((b as u32) >> (a & 31))),
                0x07 => self.set(rd, sign32(((b as i32) >> (a & 31)) as u32)),
                0x08 | 0x09 => {
                    if function == 9 {
                        self.set(rd, pc.wrapping_add(8));
                    }
                    self.branch(true, false, a);
                }
                0x0c => return Err(Error::Syscall { pc }),
                0x0d => {
                    return Ok(Step::Breakpoint {
                        pc,
                        code: (instruction >> 6) & 0xfffff,
                    })
                }
                0x0f => {} // SYNC: interpreter has synchronous, uncached memory.
                0x10 => self.set(rd, self.hi),
                0x11 => self.hi = a,
                0x12 => self.set(rd, self.lo),
                0x13 => self.lo = a,
                0x14 => self.set(rd, b << (a & 63)),
                0x16 => self.set(rd, b >> (a & 63)),
                0x17 => self.set(rd, ((b as i64) >> (a & 63)) as u64),
                0x18 | 0x19 => {
                    let product = if function == 0x18 {
                        (a as i32 as i64).wrapping_mul(b as i32 as i64) as u64
                    } else {
                        (a as u32 as u64) * (b as u32 as u64)
                    };
                    self.lo = sign32(product as u32);
                    self.hi = sign32((product >> 32) as u32);
                }
                0x1a => {
                    let (a, b) = (a as i32, b as i32);
                    let (quotient, remainder) = if b == 0 {
                        (if a < 0 { 1 } else { -1 }, a)
                    } else if a == i32::MIN && b == -1 {
                        (i32::MIN, 0)
                    } else {
                        (a / b, a % b)
                    };
                    self.lo = sign32(quotient as u32);
                    self.hi = sign32(remainder as u32);
                }
                0x1b => {
                    let (a, b) = (a as u32, b as u32);
                    let (quotient, remainder) = match a.checked_div(b) {
                        Some(quotient) => (quotient, a % b),
                        None => (u32::MAX, a),
                    };
                    self.lo = sign32(quotient);
                    self.hi = sign32(remainder);
                }
                0x1c | 0x1d => {
                    let product = if function == 0x1c {
                        (a as i64 as i128).wrapping_mul(b as i64 as i128) as u128
                    } else {
                        (a as u128) * (b as u128)
                    };
                    self.lo = product as u64;
                    self.hi = (product >> 64) as u64;
                }
                0x1e => {
                    let (a, b) = (a as i64, b as i64);
                    let (quotient, remainder) = if b == 0 {
                        (if a < 0 { 1 } else { -1 }, a)
                    } else if a == i64::MIN && b == -1 {
                        (i64::MIN, 0)
                    } else {
                        (a / b, a % b)
                    };
                    self.lo = quotient as u64;
                    self.hi = remainder as u64;
                }
                0x1f => {
                    let (quotient, remainder) = match a.checked_div(b) {
                        Some(quotient) => (quotient, a % b),
                        None => (u64::MAX, a),
                    };
                    self.lo = quotient;
                    self.hi = remainder;
                }
                0x20 => self.set(
                    rd,
                    sign32((a as i32).checked_add(b as i32).ok_or_else(overflow)? as u32),
                ),
                0x21 => self.set(rd, sign32((a as u32).wrapping_add(b as u32))),
                0x22 => self.set(
                    rd,
                    sign32((a as i32).checked_sub(b as i32).ok_or_else(overflow)? as u32),
                ),
                0x23 => self.set(rd, sign32((a as u32).wrapping_sub(b as u32))),
                0x24 => self.set(rd, a & b),
                0x25 => self.set(rd, a | b),
                0x26 => self.set(rd, a ^ b),
                0x27 => self.set(rd, !(a | b)),
                0x2a => self.set(rd, u64::from((a as i64) < (b as i64))),
                0x2b => self.set(rd, u64::from(a < b)),
                0x2c => self.set(
                    rd,
                    (a as i64).checked_add(b as i64).ok_or_else(overflow)? as u64,
                ),
                0x2d => self.set(rd, a.wrapping_add(b)),
                0x2e => self.set(
                    rd,
                    (a as i64).checked_sub(b as i64).ok_or_else(overflow)? as u64,
                ),
                0x2f => self.set(rd, a.wrapping_sub(b)),
                0x38 => self.set(rd, b << shift),
                0x3a => self.set(rd, b >> shift),
                0x3b => self.set(rd, ((b as i64) >> shift) as u64),
                0x3c => self.set(rd, b << (shift + 32)),
                0x3e => self.set(rd, b >> (shift + 32)),
                0x3f => self.set(rd, ((b as i64) >> (shift + 32)) as u64),
                _ => return Err(unsupported()),
            },
            0x01 => {
                if !matches!(rt, 0..=3 | 16..=19) {
                    return Err(unsupported());
                }
                let taken = if rt & 1 == 0 {
                    (a as i64) < 0
                } else {
                    (a as i64) >= 0
                };
                if rt & 16 != 0 {
                    self.set(31, pc.wrapping_add(8));
                }
                self.branch(taken, rt & 2 != 0, target);
            }
            0x02 | 0x03 => {
                if opcode == 3 {
                    self.set(31, pc.wrapping_add(8));
                }
                let target =
                    (pc.wrapping_add(4) & !0x0fff_ffff) | ((instruction as u64 & 0x03ff_ffff) << 2);
                self.branch(true, false, target);
            }
            0x04..=0x07 | 0x14..=0x17 => {
                let taken = match opcode & 3 {
                    0 => a == b,
                    1 => a != b,
                    2 => (a as i64) <= 0,
                    _ => (a as i64) > 0,
                };
                self.branch(taken, opcode & 0x10 != 0, target);
            }
            0x08 => self.set(
                rt,
                sign32(
                    (a as i32)
                        .checked_add(immediate as i16 as i32)
                        .ok_or_else(overflow)? as u32,
                ),
            ),
            0x09 => self.set(rt, sign32((a as u32).wrapping_add(signed as u32))),
            0x0a => self.set(rt, u64::from((a as i64) < (signed as i64))),
            0x0b => self.set(rt, u64::from(a < signed)),
            0x0c => self.set(rt, a & immediate as u64),
            0x0d => self.set(rt, a | immediate as u64),
            0x0e => self.set(rt, a ^ immediate as u64),
            0x0f => self.set(rt, sign32((immediate as u32) << 16)),
            0x18 => self.set(
                rt,
                (a as i64).checked_add(signed as i64).ok_or_else(overflow)? as u64,
            ),
            0x19 => self.set(rt, a.wrapping_add(signed)),
            0x20 => self.set(rt, i8::from_be_bytes(bus.read(address)?) as i64 as u64),
            0x21 => self.set(rt, i16::from_be_bytes(bus.read(address)?) as i64 as u64),
            0x23 => self.set(rt, sign32(u32::from_be_bytes(bus.read(address)?))),
            0x24 => self.set(rt, u8::from_be_bytes(bus.read(address)?) as u64),
            0x25 => self.set(rt, u16::from_be_bytes(bus.read(address)?) as u64),
            0x27 => self.set(rt, u32::from_be_bytes(bus.read(address)?) as u64),
            0x28 => bus.write(address, (b as u8).to_be_bytes())?,
            0x29 => bus.write(address, (b as u16).to_be_bytes())?,
            0x2b => bus.write(address, (b as u32).to_be_bytes())?,
            0x37 => self.set(rt, u64::from_be_bytes(bus.read(address)?)),
            0x3f => bus.write(address, b.to_be_bytes())?,
            _ => return Err(unsupported()),
        }
        Ok(Step::Continue)
    }
}
