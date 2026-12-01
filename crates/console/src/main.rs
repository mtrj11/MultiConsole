use emulator_core::{Emulator, RunReport, StopReason, SYSTEMS};
use n64::{Cartridge, Step, DEMO_RESULT_ADDRESS, MAX_ROM_SIZE, N64, RAM_SIZE};
use std::{
    env,
    fs::File,
    io::{Read, Write},
    path::Path,
    process::ExitCode,
};

const HELP: &str = "MultiConsole — Rust frontend and experimental N64 CPU, v0.1.0

Play games using configured Libretro cores or standalone emulators.
The original N64 CPU diagnostic remains available as a separate experiment.

Usage:
  multiconsole gui
  multiconsole profiles
  multiconsole library
  multiconsole import SYSTEM PATH [--profile ID]
  multiconsole run SYSTEM PATH [--profile ID]
  multiconsole systems
  multiconsole demo [--trace] [--steps COUNT]
  multiconsole inspect n64 PATH
  multiconsole write-demo PATH
  multiconsole run-program n64 PATH [--trace] [--steps COUNT]

run-program executes RAW big-endian MIPS instructions at 0xffffffff80000400.
BREAK stops the debugger. --steps defaults to 100000 (maximum 10000000).
run uses a configured external emulator; it does not use the experimental CPU.
DS, DSi and 3DS families are excluded. Configure other consoles with profiles.
Exit codes: 0 completed, 1 invalid input/core fault, 2 instruction budget reached.
";

#[derive(Debug)]
struct Options {
    trace: bool,
    steps: u64,
}

fn options(args: &[String]) -> Result<Options, String> {
    let mut result = Options {
        trace: false,
        steps: 100_000,
    };
    let mut steps_seen = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--trace" if !result.trace => result.trace = true,
            "--steps" if !steps_seen => {
                let value = args.next().ok_or("--steps needs a count")?;
                result.steps = value.parse().map_err(|_| "--steps must be an integer")?;
                if !(1..=10_000_000).contains(&result.steps) {
                    return Err("--steps must be between 1 and 10000000".into());
                }
                steps_seen = true;
            }
            _ => return Err(format!("unknown or duplicate option: {arg}")),
        }
    }
    if result.trace && result.steps > 100_000 {
        return Err("trace runs are limited to 100000 instructions".into());
    }
    Ok(result)
}

fn require_n64(id: &str) -> Result<(), String> {
    let system = emulator_core::system(id).ok_or_else(|| {
        format!("unknown or excluded system '{id}'; use 'systems' to list the roadmap")
    })?;
    if system.id != "n64" {
        return Err(format!(
            "{} has no implemented core ({})",
            system.name, system.status
        ));
    }
    Ok(())
}

fn read_bounded(path: &Path, max: usize) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err("input must be a regular file".into());
    }
    if metadata.len() > max as u64 {
        return Err(format!("input exceeds the {max}-byte limit"));
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > max {
        return Err(format!("input exceeds the {max}-byte limit"));
    }
    Ok(bytes)
}

fn execute(machine: &mut N64, options: &Options) -> Result<RunReport, String> {
    if !options.trace {
        return machine.run(options.steps).map_err(|e| e.to_string());
    }
    for index in 0..options.steps {
        let pc = machine.cpu().pc();
        let word = u32::from_be_bytes(machine.bus().read(pc).map_err(|e| e.to_string())?);
        let before = *machine.cpu().registers();
        let outcome = machine.step().map_err(|e| e.to_string())?;
        print!("{index:06}  {pc:016x}  {word:08x}");
        for (register, (&old, &new)) in before.iter().zip(machine.cpu().registers()).enumerate() {
            if old != new {
                print!("  r{register:02}={new:016x}");
            }
        }
        println!();
        if let Step::Breakpoint { pc, code } = outcome {
            return Ok(RunReport {
                instructions: index + 1,
                reason: StopReason::Breakpoint { pc, code },
            });
        }
    }
    Ok(RunReport {
        instructions: options.steps,
        reason: StopReason::InstructionBudget,
    })
}

