//! The processor's exceptions, resets and watchdog, first with small programs
//! made for it, then with the real firmware (`-- --include-ignored`, with
//! `ND75_FIRMWARE` set).

use nd75_emu::{find_firmware, Emu, ResetReason};

/// Thumb halfwords: `main` at 0x200, then each handler 0x200 apart from 0x800.
struct Program {
    main: &'static [u16],
    handlers: &'static [(usize, &'static [u16])],
}

fn start(p: &Program) -> Emu {
    let mut image = vec![0xFF; 0x4_0000];
    let mut word = |at: usize, v: u32| image[at..at + 4].copy_from_slice(&v.to_le_bytes());
    word(0, 0x2000_2000);
    word(4, 0x201);
    for (n, (vector, _)) in p.handlers.iter().enumerate() {
        word(4 * vector, 0x801 + 0x200 * n as u32);
    }
    let code = std::iter::once((0x200, p.main)).chain(
        p.handlers
            .iter()
            .enumerate()
            .map(|(n, h)| (0x800 + 0x200 * n, h.1)),
    );
    for (at, halves) in code {
        for (i, h) in halves.iter().enumerate() {
            image[at + 2 * i..][..2].copy_from_slice(&h.to_le_bytes());
        }
    }
    Emu::new(image)
}

/// The letters the program wrote: a count at 0x100 and the letters after it.
fn log(e: &Emu) -> String {
    (0..e.peek(0x100).min(32))
        .map(|i| char::from(e.peek(0x101 + usize::from(i))))
        .collect()
}

