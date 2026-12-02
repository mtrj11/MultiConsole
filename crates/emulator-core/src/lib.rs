//! Shared contracts for independently implemented console cores.
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    CpuPrototype,
    Planned,
    Research,
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::CpuPrototype => "CPU prototype (no games)",
            Self::Planned => "planned; no core",
            Self::Research => "research; no core",
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct System {
    pub id: &'static str,
    pub name: &'static str,
    pub family: &'static str,
    pub status: Status,
}

macro_rules! systems {
    ($(($id:literal, $name:literal, $family:literal, $status:ident)),* $(,)?) => {
        pub const SYSTEMS: &[System] = &[$(System {
            id: $id, name: $name, family: $family, status: Status::$status,
        }),*];
    };
}

// Scope catalogue, NOT a claim of compatibility. Includes N64-generation peers.
systems![
    ("n64", "Nintendo 64", "Nintendo", CpuPrototype),
    ("gb", "Game Boy", "Nintendo", Planned),
    ("gbc", "Game Boy Color", "Nintendo", Planned),
    ("gba", "Game Boy Advance", "Nintendo", Planned),
    ("gamecube", "GameCube", "Nintendo", Planned),
    ("wii", "Wii", "Nintendo", Planned),
    ("wiiu", "Wii U", "Nintendo", Research),
    ("switch", "Switch", "Nintendo", Research),
    ("switch2", "Switch 2", "Nintendo", Research),
    ("ps1", "PlayStation", "Sony", Planned),
    ("ps2", "PlayStation 2", "Sony", Planned),
    ("psp", "PlayStation Portable", "Sony", Planned),
    ("ps3", "PlayStation 3", "Sony", Research),
    ("vita", "PlayStation Vita", "Sony", Research),
    ("ps4", "PlayStation 4", "Sony", Research),
    ("ps5", "PlayStation 5", "Sony", Research),
    ("xbox", "Xbox", "Microsoft", Research),
    ("xbox360", "Xbox 360", "Microsoft", Research),
    ("xboxone", "Xbox One", "Microsoft", Research),
    ("xboxseries", "Xbox Series X / S", "Microsoft", Research),
    ("saturn", "Saturn", "Sega", Planned),
    ("dreamcast", "Dreamcast", "Sega", Planned),
    ("ngp", "Neo Geo Pocket / Color", "SNK", Planned),
    ("wonderswan", "WonderSwan / Color", "Bandai", Planned),
    ("ngage", "N-Gage", "Nokia", Research),
];

pub fn system(id: &str) -> Option<&'static System> {
    SYSTEMS
        .iter()
        .find(|system| system.id.eq_ignore_ascii_case(id))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    InstructionBudget,
    Breakpoint { pc: u64, code: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    pub instructions: u64,
    pub reason: StopReason,
}

/// Instruction counts are work budgets, not emulated clock cycles.
/// Future cores can add video/audio contracts when actual devices exist.
pub trait Emulator {
    type Error: std::error::Error;
    fn system(&self) -> &'static System;
    fn reset(&mut self);
    fn run(&mut self, instruction_budget: u64) -> Result<RunReport, Self::Error>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_unique_and_excludes_requested_systems() {
        for (i, system) in SYSTEMS.iter().enumerate() {
            assert!(!["ds", "dsi", "3ds", "2ds"].contains(&system.id));
            assert!(!SYSTEMS[..i].iter().any(|s| s.id == system.id));
        }
        assert_eq!(system("N64").unwrap().status, Status::CpuPrototype);
        assert_eq!(system("switch2").unwrap().status, Status::Research);
    }
}