fn print_report(report: &RunReport) -> u8 {
    match report.reason {
        StopReason::Breakpoint { pc, code } => {
            println!(
                "Stopped at BREAK {code} (PC {pc:#018x}) after {} instructions.",
                report.instructions
            );
            0
        }
        StopReason::InstructionBudget => {
            println!(
                "Instruction budget reached after {} instructions; program has not completed.",
                report.instructions
            );
            2
        }
    }
}

fn run(args: &[String]) -> Result<u8, String> {
    let Some(command) = args.first().map(String::as_str) else {
        print!("{HELP}");
        return Ok(0);
    };
    match command {
        "gui" if args.len() == 1 => {
            let exe = env::current_exe().map_err(|e| e.to_string())?;
            let desktop = exe.with_file_name(if cfg!(windows) {
                "multiconsole-desktop.exe"
            } else {
                "multiconsole-desktop"
            });
            if !desktop.is_file() {
                return Err("Desktop frontend not built. Run cargo build --workspace.".into());
            }
            std::process::Command::new(desktop)
                .spawn()
                .map_err(|e| e.to_string())?;
        }
        "profiles" if args.len() == 1 => {
            let store = frontend_core::Store::open(&frontend_core::default_home())?;
            for profile in &store.settings.profiles {
                let status = store
                    .settings
                    .readiness(profile)
                    .map(|_| "files found".into())
                    .unwrap_or_else(|e| e);
                println!(
                    "{} | {} | {} | {}",
                    profile.id, profile.system, profile.name, status
                );
            }
        }
        "library" if args.len() == 1 => {
            let store = frontend_core::Store::open(&frontend_core::default_home())?;
            for game in &store.library.games {
                println!(
                    "{} | {} | {} | {}",
                    game.id,
                    game.system,
                    game.title,
                    game.path.display()
                );
            }
        }
        "run" | "import" if args.len() == 3 || args.len() == 5 => {
            if emulator_core::system(&args[1]).is_none() {
                return Err(format!("Unknown or excluded console: {}", args[1]));
            }
            let selected = if args.len() == 5 {
                if args[3] != "--profile" {
                    return Err("Expected --profile ID".into());
                }
                Some(args[4].as_str())
            } else {
                None
            };
            let mut store = frontend_core::Store::open(&frontend_core::default_home())?;
            let profile = store
                .settings
                .profiles
                .iter()
                .find(|p| p.system == args[1] && selected.is_none_or(|id| id == p.id))
                .ok_or_else(|| {
                    format!(
                        "No configured profile for {}. Add one in the desktop app.",
                        args[1]
                    )
                })?
                .clone();
            let path = std::path::PathBuf::from(&args[2]);
            if !path.exists() {
                return Err(format!("Game path not found: {}", path.display()));
            }
            if command == "run" && !path.is_file() {
                return Err("run requires a game file, not a folder".into());
            }
            let result = frontend_core::import_paths(&[path], &profile)?;
            for warning in &result.warnings {
                eprintln!("Warning: {warning}");
            }
            if command == "import" {
                let count = store.library.merge(result.games);
                store.save_library()?;
                println!("Imported {count} games.");
            } else {
                let game = result
                    .games
                    .into_iter()
                    .next()
                    .ok_or("No supported game file found for this profile")?;
                let plan = frontend_core::LaunchPlan::prepare(
                    &store.home,
                    &store.settings,
                    &profile,
                    &game,
                )?;
                println!(
                    "Launching {} with {}. Log: {}",
                    game.title,
                    profile.name,
                    plan.log_path.display()
                );
                let mut session = plan.spawn(game.title.clone())?;
                let id = game.id.clone();
                store.library.merge(vec![game]);
                if let Some(game) = store.library.games.iter_mut().find(|g| g.id == id) {
                    game.last_played = Some(frontend_core::now_seconds());
                }
                if let Err(error) = store.save_library() {
                    eprintln!("Warning: {error}");
                }
                let status = session.wait()?;
                if !status.success() {
                    return Err(format!(
                        "Emulator exited with {status}. See {}",
                        plan.log_path.display()
                    ));
                }
            }
        }
        "help" | "--help" | "-h" if args.len() == 1 => print!("{HELP}"),
        "--version" if args.len() == 1 => println!("multiconsole {}", env!("CARGO_PKG_VERSION")),
        "systems" if args.len() == 1 => {
            println!("{:<13} {:<26} {:<10} STATUS", "ID", "CONSOLE", "FAMILY");
            for system in SYSTEMS {
                println!(
                    "{:<13} {:<26} {:<10} {}",
                    system.id, system.name, system.family, system.status
                );
            }
            println!(
                "\nStatuses above describe original cores. Use 'profiles' for external emulator integrations. DS/DSi/3DS families excluded."
            );
        }
        "demo" => {
            let options = options(&args[1..])?;
            let mut machine = N64::from_program(n64::demo_program()).map_err(|e| e.to_string())?;
            println!("N64 CPU diagnostic: sum 1 through 10, write the result to RDRAM, BREAK.");
            let report = execute(&mut machine, &options)?;
            let exit = print_report(&report);
            if exit != 0 {
                return Ok(exit);
            }
            let result = u32::from_be_bytes(
                machine
                    .bus()
                    .read(DEMO_RESULT_ADDRESS)
                    .map_err(|e| e.to_string())?,
            );
            if result != 55 {
                return Err(format!("diagnostic failed: expected 55, got {result}"));
            }
            println!("PASS: RAM[{DEMO_RESULT_ADDRESS:#018x}] = 55.");
        }
        "inspect" if args.len() == 3 => {
            require_n64(&args[1])?;
            let bytes = read_bounded(Path::new(&args[2]), MAX_ROM_SIZE)?;
            let cart = Cartridge::parse(bytes).map_err(|e| e.to_string())?;
            println!("Title:       {}", cart.header.title);
            println!("Format:      {}", cart.source_order);
            println!("Size:        {} bytes", cart.bytes().len());
            println!("Entry point: {:#010x}", cart.header.entry_point);
            println!(
                "CRC1 / CRC2: {:08x} / {:08x} (stored values; not verified)",
                cart.header.crc1, cart.header.crc2
            );
            println!("Country:     {:#04x}", cart.header.country_code);
            println!("Revision:    {}", cart.header.revision);
            println!("Header inspected only. Cartridge boot is not implemented.");
        }
        "write-demo" if args.len() == 2 => {
            let mut file = File::options()
                .write(true)
                .create_new(true)
                .open(&args[1])
                .map_err(|e| format!("cannot create {}: {e}", args[1]))?;
            file.write_all(&n64::demo_program())
                .map_err(|e| e.to_string())?;
            println!(
                "Wrote 36 bytes of raw diagnostic instructions to {}.",
                args[1]
            );
        }
        "run-program" if args.len() >= 3 => {
            require_n64(&args[1])?;
            let options = options(&args[3..])?;
            let bytes = read_bounded(Path::new(&args[2]), RAM_SIZE - 0x400)?;
            if matches!(
                bytes.get(..4),
                Some(
                    [0x80, 0x37, 0x12, 0x40] | [0x37, 0x80, 0x40, 0x12] | [0x40, 0x12, 0x37, 0x80]
                )
            ) {
                return Err("this is an N64 cartridge, not a raw diagnostic program; use 'inspect n64 PATH'. Cartridge boot is not implemented".into());
            }
            let mut machine = N64::from_program(bytes).map_err(|e| e.to_string())?;
            println!(
                "N64 raw CPU diagnostic mode. No graphics, audio, firmware, or cartridge boot."
            );
            return Ok(print_report(&execute(&mut machine, &options)?));
        }
        _ => {
            return Err(format!(
                "invalid command or arguments: {command}. Use --help"
            ))
        }
    }
    Ok(0)
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("Error: {error}");
            ExitCode::FAILURE
        }
    }
}