// Assembled from the source in each test's comment.
const NESTING: Program = Program {
    main: &[
        0x2000, 0x0200, 0x3080, 0x0200, 0x3040, 0x0200, 0x3080, 0x21E0, 0x0209, 0x3100, 0x0209,
        0x31E4, 0x0209, 0x3100, 0x6008, 0x2000, 0x0200, 0x3000, 0x0200, 0x3000, 0x0200, 0x3007,
        0x21E0, 0x0209, 0x3100, 0x0209, 0x31E1, 0x0209, 0x3100, 0x6008, 0x2000, 0x0200, 0x3000,
        0x0200, 0x3000, 0x0200, 0x3001, 0x21E0, 0x0209, 0x3100, 0x0209, 0x31E2, 0x0209, 0x3100,
        0x6008, 0xB672, 0x2000, 0x0200, 0x3000, 0x0200, 0x3000, 0x0200, 0x3002, 0x21E0, 0x0209,
        0x3100, 0x0209, 0x31E2, 0x0209, 0x3100, 0x6008, 0x2120, 0x0209, 0x3100, 0x0209, 0x3101,
        0x0209, 0x3100, 0x780A, 0x3201, 0x700A, 0x1889, 0x2070, 0x7008, 0x21E0, 0x0209, 0x3100,
        0x0209, 0x31E2, 0x0209, 0x3100, 0x680B, 0x2120, 0x0209, 0x3100, 0x0209, 0x3102, 0x0209,
        0x3100, 0x600B, 0xB662, 0x2120, 0x0209, 0x3100, 0x0209, 0x3101, 0x0209, 0x3100, 0x780A,
        0x3201, 0x700A, 0x1889, 0x2071, 0x7008, 0xB672, 0x2000, 0x0200, 0x3000, 0x0200, 0x3000,
        0x0200, 0x3001, 0x21E0, 0x0209, 0x3100, 0x0209, 0x31E2, 0x0209, 0x3100, 0x6008, 0x2000,
        0x0200, 0x3000, 0x0200, 0x3000, 0x0200, 0x3001, 0x21E0, 0x0209, 0x3100, 0x0209, 0x31E2,
        0x0209, 0x3180, 0x6008, 0xB662, 0xDF00, 0x2010, 0x0200, 0x3000, 0x0200, 0x3000, 0x0200,
        0x3000, 0x21E0, 0x0209, 0x3100, 0x0209, 0x31ED, 0x0209, 0x3104, 0x6008, 0xF3BF, 0x8F6F,
        0x2120, 0x0209, 0x3100, 0x0209, 0x3101, 0x0209, 0x3100, 0x780A, 0x3201, 0x700A, 0x1889,
        0x202E, 0x7008, 0xE7FE,
    ],
    handlers: &[
        (
            16,
            &[
                0xB500, 0x2120, 0x0209, 0x3100, 0x0209, 0x3101, 0x0209, 0x3100, 0x780A, 0x3201,
                0x700A, 0x1889, 0x2061, 0x7008, 0x2000, 0x0200, 0x3000, 0x0200, 0x3000, 0x0200,
                0x3002, 0x21E0, 0x0209, 0x3100, 0x0209, 0x31E2, 0x0209, 0x3100, 0x6008, 0xF3BF,
                0x8F6F, 0x2120, 0x0209, 0x3100, 0x0209, 0x3101, 0x0209, 0x3100, 0x780A, 0x3201,
                0x700A, 0x1889, 0x2062, 0x7008, 0x2000, 0x0200, 0x3000, 0x0200, 0x3000, 0x0200,
                0x3004, 0x21E0, 0x0209, 0x3100, 0x0209, 0x31E2, 0x0209, 0x3100, 0x6008, 0xF3BF,
                0x8F6F, 0x2120, 0x0209, 0x3100, 0x0209, 0x3101, 0x0209, 0x3100, 0x780A, 0x3201,
                0x700A, 0x1889, 0x2063, 0x7008, 0xBD00,
            ],
        ),
        (
            17,
            &[
                0x2120, 0x0209, 0x3100, 0x0209, 0x3101, 0x0209, 0x3100, 0x780A, 0x3201, 0x700A,
                0x1889, 0x2078, 0x7008, 0x4770,
            ],
        ),
        (
            18,
            &[
                0x2120, 0x0209, 0x3100, 0x0209, 0x3101, 0x0209, 0x3100, 0x780A, 0x3201, 0x700A,
                0x1889, 0x2064, 0x7008, 0x4770,
            ],
        ),
        (
            11,
            &[
                0x2120, 0x0209, 0x3100, 0x0209, 0x3101, 0x0209, 0x3100, 0x780A, 0x3201, 0x700A,
                0x1889, 0x2073, 0x7008, 0x4770,
            ],
        ),
        (
            14,
            &[
                0x2120, 0x0209, 0x3100, 0x0209, 0x3101, 0x0209, 0x3100, 0x780A, 0x3201, 0x700A,
                0x1889, 0x2076, 0x7008, 0x4770,
            ],
        ),
    ],
};
const LATENCY: Program = Program {
    main: &[
        0x2000, 0x0200, 0x3000, 0x0200, 0x30FF, 0x0200, 0x30FF, 0x21E0, 0x0209, 0x3100, 0x0209,
        0x31E0, 0x0209, 0x3114, 0x6008, 0x2000, 0x0200, 0x3000, 0x0200, 0x3000, 0x0200, 0x3000,
        0x21E0, 0x0209, 0x3100, 0x0209, 0x31E0, 0x0209, 0x3118, 0x6008, 0x2000, 0x0200, 0x3000,
        0x0200, 0x3000, 0x0200, 0x3005, 0x21E0, 0x0209, 0x3100, 0x0209, 0x31E0, 0x0209, 0x3110,
        0x6008, 0x2000, 0x0200, 0x3000, 0x0200, 0x3000, 0x0200, 0x3001, 0x21E0, 0x0209, 0x3100,
        0x0209, 0x31E1, 0x0209, 0x3100, 0x6008, 0x25E0, 0x022D, 0x3500, 0x022D, 0x35E0, 0x022D,
        0x3518, 0x26E0, 0x0236, 0x3600, 0x0236, 0x36E2, 0x0236, 0x3600, 0x2701, 0xBF00, 0xBF00,
        0x682C, 0x6037, 0xE7FE,
    ],
    handlers: &[(
        16,
        &[
            0x6828, 0x1A20, 0x2120, 0x0209, 0x3100, 0x0209, 0x3102, 0x0209, 0x3100, 0x6008, 0x4770,
        ],
    )],
};
const RESET: Program = Program {
    main: &[
        0x2120, 0x0209, 0x3100, 0x0209, 0x3103, 0x0209, 0x3100, 0x6808, 0x2801, 0xD022, 0x2001,
        0x6008, 0xF000, 0xF81D, 0x2120, 0x0209, 0x3100, 0x0209, 0x3101, 0x0209, 0x3100, 0x780A,
        0x3201, 0x700A, 0x1889, 0x2072, 0x7008, 0x2005, 0x0200, 0x30FA, 0x0200, 0x3000, 0x0200,
        0x3004, 0x21E0, 0x0209, 0x3100, 0x0209, 0x31ED, 0x0209, 0x310C, 0x6008, 0xE7FE, 0xDE00,
        0x4770, 0x2120, 0x0209, 0x3100, 0x0209, 0x3101, 0x0209, 0x3100, 0x780A, 0x3201, 0x700A,
        0x1889, 0x2052, 0x7008, 0xE7FE,
    ],
    handlers: &[(
        3,
        &[
            0x4668, 0x6981, 0x3102, 0x6181, 0x4677, 0x2120, 0x0209, 0x3100, 0x0209, 0x3101, 0x0209,
            0x3100, 0x780A, 0x3201, 0x700A, 0x1889, 0x2048, 0x7008, 0x4738,
        ],
    )],
};
const LOCKUP: Program = Program {
    main: &[0xDE00, 0xE7FE],
    handlers: &[(3, &[0xDE01, 0xE7FE])],
};
const LOCKUP_WATCHED: Program = Program {
    main: &[
        0x2000, 0x0200, 0x3000, 0x0200, 0x3000, 0x0200, 0x303E, 0x2140, 0x0209, 0x3101, 0x0209,
        0x3100, 0x0209, 0x3108, 0x6008, 0x205A, 0x0200, 0x30FA, 0x0200, 0x3000, 0x0200, 0x3001,
        0x2140, 0x0209, 0x3101, 0x0209, 0x3100, 0x0209, 0x3100, 0x6008, 0xDE00, 0xE7FE,
    ],
    handlers: &[(3, &[0xDE01, 0xE7FE])],
};
const FED: Program = Program {
    main: &[
        0x2000, 0x0200, 0x3000, 0x0200, 0x3000, 0x0200, 0x303E, 0x2140, 0x0209, 0x3101, 0x0209,
        0x3100, 0x0209, 0x3108, 0x6008, 0x205A, 0x0200, 0x30FA, 0x0200, 0x3000, 0x0200, 0x3001,
        0x2140, 0x0209, 0x3101, 0x0209, 0x3100, 0x0209, 0x3100, 0x6008, 0x205A, 0x0200, 0x30FA,
        0x0200, 0x3055, 0x0200, 0x30AA, 0x2140, 0x0209, 0x3101, 0x0209, 0x3100, 0x0209, 0x310C,
        0x6008, 0xE7FD,
    ],
    handlers: &[],
};
const HUNG: Program = Program {
    main: &[
        0x2000, 0x0200, 0x3000, 0x0200, 0x3000, 0x0200, 0x303E, 0x2140, 0x0209, 0x3101, 0x0209,
        0x3100, 0x0209, 0x3108, 0x6008, 0x205A, 0x0200, 0x30FA, 0x0200, 0x3000, 0x0200, 0x3001,
        0x2140, 0x0209, 0x3101, 0x0209, 0x3100, 0x0209, 0x3100, 0x6008, 0xE7FE,
    ],
    handlers: &[],
};
const UNMODELED: Program = Program {
    main: &[
        0x2000, 0x0200, 0x3000, 0x0200, 0x3000, 0x0200, 0x3011, 0x2140, 0x0209, 0x3101, 0x0209,
        0x3180, 0x0209, 0x3100, 0x6008, 0x2140, 0x0209, 0x3101, 0x0209, 0x3180, 0x0209, 0x3104,
        0x6808, 0xE7FE,
    ],
    handlers: &[],
};

