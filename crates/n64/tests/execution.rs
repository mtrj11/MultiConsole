use emulator_core::{Emulator, StopReason};
use n64::{demo_program, Error, DEMO_RESULT_ADDRESS, N64, PROGRAM_ENTRY};

fn program(words: &[u32]) -> N64 {
    N64::from_program(words.iter().flat_map(|word| word.to_be_bytes()).collect()).unwrap()
}
fn i(op: u32, rs: u32, rt: u32, immediate: u16) -> u32 {
    (op << 26) | (rs << 21) | (rt << 16) | immediate as u32
}
fn r(rs: u32, rt: u32, rd: u32, shift: u32, function: u32) -> u32 {
    (rs << 21) | (rt << 16) | (rd << 11) | (shift << 6) | function
}

#[test]
fn demo_executes_loop_and_writes_55_in_45_instructions() {
    let mut machine = N64::from_program(demo_program()).unwrap();
    let report = machine.run(100).unwrap();
    assert_eq!(report.instructions, 45);
    assert!(matches!(
        report.reason,
        StopReason::Breakpoint { code: 0, .. }
    ));
    assert_eq!(
        machine.bus().read::<4>(DEMO_RESULT_ADDRESS).unwrap(),
        55u32.to_be_bytes()
    );
    assert_eq!(machine.run(100).unwrap().instructions, 0);
    machine.reset();
    assert_eq!(machine.cpu().pc(), PROGRAM_ENTRY);
    assert_eq!(
        machine.bus().read::<4>(DEMO_RESULT_ADDRESS).unwrap(),
        [0; 4]
    );
    assert_eq!(machine.run(100).unwrap(), report);
}

#[test]
fn taken_branch_executes_delay_slot_and_skips_fallthrough() {
    let mut machine = program(&[i(4, 0, 0, 2), i(9, 0, 1, 7), i(9, 0, 1, 99), 13]);
    assert_eq!(machine.run(10).unwrap().instructions, 3);
    assert_eq!(machine.cpu().registers()[1], 7);
}

#[test]
fn untaken_branch_executes_delay_slot_but_likely_annuls_it() {
    for (op, expected, instructions) in [(5, 7, 3), (21, 0, 2)] {
        let mut machine = program(&[i(op, 0, 0, 2), i(9, 0, 1, 7), 13, 13]);
        assert_eq!(machine.run(10).unwrap().instructions, instructions);
        assert_eq!(machine.cpu().registers()[1], expected);
    }
}

#[test]
fn jump_and_link_preserves_return_address_and_delay_slot() {
    let target = ((PROGRAM_ENTRY + 16) >> 2) as u32 & 0x03ff_ffff;
    let mut machine = program(&[
        (3 << 26) | target,
        i(9, 0, 1, 7),
        13,
        0,
        r(31, 0, 0, 0, 8),
        i(9, 0, 2, 9),
    ]);
    assert_eq!(machine.run(10).unwrap().instructions, 5);
    assert_eq!(machine.cpu().registers()[31], PROGRAM_ENTRY + 8);
    assert_eq!(machine.cpu().registers()[1], 7);
    assert_eq!(machine.cpu().registers()[2], 9);
}

#[test]
fn word_operations_sign_extend_but_doublewords_preserve_64_bits() {
    let mut machine = program(&[
        i(9, 0, 0, 123),
        i(9, 0, 1, 0xffff),
        r(0, 1, 2, 0, 2),     // srl r2, r1, 0 => sign-extended word
        r(0, 1, 3, 0, 0x3e),  // dsrl32 r3, r1, 0 => 0x00000000ffffffff
        i(0xb, 3, 4, 0xffff), // sltiu uses a sign-extended immediate
        i(0xc, 1, 5, 0xffff),
        13,
    ]);
    machine.run(20).unwrap();
    let regs = machine.cpu().registers();
    assert_eq!(regs[0], 0);
    assert_eq!(regs[1], u64::MAX);
    assert_eq!(regs[2], u64::MAX);
    assert_eq!(regs[3], u32::MAX as u64);
    assert_eq!(regs[4], 1);
    assert_eq!(regs[5], 0xffff);
}