#[test]
fn priorities_nesting_primask_svc_and_pendsv() {
    // IRQ0 and IRQ2 at priority 0x80, IRQ1 at 0x40. IRQ0 logs 'a', pends
    // IRQ1 (which interrupts it: 'x'), logs 'b', pends IRQ2 (which waits),
    // logs 'c'; IRQ2 then logs 'd'. Under PRIMASK IRQ1 waits past 'p'. A
    // pending interrupt cleared by ICPR never runs. Then SVC and PendSV.
    let mut e = start(&NESTING);
    e.run_ms(1);
    assert_eq!(e.stopped(), None);
    assert_eq!(e.hard_fault(), None);
    assert_eq!(log(&e), "axbcdpxqsv.");
    // ISPR as read while IRQ1 waited.
    assert_eq!(e.peek(0x200), 2);
}

#[test]
fn an_exception_is_entered_in_16_cycles() {
    // ldr r4,[CVR]; str to ISPR; the handler reads CVR at once: 2 cycles
    // for each access and 16 for the entry.
    let mut e = start(&LATENCY);
    e.run_ms(1);
    assert_eq!((e.stopped(), e.peek(0x200)), (None, 20));
}

#[test]
fn a_hard_fault_can_be_handled_and_a_reset_asked_for() {
    let mut e = start(&RESET);
    e.run_ms(1);
    // Fault, handler, back; then a reset that keeps the memory's flag.
    assert_eq!(log(&e), "HrR");
    assert_eq!((e.stopped(), e.restarts()), (None, 1));
    let r = e.last_restart().unwrap();
    assert_eq!(r.reason, ResetReason::SystemReset);
    let f = r.fault.as_ref().unwrap();
    assert!(f.what.contains("undefined"), "{}", f.what);
    // The call that led there.
    assert!(f.trail.iter().any(|(_, to)| *to == f.pc), "{:x?}", f);
}

#[test]
fn a_lockup_stops_unless_the_watchdog_runs() {
    let mut e = start(&LOCKUP);
    e.run_ms(1000);
    let f = e.stopped().unwrap();
    assert!(f.what.starts_with("locked up"), "{}", f.what);
    assert_eq!(e.restarts(), 0);

    let mut e = start(&LOCKUP_WATCHED);
    e.run_ms(300);
    assert_eq!((e.stopped(), e.restarts()), (None, 1));
    let r = e.last_restart().unwrap();
    assert_eq!(r.reason, ResetReason::Watchdog);
    assert!(r.fault.is_some());
}

#[test]
fn the_watchdog_bites_when_it_is_not_fed() {
    let mut e = start(&FED);
    e.run_ms(1000);
    assert_eq!(e.restarts(), 0);
    let mut e = start(&HUNG);
    // (0x3E + 1) x 128 cycles of 32 kHz: 252 ms.
    e.run_ms(251);
    assert_eq!(e.restarts(), 0);
    e.run_ms(2);
    let r = e.last_restart().unwrap();
    assert_eq!((r.reason, r.millis), (ResetReason::Watchdog, 252));
    // And again, each time round.
    e.run_ms(1000);
    assert_eq!(e.restarts(), 4);
}

#[test]
fn registers_with_nothing_behind_them_are_listed() {
    let mut e = start(&UNMODELED);
    e.run_ms(1);
    let a: Vec<_> = e
        .unmodeled()
        .iter()
        .map(|a| (a.address, a.write, a.value, a.count))
        .collect();
    assert_eq!(
        a,
        [(0x4001_8000, true, 0x11, 1), (0x4001_8004, false, 0, 1)]
    );
}

// The real firmware.