#[test]
fn overflow_and_unsupported_instructions_do_not_commit_cpu_state() {
    let mut machine = program(&[i(0xf, 0, 1, 0x7fff), i(0xd, 1, 1, 0xffff), i(8, 1, 1, 1)]);
    machine.run(2).unwrap();
    let pc = machine.cpu().pc();
    assert!(matches!(
        machine.step(),
        Err(Error::ArithmeticOverflow { .. })
    ));
    assert_eq!(machine.cpu().pc(), pc);
    assert_eq!(machine.cpu().registers()[1], 0x7fff_ffff);
    let mut unsupported = program(&[0x4000_0000]); // MFC0: CP0 not implemented
    assert!(matches!(
        unsupported.step(),
        Err(Error::UnsupportedInstruction { .. })
    ));
    assert_eq!(unsupported.cpu().pc(), PROGRAM_ENTRY);
}

#[test]
fn memory_loads_sign_extend_and_zero_extend_correctly() {
    let mut machine = program(&[
        i(0xf, 0, 1, 0x8000),
        i(9, 0, 2, 0xffff),
        i(0x2b, 1, 2, 0x200),
        i(0x20, 1, 3, 0x200),
        i(0x24, 1, 4, 0x200),
        i(0x21, 1, 5, 0x200),
        i(0x25, 1, 6, 0x200),
        i(0x23, 1, 7, 0x200),
        i(0x27, 1, 8, 0x200),
        i(0x3f, 1, 2, 0x208),
        i(0x37, 1, 9, 0x208),
        13,
    ]);
    machine.run(20).unwrap();
    let regs = machine.cpu().registers();
    for index in [3, 5, 7, 9] {
        assert_eq!(regs[index], u64::MAX);
    }
    assert_eq!(regs[4], 0xff);
    assert_eq!(regs[6], 0xffff);
    assert_eq!(regs[8], 0xffff_ffff);
}

#[test]
fn multiply_and_divide_have_word_sign_extension_and_no_host_panics() {
    let mut machine = program(&[
        i(9, 0, 1, 0xfff9),
        i(9, 0, 2, 3),
        r(1, 2, 0, 0, 0x18),
        r(0, 0, 3, 0, 0x12),
        r(0, 0, 4, 0, 0x10),
        r(1, 2, 0, 0, 0x1a),
        r(0, 0, 5, 0, 0x12),
        r(0, 0, 6, 0, 0x10),
        r(1, 0, 0, 0, 0x1a),
        13,
    ]);
    machine.run(20).unwrap();
    let regs = machine.cpu().registers();
    assert_eq!(regs[3], (-21i64) as u64);
    assert_eq!(regs[4], u64::MAX);
    assert_eq!(regs[5], (-2i64) as u64);
    assert_eq!(regs[6], u64::MAX);
    assert_eq!(machine.cpu().lo, 1);
    assert_eq!(machine.cpu().hi, (-7i64) as u64);
    let mut overflow = program(&[
        i(0xf, 0, 1, 0x8000),
        i(9, 0, 2, 0xffff),
        r(1, 2, 0, 0, 0x1a),
        13,
    ]);
    overflow.run(10).unwrap();
    assert_eq!(overflow.cpu().lo, i32::MIN as i64 as u64);
    assert_eq!(overflow.cpu().hi, 0);
}

#[test]
fn budgets_allow_pause_resume_and_zero_work() {
    let mut machine = program(&[i(4, 0, 0, 0xffff), 0]);
    assert_eq!(machine.run(0).unwrap().instructions, 0);
    for _ in 0..3 {
        assert_eq!(
            machine.run(101).unwrap().reason,
            StopReason::InstructionBudget
        );
    }
}

#[test]
fn delay_slot_faults_preserve_pending_branch() {
    let mut machine = program(&[i(4, 0, 0, 2), i(0x23, 0, 1, 0), 0, 13]);
    machine.step().unwrap();
    for _ in 0..2 {
        assert!(matches!(machine.step(), Err(Error::Unmapped { .. })));
        assert_eq!(machine.cpu().pc(), PROGRAM_ENTRY + 4);
        assert!(machine.cpu().in_delay_slot());
    }
}

#[test]
fn rejects_branch_in_delay_slot_and_malformed_programs() {
    let mut machine = program(&[i(4, 0, 0, 1), i(4, 0, 0, 1), 13]);
    machine.step().unwrap();
    assert!(matches!(
        machine.step(),
        Err(Error::BranchInDelaySlot { .. })
    ));
    assert!(N64::from_program(vec![]).is_err());
    assert!(N64::from_program(vec![0; 3]).is_err());
    assert!(N64::from_program(vec![0; n64::RAM_SIZE]).is_err());
}