fn firmware() -> Vec<u8> {
    let path = std::env::var_os("ND75_FIRMWARE").expect("ND75_FIRMWARE is not set");
    let file = std::fs::read(path).expect("ND75_FIRMWARE cannot be read");
    find_firmware(&file).expect("no V1.03 image in ND75_FIRMWARE")
}

/// The first instruction of the main loop, which feeds the watchdog.
const MAIN_LOOP: usize = 0x7C6;

fn patched(at: usize, op: u16) -> Emu {
    let mut f = firmware();
    f[at..at + 2].copy_from_slice(&op.to_le_bytes());
    Emu::new(f)
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_changed_firmware_that_hangs_is_reset_by_the_watchdog() {
    // b . at the top of the main loop. The interrupts go on.
    let mut e = patched(MAIN_LOOP, 0xE7FE);
    e.run_ms(4000);
    assert_eq!(e.stopped(), None);
    assert!(e.restarts() >= 2, "{}", e.restarts());
    let r = e.last_restart().unwrap();
    assert_eq!((r.reason, &r.fault), (ResetReason::Watchdog, &None));
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_changed_firmware_that_crashes_reboots_itself() {
    // udf at the top of the main loop: V1.03's HardFault handler asks for a
    // reset.
    let mut e = patched(MAIN_LOOP, 0xDE00);
    e.run_ms(4000);
    assert_eq!(e.stopped(), None);
    assert!(e.restarts() >= 2, "{}", e.restarts());
    let r = e.last_restart().unwrap();
    assert_eq!(r.reason, ResetReason::SystemReset);
    let f = r.fault.as_ref().unwrap();
    assert_eq!(f.pc as usize, MAIN_LOOP);
    assert!(!f.trail.is_empty());
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn minutes_of_random_keys_with_no_fault_and_nothing_unmodeled() {
    let mut e = Emu::new(firmware());
    e.run_ms(3000);
    let mut x = 0x2545_F491_4F6C_DD1D_u64;
    let mut random = |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    let mut held = Vec::new();
    while e.millis() < 180_000 {
        let slot = random(100) as usize;
        if held.len() < 4 && random(3) != 0 {
            e.key(slot, true);
            held.push(slot);
        } else if !held.is_empty() {
            e.key(held.swap_remove(random(held.len() as u64) as usize), false);
        }
        e.run_ms(random(120) + 1);
        e.host.reports.iter_mut().for_each(|r| r.clear());
        assert_eq!(e.stopped(), None);
        assert_eq!((e.restarts(), e.hard_fault()), (0, None), "{}", e.millis());
    }
    assert_eq!(e.unmodeled(), []);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn it_sleeps_on_the_radio_with_the_watchdog_off_and_a_key_wakes_it() {
    let f = firmware();
    // Matrix position (column, row) to key slot.
    let slot = |column: usize, row: usize| usize::from(f[0x1462C + column * 8 + row]);
    let (fun, r, a) = (slot(10, 5), slot(4, 2), slot(1, 3));
    let mut e = Emu::new(f.clone());
    e.run_ms(3000);
    // Fn+R: 2.4G.
    for (key, down) in [(fun, true), (r, true), (r, false), (fun, false)] {
        e.key(key, down);
        e.run_ms(60);
    }
    assert_eq!(e.link_mode(), 2);
    while !e.asleep() && e.millis() < 2_000_000 {
        e.run_ms(1000);
    }
    let slept_at = e.millis();
    assert!(e.asleep(), "still awake after {slept_at} ms");
    // Far past the watchdog's 252 ms.
    e.run_ms(10_000);
    assert!(e.asleep());
    assert_eq!((e.stopped(), e.restarts(), e.hard_fault()), (None, 0, None));
    e.key(a, true);
    e.run_ms(100);
    assert!(!e.asleep(), "slept at {slept_at} ms");
    e.key(a, false);
    e.run_ms(2000);
    assert_eq!((e.stopped(), e.restarts(), e.hard_fault()), (None, 0, None));
    assert_eq!(e.unmodeled(), []);
}
