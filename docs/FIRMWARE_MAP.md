# ND75 ISO firmware V1.03: function map (static analysis)

Chip: Sonix SN32F290 (Cortex-M0, Thumb-1). Image: 262144 bytes, taken from the
V1.03 updater (`...V1.03_20250611_0x25FD.exe`, file offset 0x1baa4c). Checked:
the 16-bit word sum of the image is 0x25FD, so it is the image the filename names.
Disassembly: `llvm-objdump -d --triple=thumbv6m` on the raw image, then reading by
hand. Nothing was flashed, run on a keyboard or sent anywhere.

Confidence: H = read end to end, M = read, one link inferred, L = plausible only,
U = not decoded. "Name" is my own label, the firmware has no symbols.
Addresses are image offsets (`0x...` code, `0x2000....` RAM, `0x4...` peripheral).
Companion file: `docs/FIRMWARE_NOTES.md` (earlier rounds; this file does not repeat
them but corrects a few points, see section 16).

One tool beyond reading: the pure-computation LED routines were run in a sandboxed
Cortex-M0 emulator (Unicorn, on the analysis machine only, peripherals stubbed,
no USB, no device) to check my reading of the lighting maths. Where a number below
says "emulated" it came from that. The harness is in the scratch directory
`/tmp/claude-0/s/350644806591/scratchpad/fmtools` (`emu.py`, `led.py`, `viz2.py`);
it is not part of the repo.

## Contents

1. Image layout and flash map
2. Vector table and interrupt handlers
3. Start-up, clock, timers, watchdog, time base
4. Main loop and tick
5. Key matrix scan, key path, Fn handling, key entry kinds
6. USB: descriptors, ISR, endpoints
7. HID command engine (opcode table)
8. Flash driver and page map
9. LED engine (architecture, tables, output stage)
10. The lighting modes, one by one (per-mode maths)
11. Second light (10-LED chain), indicators, per-key mode
12. Screen, SPI, menu
13. Radio UART protocol
14. Battery, I2C, RTC
15. Sleep and wake
16. Macro player, bootloader hand-off, factory reset
17. Answers to the open unknowns
18. Corrections to FIRMWARE_NOTES.md
19. Open questions and undecoded parts
20. Appendix: ROM tables, RAM variable index, function index

---

## 1. Image layout and flash map

| Range | Content | Conf |
|---|---|---|
| 0x0000-0x00BF | vector table (48 words) | H |
| 0x00C0-0x0193 | reset tail, scatter-load copy (`0xC8`), C start (`0x12C`), ROM-bootloader jump (`0x14C`) | H |
| 0x0194-0x14390 | application code (about 80 KB), literal pools between functions | H |
| 0x14390-0x14537 | USB descriptors (device, config, HID report descriptors) | H (notes) |
| 0x14538-0x148CB | USB strings ("SONiX", "ND75"), BT name constant `ND75` at 0x148C8/0x148CC | H (notes) |
| 0x148C4... | bitmask table for rows (`0x148C4`), LED tables (see section 20) | H |
| 0x1493E-0x15520 | LED/effect ROM tables (palette, column maps, wave tables), slot-to-LED table at 0x1511C (144 bytes) | H |
| 0x7000, 0x7400 | ROM defaults for pages 0x8000 / 0x8400 (copied at factory reset) | H (notes) |
| 0x7FFE, 0x7FFF | data bytes inside the code area: `0x0C`, `0x53` (=83, the LED count used by every per-LED loop) | H |
| 0x8000-0x8FFF | user state area (below) | H |

Run-time flash map (1 KB pages; the flash driver refuses writes below 0x8000, see
section 8):

| Page | Use | Opcode |
|---|---|---|
| 0x8000 | runtime state (magic 0xA5, effect, brightness, speed, link mode, BT slot, OS mode, menu cursor, Win-lock mask, second-light preset); written by `0xDEEE` | 0xF0 saves it |
| 0x8080-0x8500 | 10 per-LED palette slots (dormant on-keyboard editor) | none |
| 0x8800 | dormant key-sequence store (4 x 64 B) | none |
| 0x8F80 | device info (VID 36B5, PID 2BA7, version) | 0x05 |
| 0x9000 | settings (64 B, `AA 55` at 62/63) | 0x16 / 0x17 |
| 0x9400 | base keymap | 0x10 / 0x11 |
| 0x9800 | RGB state (16 B) | 0x12 / 0x13 |
| 0x9C00 | per-key colours (576 B) | 0x22 / 0x23 |
| 0xA000-0xABFF | macros (table of offsets at 0xA000, events after) | 0x14 / 0x15 |
| 0xAC00 | Fn-layer keymap | 0x26 / 0x27 |
| 0x7000/0x7400 | ROM defaults (code region, never written) | none |

RAM: SRAM 0x20000000-0x20002D98 (initial SP = `0x20002D98`, vector 0). The big
users: LED planes and PWM arrays 0x20001408-0x20001D4C, USB buffers 0x200012D8-
0x20001400, screen/UI state 0x200001A0-0x20000210, radio TX buffer 0x2000260E,
flash page buffer 0x200021EC (1 KB).

---

## 2. Vector table and interrupt handlers (H)

Read from the image (word index = vector number):

| Vec | Address | Name I chose | What it does | Conf |
|---|---|---|---|---|
| 0 | 0x20002D98 | initial SP | | H |
| 1 | `0x13F44` | `Reset` | writes 0x5AFA0031 to 0x40062000 and a few values to 0x4005E000/0x40034000 (clock/peripheral enable, M), then `bx 0xC0`: `0xC0` -> `0xC8` scatter-load (copy .data, zero .bss) -> `0x12C` -> `0x1422E` (C runtime init) -> `0x778` (`main`) | H/M |
| 2, 11, 14 | 0x13F5E, 0x13F62, 0x13F64 | NMI, SVC, PendSV | `b .` (hang) | H |
| 3 | `0x97A` | `HardFault` | `dsb; write AIRCR 0x05FA0004` = SYSRESETREQ, spins. So a hard fault (for example a bad macro index) reboots the keyboard rather than freezing it | H |
| 15 | `0x6F68` | `SysTick_Handler` | clears COUNTFLAG, calls `0x900` (the tick), then a USB-wake debounce (`[0x20000026]`/`[0x20000028]`, 0x5A counts) | H |
| 16 (IRQ0) | `0x962` | supply noise detector (NDT) ISR | clears pending, sets `[0x20000026]` when `0x4006002C` non-zero | H |
| 17 (IRQ1) | `0xF06` | **USB ISR** | reads USB status `0x4005C004`; dispatches: bus reset/suspend (`0xEEC`, `0x12FC`), setup stage (`0x181E`), EP0 OUT = SET_REPORT data (`0x18A6`, contains the bootloader magic test), EP0 IN (`0x194C`), EP1-4 events (`0xEA0`..`0xEBE`) | H (structure), M (per-event names) |
| 18-21, 23, 25-34, 36-40, 42, 43, 45 | 0x13F68 | default handler | `b .` | H |
| 22 (IRQ6) | `0x13A44` | SPI0 DMA done ISR | a picture has reached the panel: raises both chip selects, sets `[0x20000258] = 1` | H |
| 24 (IRQ8) | `0x13ACC` | radio UART ISR | UART at `0x40054000`, RX buffer 0x200025EC, TX buffer 0x2000260E, flags `0x2000025A` | H |
| 35 (IRQ19) | `0x611C` | **matrix scan and LED multiplex timer ISR** | stops the timers (`0x60C0`), reads one key column (`0x388E`) into `0x20001353[col]`, programs the next LED column PWM from the R/G/B arrays (`0x13614`, `0x5D04`, `0x5E08`); after 15 columns sets `[0x20000042]=1` (scan complete) | M-H |
| 41 (IRQ25) | `0x8E18` | watchdog ISR | feeds `0x40010000+0xC` with 0x5AFA55AA, clears an enable bit | M |
| 44, 46, 47 (IRQ28, 30, 31) | `0xD68`, `0xD46`, `0xD24` | GPIO wake ISRs (P3, P1, P0) | clear the latched pin interrupt, set a flag in `0x200012D8+0x10` | M |

---

## 3. Start-up, clock, timers, watchdog, time base

* **Clock (H).** `0x14052` (`ClockInit`): unlocks with 0x5AFA0039 at 0x40062000,
  writes 0x8002 to 0x40060004 (oscillator/PLL enable), waits for the ready bit in
  0x40060008, writes 4 to 0x4006000C (CLKSEL = 4) and waits until it reads back,
  AHB divider 0 (0x40060010 = 0). `0x13FA8` (`SystemCoreClockUpdate`) maps CLKSEL
  to a constant stored in `0x20000260`: 0 -> 12,000,000, 1 -> 32,000, 2 ->
  16,000,000, 3 -> 32,768, **4 -> 48,000,000** (constant `0x02DC6C00`), then divides
  by the AHB divider. So the core clock is **48 MHz** (this settles the 48 vs 24
  question in FIRMWARE_NOTES). The same routine sets flash wait states (0x40062000
  value 0x5AFA0000, 0x...0029 or 0x...0039 by frequency).
* **SysTick (H).** `0x6F58`: LOAD = 23999 (`0x5DBF`), VAL cleared, CTRL = 7 (core clock,
  interrupt on). One tick = 24000 cycles = **0.5 ms** at 48 MHz.
* **Tick fan-out** `0x900` (H, emulated): every tick sets `[0x20000004]`. Every 2nd
  tick (1 ms) it sets `[0x20000003]` and `[0x20000068]`. Every 4th tick (2 ms) it
  sets `[0x20000002]` and runs `0xE00C` (decrements the LED/indicator timers
  `[0x144+0x24]`, `[0x200000F6]`, `[0x200000F8]`, `[0x144+0x26]`) and `0xF010`
  (second-light 10 ms divider). It also calls `0xDD44` (fade divider, section 9),
  `0xDFF4` (LED frame countdown), `0xEFF8` (second-light countdown), `0x6300` (UI
  timer), `0x4B38` (radio link countdown) and `0x13BBA` (UART timer).
* **Derived time units (H).** 2 ms flag -> `[0x20000006]` counts to 50 (`0x53C`) ->
  every **100 ms** it sets `[0x20000005]` (the "100 ms" flag). The idle (sleep)
  countdown `[0x20000100]` is decremented once per `[0x20000005]`, so the
  settings-page sleep presets 600 / 3000 / 18000 are **1 / 5 / 30 minutes** (this
  agrees with the Windows driver's "1, 5, 30 min"; FIRMWARE_NOTES round 2 had 6 s /
  30 s / 3 min, which is wrong).
* **Watchdog (M).** `0x8E54` arms the watchdog at 0x40010000 (key 0x5AFA...,
  reload value 0x3E); the main loop feeds it with `0x5AFA55AA` to `0x4001000C` every
  pass (`0x7C6`). The watchdog ISR at `0x8E18` also feeds it.
* **Pins and other timers.** `0xA58` sets the pin-assignment block at 0x40042000 (PFPA,
  not a timer); `0x13764`/`0x13782`/`0x1364C`/
  `0x13614` enable/disable the CT16/CT32 PWM blocks at 0x40000080, 0x40002080,
  0x40004080, 0x4000A080 and 0x40006000 (LED column drive). Exact register
  meaning U.
* **GPIO init** `0x8D0C` (M) and `0x393C`/`0x3854`/`0x386C` (key matrix pin modes).

## 4. Main loop and tick (H)

`main` = `0x778`. Init order: `0x14052` clock, `0x13FA8` clock constant, `0xA58`
timer, `0x8D0C` GPIO, `0x6F58` SysTick, `0x1368E` peripheral enable, `0xC5E` (UART
and misc), `0x7FA4(0x64)` (100 passes of a watchdog-fed short delay), `0xB086` LED state load from flash (section
9), `0x6334` (UI init), `0xE3D6` (second light load), `0x1FEE`, `0x6D14`, `0x13B7E`
(UART init, divisor 0x1A = 115200 at 48 MHz), `0x8E54` (watchdog), `0xF054` (screen
first draw), `0x13500` (battery init).

Loop at `0x7C6`: feed watchdog; `0x42A` (1 ms/2 ms work, below); if `[0x20000145]`
non-zero `0x3704` (key debounce and events); `0xDB9C` (LED engine) and `0xE876`
(second light) unless the UI state `[0x200001D9]==0xD`; `0x10794` (screen UI state
machine); `0xF0AA` (UI event pump); `0x4448` (radio TX frame builder); then
either `0x194` (wireless / idle loop) when link mode `[0x200000DE]` is non-zero
(BT or 2.4G) or `0x2E4` (USB loop).

`0x42A` (846 bytes, H structure): `[4]` -> `0x2090` (empty). `[3]` (1 ms) -> `0x13A84`
(UART), `0x4316` (HID command state-machine timeout), `0x2092`, `0x6560` (radio RX
frame consumer). `[2]` (2 ms) -> `0x61E4` when UI state is 0xE, key repeat/timers at
`0x6C`..., link-mode actions (`0x4A82`/`0x4A90`/`0x4A9E` set the link command code
sent as UART frame 0xA6), `0x5532`, `0x550E`, `0x12044`; every 50th 2 ms pass the
100 ms work.

`0x2E4` (USB loop): enters the deep-sleep sequence (same as `0x234`) only when the
USB bus is suspended (`[0x200012D8+0x10]` bit 1) or `[0x200000AC]` is set and the
100 ms countdown `[0x20000108]` is 0; otherwise sends pending input
reports through `0xA90`: boot keyboard 8 B (`[0x20000058]`, buffer `0x20000099`),
NKRO 16 B (`[0x2000005C]`, `0x20001380`), consumer 3 B (`[0x2000005A]`,
`0x20000074`), system 2 B (`[0x2000005B]`, `0x20000070`), mouse 5 B
(`[0x20000059]`, `0x2000008C`), vendor report 5 4 B (`[0x2000005D]`, `0x20000080`),
and a 64 B input report on EP4 (`[0x20000031]`, `0x20001298`: the screen-channel chunk ack `01 5A 02 00...`).

`0x194` (wireless loop): the idle countdown. `[0x20000005]` (100 ms) clears; the
link-up report `A6 FF 01` is queued when `[0x200000EF]` (set to 15 on link events)
hits 0; `[0x20000100]` (idle countdown, loaded from the sleep preset by `0x4380`) is
decremented only while no key is down (`[0x20000099]`, `[0x2000009B]` zero), no Fn
(`[0x20000048]`), not charging (`[0x200000E0]`, `[0x20000141]`) and the preset
`[0x200000EE]` is non-zero. At 5 in BT mode it stores `55` to `[0x200000FD]`; at 2
in 2.4G mode it queues `A6 FE 02` ("about to sleep"). At 0: deep sleep (`0x234`):
SysTick off, `0x98C(0x13)`, peripherals off (`0x13764`, `0x13782`, `0x60C0`,
`0x386C`, `0x39B0`), watchdog off, `0xB45C`, GPIO wake setup (`0x6BF4`, `0x7C66`,
`0xDBA`), `wfi`. On wake: `0xEEC`, `0x8E54`, `0x1368E`, `0x393C`, `0x6F58`,
`0x7C90`, `0x4380`, and `A6 FF 01` is queued again if the link flag `[0x200000EB]`
is set (2.4G only). `0x804` is a near-copy of this logic reachable from the USB
path (no caller found, L).

---

## 5. Key matrix scan, key path, Fn handling, key entry kinds

### 5.1 Scan (H structure, M pin names)

* The **matrix scan runs inside the IRQ19 timer ISR `0x611C`**, one column per
  interrupt, interleaved with LED column multiplexing. `0x388E` (`ScanColumn`):
  `0x386C` and `0x3854` set the port pins to inputs/outputs, `0x379E` drives the
  active column (its switch on `[0x2000017E]` sets one bit in a port output
  register +0x24 on P0 0x40044000, P2 0x40048000 or P1 0x40046000), `0x7FD6(8)`
  waits, then it reads six row inputs: P1 bits 14, 15 and 19, P3 bit 19, P0 bits
  19 and 18, packed into a 6-bit row mask (bit0 = row 0).
* 15 columns, 6 rows. The ISR stores each column's row mask in `0x20001353[col]`
  and after column 14 sets `[0x20000042]=1`.
* `0x3704` (`KeyScanPost`, H): copies the 15 raw masks (`0x20001353`) to the debounce
  buffer; per column a counter (`0x20001344`) counts passes and when it reaches
  the debounce threshold the column is accepted. Threshold from settings preset
  `[0x20000051]` via `[0x40+0x11]`: preset 1 -> 2, 3 -> 7, 4 -> 10, 5 -> 14, any
  other (0, 2) -> 3. A changed column calls `0x36B2` (mark) and `0x2440` (find the
  changed bits, build key events); then jumps into `0x2FB4` (press/release
  processing, inside `0x2CD8`).

### 5.2 Key path (H structure, notes round 4 confirmed)

`position -> ROM scancode table 0x146D4 (0x1462C maps matrix to slot) -> Fn swap
0x2FEA (tables 0x1477C/0x147C2/0x14808/0x1483E by OS mode) -> mode keys 0x2CD8 ->
LED/screen keys 0x2798 -> flash keymap lookup 0x24DE -> report builders 0x2176 /
0x20C6 / 0x2018`. Details:

| Routine | Name | What it does | Conf |
|---|---|---|---|
| `0x2FEA` | `FnSwap` | with Fn held replaces the base code by the Fn-table byte | H |
| `0x2CD8` | `ModeKeys` | BT/2.4G/USB chords (state `0xDE`/`0xDF`), Win lock, Fn latch (0xAF) | H |
| `0x2798` | `FnLightKeys` | Fn+effect/colour/brightness/speed, menu navigation 1/2/3, Del backlight, Esc factory reset, second-light keys | H |
| `0x24DE` | `KeymapLookup` | reads the 4-byte entry of the current layer (0x9400, or 0xAC00 when Fn / latch); validity word `55AA0000` at page+0x23C else ROM default (`0x24F0`..`0x2556`) | H |
| `0x2570`..`0x2706` | `EntryDispatch` | switch on entry byte 0 (see 5.3) | H |
| `0x3284`.. | `PostKeymap` | usage 0x92-0x99 shortcuts, 0xAF, 0xB0-0xCF consumer via `0x14884`, 0xA8-0xAA system | H (notes) |
| `0x2176` | `BuildKeyboardReport` | boot report in `0x20000099`, NKRO bitmap in `0x20001380` | M-H |
| `0x20C6`, `0x2018`, `0x2092` | `0x20C6` releases everything; `0x2018` samples the charger pins; `0x2092` is an unused countdown (its start value has no writer) | | H |
| `0x33D0` | `KeyLightReaction` | per-key lighting reaction, depends on the effect id (section 11) | M-H |

### 5.3 Key entry kinds (entry byte 0), dispatch table at `0x258A` (H)

The switch `0x142CE`-style table at `0x258E` has indices 0-8; anything above 8 is
clamped to 8, which jumps to the "swallow" exit `0x2704`.

| Kind | Handler | What it does |
|---|---|---|
| 0 | `0x2704` | nothing: ROM default code stays |
| 1 | `0x259C` | mouse: `[0x20000059]=1`; sub 1 = button mask `& 0x1F` ORed into the report buttons byte `[0x2000008D]` (released: cleared), sub 3 = wheel value into `[0x20000090]` |
| 2 | `0x25D6` | keyboard: usage into `[0x20000046]`, modifier bits into `[0x20000099]`, `[0x20000058]=1` |
| 3 | `0x25F8` | consumer: `[0x2000005A]=1`, usage lo/hi into `0x20000075/76` |
| 4 | `0x260E` | system control: `[0x2000005B]=1`, bits into `0x20000071` |
| 5 | `0x2620` | vendor report: only sub 2 on press: `[0x2000005D]`-style flag `[0x40+0x1D]=1` and report `05 00 id 00` in `0x20000080` (the PC driver acts on it) |
| 6 | `0x2640` | macro: pointer = `0xA000 + *(0xA000 + 4*idx)`; starts the player (section 16.1) |
| **7** | `0x26EC` | three taps: sets `[0x20000062]=1`, `[0x20000066]=1` and keeps the address of the entry; `0x2440` then sends bytes 1..3 as press and release one after the other (H, emulated) |
| 8+ | `0x2704` | swallowed (no effect) |

Usages of a kind-2 entry that become something else (`0x3284`, H, emulated):

| Usage | Result |
|---|---|
| `0x92` / `0x96` | left Alt + Tab / left Alt + Esc |
| `0x93`, `0x97` / `0x94` / `0x95` | Win+E / Win+Tab / Win+Q |
| `0x98` | nothing |
| `0x99` / `0x9A` | Ctrl+Up / Win+Space |
| `0xA8`..`0xAA` | system power down, sleep, wake |
| `0xAF` | Fn, while held |
| `0xB0`..`0xCF` | consumer usage from `0x14884` |

---

## 6. USB (H structure, notes sections 8 and round 6 for descriptors)

* Device: VID 0x36B5, PID 0x2BA7, bcdDevice 0x0103, strings SONiX / ND75.
  Descriptors 0x143A0-0x14537. Four interfaces: IF0 boot keyboard (EP1 IN 0x81, 8 B,
  LED output via SET_REPORT), IF1 composite report IDs 1 NKRO / 2 system / 3
  consumer / 5 vendor / 6 mouse (EP2 IN 0x82), IF2 FF68 screen channel (EP4 IN 0x84
  64 B, OUT 4096 B chunks), IF3 FF13 command channel (EP6 IN 0x86, feature 64 B).
  All `bInterval = 1`.
* USB ISR `0xF06` (section 2). Control transfers: setup parse `0x181E`; EP0 OUT
  data stage `0x18A6` (SET_REPORT body): first it compares the first 8 bytes with
  the bootloader magic (section 16.2), otherwise leaves the 64 bytes in the feature
  buffer `0x200012EC+0x14` and sets state `[0x200012EC+0x12]=4` (data valid); a
  new command is signalled to `0x3FD6` through `[0x2000003C]` bit 0 (the setter was not
  traced, M); EP0 IN `0x194C` handles GET_REPORT, HID class requests and the
  descriptor reads. Endpoint helpers `0x17C0`-`0x1D56`; the EP1-EP4 IN completion
  handlers are `0xEA0`/`0xEB2`/`0xEBE`.
* **Live LED stream inside the ISR** (H): `0x19D2`..`0x1A14` decodes 16 x
  `[slot, A, B, C]` straight into the 16-bit PWM arrays when `[0x200000B2]` (live
  flag) is set.
* Input report senders: `0xA90(ep, len, ptr)` writes the endpoint FIFO (one call
  per report, from `0x2E4`).

## 7. HID command engine

Full opcode table, state machine and hazards are in FIRMWARE_NOTES sections 0-6
(all confirmed again here). Structure verified in this pass:

* `0x3FD6` (`CommandBegin`, 760 bytes): runs when `[0x2000003C]` bit 0 is set and
  byte 0 = 4: calls `0x3E8A(opcode, count)`; result 1 -> reply byte `[3]=1` and
  `[0x200000B0+5] |= 0x11`, else `[3]=0xFF`.
* `0x3E8A` (`BeginHandler`, 332 bytes) switch (H): 0x05, 0x10, 0x11 (erase 0x9400),
  0x12, 0x13 (0x9800), 0x14, 0x15, 0x16, 0x17 (0x9000), 0x18, 0x19, 0x20, 0x22,
  0x23 (0x9C00), 0x26, 0x27 (0xAC00), 0x28, 0x38, 0x72, 0xAB, 0xE0, then
  `0xF0..0xF7` through a second table (`0x3F04`): 0xF0 -> `0xDEEE` save state, 0xF1-F3
  ACK, 0xF4 NACK, 0xF5 clears `[0x2000003C]` bit 1 and arms the live window
  `[0x200000B4]=0x32` (LED read-back), **0xF6 -> `0x3FC2` battery bucket**, 0xF7 NACK). **Every other value returns 0
  = NACK.** `0x01` is not in the list.
* `0x4040` (`SecondStage`, run on the GET that reads the ACK) sets the data state
  `[0x200000B0]` and the packet counter `[0x200000B0+0xC]`; unknown opcodes reset
  it (`0x409A`). `0x3C22` programs write data packets, `0x3D28` reads flash back,
  `0x4316` is the timeout (2000 calls of the 1 ms flag = about 2 s, M),
  `0x42CE` clears.
* `0x3B28`/`0x3B8E`: END handling and the RGB state apply (section 9).

---

## 8. Flash driver and page map

* `0x137E0(addr)` page erase (key 0x5AFA55AA to 0x40010000+0xC first), `0x13814(addr,
  len, src)` program, `0x138FA` read-verify, `0x13782`, `0x13764` peripherals off
  before flash access (M). A write or erase below 0x8000 is refused (H, notes).
* `0x1EAE(addr, src, offset, len)` (`FlashPatch`): copies the whole 1 KB page into
  RAM `0x200021EC`, patches `len` bytes at `offset`, erases, reprograms; if the
  program returns 1 (failure) it spins in `b .` at `0x1EF0` (watchdog reset
  follows, H). Used for state saves (`0xDEEE`, `0xB6A2`) and most config writes.
* `0x1EF4` (`ZeroKeymaps`): erases and zero-fills 0x9400 and 0xAC00 (radio command
  0x1F).
* `0x1DC0` (`FactoryReset`, 238 bytes): described in notes (keymaps zero, settings
  `[6]=2 [8]=2`, 0x8000/0x8400 from the ROM defaults at 0x7000/0x7400; RGB state,
  per-key colours, macros kept).
* `0x1F56` (L): another page-patch helper (256-word copy) with the same lock-up
  on failure.

---

## 9. LED engine: architecture, tables, output stage

All LED code sits in `0xB000-0xE000`; the per-effect functions are `0xB6xx`-`0xD9xx`.

### 9.1 State block `S` = `0x20000144` (H unless noted)

| Offset | Name | Meaning |
|---|---|---|
| 0 | `col` | colour index: 0-7 = palette entry, 8 = rainbow, **0xFF = colour from the RGB state (page 0x9800)**. The app always produces 0xFF (set by `0x3B8E`); Fn+PgDn changes it to 0-8 |
| 1 | `id` | **effect function id** 0-28 (also the key-reaction type for `0x33D0`, which reads it as `[0x20000145]`) |
| 2 | `mode` | mode index 0-19 (20 = per-key). Byte `0x20000146` |
| 3 | `frame` | "a frame is due", set by `0xDFF4` |
| 4 | `recalc` | period recompute flag (`0xB118`) |
| 5, 6, 7 | counters | step counter, sub-state counter, phase (effect specific) |
| 8, 9 | | set to 1 and 0xFF by some inits (unused flags, L) |
| 0xA | `colmax` | max colour index from table 0x14956 |
| 0xB | | per-effect flag (cleared by several inits) |
| 0xD | `fade` | **1 = global fade on** (plane decays 1 per 1.5 ms) |
| 0xE, 0xF, 0x10 | | indicator blink state (`0xB468`) |
| 0x11 | `bidx` | brightness index 0-7 |
| 0x12 | `blevel` | brightness level from `0x151B0`/`0x151B8` (00 30 60 90 C0 FF FF FF) |
| 0x13 | `sidx` | speed index 0-7 |
| 0x14 | `sfac` | speed factor from `0x151C9`/`0x151D1` (FF E1 B9 96 64 4B 28 28) |
| 0x15 | `dir` | direction flag: 1 when the state's direction byte is 1 or 2, else 0 |
| 0x17, 0x18, 0x19 | `ph0..2` | three hue-wheel phases (rainbow effects; start 0x40, 0x80, 0) |
| 0x1A, 0x1B | | colour-test index / test-active |
| 0x1C, 0x1D | | fade divider (`0xDD44`: every 3rd tick) |
| 0x1E | | pause |
| 0x20-0x22 | | `[0x20+2]` = random counter 1..100 for `RandomColour` |
| 0x24, 0x26 | | 2 ms countdowns (blink timers) |
| 0x28 | `base` | base period (ticks, set by each effect init) |
| 0x2A, 0x2C | | countdown and reload = `base * sfac / 400` |
| 0x30 | `flags` | indicator flags: bit0 Num, bit1 Caps, bit2 Scroll, bit3 mode-indicator, bit4/5/6 blinks, bit7 Fn blink |

RAM planes (126 entries each, indexed by physical LED number 0-0x7D):
`R 0x20001B0E`, `G 0x20001B8C`, `B 0x20001C0A` (colour bytes), `plane 0x20001C88`
(intensity 0-255). Final PWM arrays (16-bit, index = LED number, 0x93 entries):
`R 0x2000179C`, `G 0x200018C2`, `B 0x200019E8`.

### 9.2 Output stage `0xB164` (`LedCompose`, H, emulated)

For each of the 83 LEDs (ROM count at 0x7FFF; list `0x149BC`):

`PWM = ((colour * plane) * blevel) >> 16`  (three multiplies of 8-bit values, one
shift). Example, emulated: colour 255, plane 255, brightness level 0xFF -> **253**.
The level table is `00 30 60 90 C0 FF FF FF` (brightness index 0..7); level 0 is
black in every mode including per-key. Special cases applied before the generic
rule:
* `[0x200000AC]` non-zero while in USB mode (link mode 0): all 147 PWM entries zero (`0xB19A`).
* `[0x200000B8]` non-zero (any mode): the first 126 entries zero.
* "limit reached" flash (`[S+0x1B]` != 0, started by `0xE04A(index)`, called with 7 when brightness or speed hits its end stop at `0x2B20`/`0x2B2A`/`0x2B80`): the whole keyboard blinks in palette entry `[S+0x1A]` (7 = white) at full level, 7 half-cycles of 360 ms (flag bit 5 toggles in `0xB468`).
* indicator overrides (`0xB1FE`-`0xB364`, H): LED 0x2B (Q), 0x2C (W), 0x2D (E),
  0x2E (R) blink for Bluetooth slots 1, 2, 3 and 2.4G while pairing/connecting
  (`[0x200000E0] | [0x200000E1]` non-zero, blink phase = flag bit 4 of `S+0x30`):
  BT1 blue `0000FF`, BT2 cyan `00FFFF`, BT3 purple `A020F0`, 2.4G green `00FF00` (the
  BT slot variable `[0x200000DF]` holds the bit mask 1, 2, 4). LED 0x3F (Caps Lock
  key) is white while the host Caps bit is set. LED 0x6A (Left Win) is white while
  the Win-lock indicator (flag bit 3) is on. LED 0x73 (Fn latch, only when settings
  byte 5 is non-zero and the latch `[0x200000D8]` is on) blinks with `R = FF` (the
  PWM array at `0x2000179C` is the red channel, so this is red; FIRMWARE_NOTES says
  blue, which I could not confirm, M).
* the live (`0x20`) window `[0x200000B2]` set: the effect output is skipped and the
  host's values stay.

### 9.3 Frame timing (H, emulated)

Frame period in ticks = `base * sfac / 400`; `sfac` by speed index 0..7 =
255, 225, 185, 150, 100, 75, 40, 40 (the same table for the custom-colour case).
In milliseconds (tick = 0.5 ms) for a base of 300 ticks: 95.6, 84, 69, 56, 37.5,
28, 15, 15. The app's speed 1..5 maps to index 1..5. The global fade (`fade`=1)
subtracts 1 from every plane byte every 3 ticks (1.5 ms): full to dark in 382 ms.
Base periods per effect id are listed in section 10.

### 9.4 Dispatch (H)

* **Mode init** `0xD9AC` (`ModeInit`), switch on `S[2]` (table at `0xD9C8`):
  mode 0 `0xD976`, 1 `0xD904`, 2 `0xD874`, 3 `0xD2A6`, 4 `0xD32E`, 5 `0xD1DC`, 6
  `0xCFC0`, 7 `0xCF68`, 8 `0xCEBE`, 9 `0xD618`, 10 `0xD7D8`, 11 `0xD4AA`, 12
  `0xD0C0`, 13 `0xD044`, 14 `0xD138`, 15 `0xCCA0`, 16 `0xCCC8`, 17 `0xCBEA`, 18
  `0xCA90`, 19 `0xC956` (off), 20 `0xCB14` (per-key), 21 nothing. Before the switch
  `0xD998` reloads the colour table entry from `0x14956` when `col > colmax`.
  Each init sets the effect id `S[1]`, the base period `S[0x28]`, the fade flag
  `S[0xD]`, clears the planes (`0xB03A`) and fills the colour planes by colour
  index: 0-7 `0xB01C(led, index)` (palette `0x1493E`), 8 or "custom + rainbow flag"
  rainbow set-up, 0xFF custom -> R,G,B of the RGB state (`0x20001409-0B`).
* **Per-frame** `0xDB9C` (`LedFrame`): fade (`0xDB7C`) when `[S+0x1C]` set; when
  `[S+3]` (frame due) is set it runs the effect function for id `S[1]` through the
  table at `0xDBCC` (ids 0..31): 0 `0xDA5E` (boot reveal), 1 `0xC85A`, 2 `0xC776`,
  3 `0xC1C0`, 4 `0xBEFC`, 5 `0xBE48`, 6 `0xC3FA`, 7 `0xC522`, 8 `0xC2A6`, 9 `0xBC8C`,
  10 `0xC716`, 11 `0xC0A8`, 12 `0xC394`, 13 `0xBFCC`, 14 `0xC678`, 15 `0xC59A`, 16
  `0xC43C`, 17 `0xC7DC`, 18 `0xC4A4` (per-key), 19 `0xC21E`, 20 `0xC328`, 21
  `0xBDDA`, 22 `0xBD04`, 23 `0xBBE4`, 24 `0xBB5E`, 25 `0xBA28`, 26 `0xB798`, 27
  `0xB768`, 28 `0xB760` (clear), 29 `0xB6FC` (factory-reset blink), 30 `0xB60E`
  (indicator test blink), 31 none. Then `0xB468` (indicator flags), `0xB164`
  (compose), `0xB118` (period recompute).
* **Apply of the RGB state** `0x3B8E` (H): reads page 0x9800; byte 0 = mode + 1
  (1..19 -> mode 0..18; 0 or 0x80 -> 20 per-key; others >= 20 rejected); copies
  R,G,B to `0x20001409-0B`, rainbow flag (`[8]`) to `0x2000140F`, brightness `[9]` to
  `[0x20000155]`, speed `[10]` to `[0x20000157]`, direction `[11]` to
  `[0x20000159]` (1 if the byte is 1 or 2); sets `S[0] = 0xFF`; calls `0xB000`
  (brightness level), `0xD9AC`, sets `[0x20000148]=1`, `0xB118`.
* **Palette** `0x1493E` (8 entries, index 0-7): red `FF0000`, orange `FF8000`,
  yellow `FFFF00`, green `00FF00`, cyan `00FFFF`, blue `0000FF`, pink `FF0080`,
  white `FFFFFF`. A second palette at `0x14926` (red, green, blue, white, cyan,
  orange) is used by the boot reveal (`0xDCBC`).
* **Hue wheel** `0x14E24` (192 bytes): 32 x 255, 32 descending (255 -> 0 along
  a cubic: FF F0 E2 D4 C7 BA AD A1 95 8A 7E 74 6A 60 56 4E 45 3D 35 2E 27 21 1C 16
  12 0D 0A 06 04 02 01 00), 64 x 0, 32 ascending (the mirror: 00 01 02 04 06 0A 0D
  12 ... F0 FF), 32 x 255. A colour phase `p` gives `R = wheel[p]`, `G = wheel[(p+64)
  mod 192]`, `B = wheel[(p+128) mod 192]` (the length 192 is the byte at `0x14EE4`).
* **Random colour** `0xBB06(led)` (`RandomColour`): `n = rand(SysTick VAL) + counter`,
  `n &= 0x7F`, minus 106 if above; colour = 3 bytes at `0x14FE1 + 3n` (107 entries,
  ROM byte 106 at `0x1511F`) written to the R,G,B planes of that LED. The seed is
  the live SysTick VAL (`0xE000E018`) through a Lehmer step (`0x6FB8`, `0x15C`), so
  it is not reproducible from the image alone.
* **Triangle / breathing curve** `0x14C46` (96 entries: 18 1A 1D 20 23 ... FF FF ...
  18; the up half of 48 then the mirror) and the decay curve `0x14DA2` (128 entries:
  00 01 02 .. 08 0A 0C ... FF FF ... 02 01 00, rising for 64, falling for 64).

---

## 10. The lighting modes, one by one

Geometry used by many modes (H, ROM): LED number = `21*row + col` on rows 0-4, row 5
has its own numbers. Column table `0x14B6D` (15 columns x 8 bytes, entry = LED number
or `0x6C` = none): col 0 = 00 15 2A 3F 54 69, col 1 = 01 16 2B 40 55 6A, ... col 14
= 0E 23 38 -- -- 77. "Rings" table `0x14A0F`: 9 rings of up to 12 LEDs (count
bytes `0x14A7B` = 9, `0x14A7C` = 12) around **LED 0x45** (ring 0), e.g. ring 1 =
30 44 5A 5B 46 31, ring 2 = 1B 2F 43 59 6F 5C 47 32 1D 1C. "Diagonals" `0x14BE5`:
triples of LEDs per diagonal, count byte `0x14C45`.

The app's mode names (`LIGHTING_MODE_NAMES`) are used below; mode n is sent as
byte n+1. "Direction flag" is S[0x15]. "Emulated" means the real code was run in the
sandbox emulator and the frame values compared with the description.

| Mode | App name | Init | Effect id (fn) | base | fade | Behaviour |
|---|---|---|---|---|---|---|
| 0 | Static | `0xD976` | 1 (`0xC85A`) | 300 | 0 | see below |
| 1 | Single on | `0xD904` | 7 (`0xC522`) | 160 | 0 | key reaction (below) |
| 2 | Single off | `0xD874` | 9 (`0xBC8C`) | 160 | 0 | key reaction |
| 3 | Glittering | `0xD2A6` | 6 (`0xC3FA`) | 300 | 0 | sawtooth glitter |
| 4 | Falling | `0xD32E` | 16 (`0xC43C`) | 700 | 1 | falling bits |
| 5 | Colorful | `0xD1DC` | 5 (`0xBE48`) | 100 | 0 | per-LED hue wheel |
| 6 | Breath | `0xCFC0` | 2 (`0xC776`) | 240 | 0 | global breathing |
| 7 | Spectrum | `0xCF68` | 3 (`0xC1C0`) | 200 | 0 | global hue cycle |
| 8 | Outward | `0xCEBE` | 21 (`0xBDDA`); rainbow 22 (`0xBD04`) | 100 / 80 | 0 | ring wave |
| 9 | Scrolling | `0xD618` | 20 (`0xC328`); rainbow 4 (`0xBEFC`) | 100 | 0 | row wave |
| 10 | Rolling | `0xD7D8` | 10 (`0xC716`); rainbow 11 (`0xC0A8`) | 80 | 0 | column wave |
| 11 | Rotating | `0xD4AA` | 12 (`0xC394`); rainbow 13 (`0xBFCC`) | 80 | 0 | diagonal wave |
| 12 | Explode | `0xD0C0` | 8 (`0xC2A6`) | 150 | 1 | key reaction |
| 13 | Launch | `0xD044` | 19 (`0xC21E`) | 400 | 0 | key reaction |
| 14 | Ripples | `0xD138` | 15 (`0xC59A`) | 240 | 1 | key reaction |
| 15 | Flowing | `0xCCA0` | 17 (`0xC7DC`) | 200 | 1 | LED snake |
| 16 | Pulsating | `0xCCC8` | 14 (`0xC678`) | 400 | 1 | masked pulses |
| 17 | Tilt | `0xCBEA` | 24 (`0xBB5E`) | 600 | 1 | diagonal pulses |
| 18 | Shuttle | `0xCA90` | 23 (`0xBBE4`); rainbow 26 (`0xB798`, base 80, no fade) | 350 | 1 | bouncing columns |
| 19 | Off | `0xC956` | 28 (`0xB760`) | 0 | 0 | planes cleared, nothing drawn |
| 20 | per-key | `0xCB14` | 18 (`0xC4A4`) | - | - | page 0x9C00 |

Which colour source applies: custom colour (`S[0]=0xFF`, rainbow flag 0) means one
fixed R,G,B for every LED; "rainbow" means the rainbow flag set or colour index 8.
Modes 5 and 7 ignore both (always wheel); mode 6 steps the palette after each
breath when rainbow. Speed scales the frame period by the table in 9.3.

Per mode (all ticks are 0.5 ms; "frame" = one run of the effect function):

* **0 Static (H).** Init clears planes. Custom colour: one frame fills all 9 rings
  (`0xC85A` loops until the ring counter `S[6]` reaches 9) so everything is lit at once;
  palette index 0-7: reveals one ring per frame from ring 0 (LED 0x45) outward,
  then stays; rainbow: the rings get the 9-step blue -> cyan -> green -> yellow ->
  red gradient `0x14980` (`00 00 FF`, `00 3C C3`, `00 78 87`, `00 C3 3C`, `00 FF 00`,
  `3C C3 00`, `78 87 00`, `C3 3C 00`, `FF 00 00`). Plane 255 for lit LEDs. Emulated:
  custom red gives PWM 253 on every LED at brightness 5.
* **1 Single on (H).** All planes 0 at init (counters `0x2000170A[led]` = 0). Key
  press (`0x33D0`, effect id 7): counter = 63 while held (full), released ->
  counter 62; each frame (`0xC522`) every counter that is not 0 and not 63 is
  decremented and `plane = decay[counter]` (`0x14DA2`: a 64-step fade-out). With
  rainbow a new random palette colour is picked per press (`0xBB06`).
* **2 Single off (H).** Init: planes 255, counters 63. Press: counter 0, plane 0
  (the key goes dark); release: counter 1; `0xBC8C` increments counters that are
  not 0/63 and sets `plane = decay[counter]`: the key fades back up over 63 frames.
* **3 Glittering (M-H, emulated).** Init `0xD2A6` loads planes from the ROM
  table `0x14EE5` (`plane[led] = ROM[0x14EE6 + 2*led]`, per-LED start values). Each frame
  `0xC3FA` decrements every non-zero plane by 1; a plane that is 0 is set to 255
  (and gets a new `RandomColour` when rainbow). So every LED runs an independent
  255-step sawtooth with its own phase: a slow desynchronised "glitter". One full
  sawtooth = 255 frames (14.3 s at speed 3, 56 ms per frame).
* **4 Falling (M-H, emulated).** Fade on. Per column one 8-bit mask (RAM
  `0x2000150F+0xB4+col`, start masks from ROM `0x14D74` (08 01 04 10 02 40 08 20 02 08 40 10 01 04 40, one
  single bit per column) via `0xD32E`); each frame `0xC43C` shifts every mask left by one (`(m & 0x7F) << 1`),
  and when bit 7 would be set the mask restarts at 1. Each set bit lights the LED
  at that row of the column (plane 255, random colour when rainbow); the fade
  leaves a trail. Matrix-rain look; the bit visits rows 0-5 and one blank step.
* **5 Colorful (M).** `0xBE48` keeps a hue phase per LED in `0x2000168C[led]`
  (start phases from ROM `0x14D57`, 00 20 40 60 80 A0, per row, and `0x14D4B`, 00 10 ... B0; which entry belongs to which LED not decoded, M), adds 1 per frame when the
  direction flag is 1, otherwise subtracts 1 (wrap at 192), colour =
  `wheel[p], wheel[p+64], wheel[p+128]`; plane 255. Emulated: 180 distinct colours
  in 4000 ticks.
* **6 Breath (H, emulated).** `0xC776`: plane of every LED = `decay[S[5]]` (the
  `0x14DA2` curve), `S[5]` +1 per frame, at 128 (ROM `0x14E23`) it resets and,
  when rainbow, steps to the next palette entry (red, orange, yellow, green, cyan,
  blue, pink, white, then wraps). Emulated: red at speed 3 rises 0,1,2,...,253 over
  64 frames then falls: a full breath is 128 frames, 45 ms each = 5.8 s.
* **7 Spectrum (H).** `0xC1C0`: three phases `S[0x17..0x19]` (start 0x40, 0x80, 0)
  each +1 per frame, wrap at 192; every LED gets `R = wheel[ph0]`, `G =
  wheel[ph1]`, `B = wheel[ph2]`. One cycle = 192 frames. Colour and rainbow
  flags are ignored.
* **8 Outward (M-H).** `0xBDDA` (custom/palette colour): nine ring counters
  (`0x2000153C-0x69+ring`) advance 1 per frame (direction flag 1) or decrease
  (flag 0), wrapping at ROM `0x14CA6` = 96; for every LED of ring r the plane =
  `triangle[counter[r]]` (`0x14C46`). All rings use the same counter, shifted by
  their start offsets from `0x14D3F` (8 x ring: 00 08 10 ... 40), so a wave of brightness travels
  between the centre (LED 0x45) and the edge. Rainbow (`0xBD04`): the same ring
  geometry with three hue phases per ring (start offsets from `0x14D3F`),
  colour = wheel, plane 255, period base 80.
* **9 Scrolling (M-H).** `0xC328` (palette/custom): six row counters
  (`0x2000150F-0x3C+row`) advance by 1 per frame (direction flag) and wrap at 96
  (`0x14CA6`); `plane = triangle[counter[row]]` for the 15 LEDs of that row; row start
  offsets from `0x14D33` (00 10 20 30 40 48). A horizontal band of light
  scrolls up or down. Direction byte 2 gives flag 1 (one way), 3 gives flag 0.
  Rainbow (`0xBEFC`): three hue phases per row, colour wheel. Emulated: each row
  lit uniformly, bands offset between rows.
* **10 Rolling (M-H, emulated).** `0xC716`: 15 column counters (`0x2000150F+0x27+col`...
  base `0x200015C3-0xF0`), +1 or -1 per frame, wrap at 96; plane of the 6 LEDs of the
  column = `triangle[counter[col]]`; start offsets `0x14CA7`. A vertical band
  rolls left or right across the keyboard. Rainbow (`0xC0A8`): hue phases per
  column.
* **11 Rotating (M-H, emulated).** `0xC394`: the same with 32 diagonal counters
  over the diagonals table `0x14BE5` (32 diagonals of 3 LEDs, count byte `0x14C45` = 32), start offsets `0x14CCF`
  (00 03 06 ..., steps of 3), so the band is diagonal. Rainbow `0xBFCC`: hue per diagonal.
* **12 Explode (M-H).** Key press (`0x33D0`, id 8) sets bit(row) in two column
  mask arrays A and B (`0x200015C3`, `0x200015D2`) at the pressed column. Every frame
  `0xC2A6` shifts A one column left and B one column right (A[c-1] = A[c], B[c] =
  B[c-1]), clears the edge entries, then for every set bit lights plane 255 at
  (column, row) (random colour when rainbow). With fade on, the two fronts leave a
  trail: a key press sends a horizontal burst left and right along its rows.
* **13 Launch (M).** Like Explode but press (id 0x13) sets the full column
  (mask 0x3F, six rows) in A and B; `0xC21E` clears all planes first each frame (no
  fade), shifts left/right, redraws: two full-height bars travel outward from the
  pressed column.
* **14 Ripples (M).** Press (id 0x0F) sets the row bit at the pressed column in
  four arrays (`0x200015C3`, `0x15D2`, `0x15E1`, `0x15F0`); `0xC59A` spreads them
  sideways with fade on (a diamond-ish ripple). Details of the second pair U.
* **15 Flowing (H, emulated).** `0xC7DC`: a single LED index `S[5]` walks along the
  LED order list `0x149BC` one LED per frame (direction flag 1: ascending; 0:
  descending, wrap at 83 = ROM `0x7FFF`); the walked LED gets plane 255 (colour by
  mode: palette, custom, or random). Fade on: the LED leaves a trail behind it, a
  "snake" over the matrix in LED-list order (top row first).
* **16 Pulsating (M).** `0xC678`: for each of 15 column masks (`0x14D5D` start
  masks: 02 04 08 10 20 40 20 10 08 04 02 04 08 10 20 40 ... a triangle of single
  row bits) the mask is shifted every frame and the lit rows get plane 255 with
  fade on, giving diagonal zig-zag pulses that sweep across the columns. Exact
  shift rule not read.
* **17 Tilt (M).** `0xBB5E`: 15 masks from `0x14D8B` (01 02 04 08 10 20 repeated),
  advanced per frame; lit bits get plane 255, fade on; with `S[5]` +1 per frame as
  counter. A diagonal band sweeps left/right (direction flag).
* **18 Shuttle (M).** `0xBBE4`: a counter `S[5]` runs 0..14 and back (direction flag
  1 up, 0 down, wraps at 15); it lights column pairs (col n and col 14-n, using the
  top and bottom LEDs of the column table, `0x14B6D+8n+{0,2,4}` and mirrored `+{1,3,4}`),
  fade on. Rainbow (`0xB798`, base 80, no fade): three hue-phase arrays per
  column, colour wheel, plane 255.
* **19 Off (H).** `0xB760` clears the planes; nothing else runs. Reached by Fn+PgUp
  (the mode counter wraps at 0x14 = 20). The state packet byte 0 = 20 is
  **rejected** by `0x3B9C`, so the app's "Off" (Static, black, brightness 0) is the
  right way over USB.
* **20 Per key (H).** `0xCB14` init: effect id 0x12, for slots 0..143 reads word
  `[0x9C00 + 4*i]`; if its low byte equals `i` the LED `ROM[0x1511C + i]` gets
  R = byte 1, G = byte 2, B = byte 3, plane 255, otherwise plane 0. (If the RGB
  state's rainbow flag is 0 and colour index 0xFF the stored page is used;
  with colour index < 8, ids 0..9 select ROM default maps at 0x8180, 0x8280...: the
  on-keyboard editor profiles, unreachable.) Brightness still multiplies at the
  output stage.

Boot reveal (id 0 `0xDA5E`, M): at start-up planes light ring by ring using the
second palette; stops after 18 steps and then enters the stored mode.
`0xB768` (id 27, M-H): a one-shot sweep that raises planes from 0 using `0x14DA2`
(used in the animation after Fn+Esc and mode switches). `0xBA28` (id 25, M): the
"win/lock" pulse across 15 column groups with `0x14C46`.

### Key-press lighting hook `0x33D0` (H structure)

Called from the key press processing (inside `0x2CD8`). It reads the effect id
`S[1]` and acts on the pressed LED (`led = column table[ROM 0x14A7D...]`):
7 Single on, 9 Single off, 8 Explode, 0x13 Launch, 0x0F Ripples, 0x12 (per-key
live editor, `[0x20000153]`, dormant). The key release ("up") argument is
`[0x20000040+9]` (zero = release). All reaction code is the part that makes these
modes need key presses; without keys 12, 13 and 14 draw nothing (confirmed by
emulation: no frames change).

---

## 11. Second light, indicators, per-key mode, test modes

### 11.1 The second light (answer to "Fn + , . ;")

* Hardware (H): a **10-element WS2812-type chain on port 0 pin 2** (GPIO base
  `0x40044000`, bit 4 of the set/clear registers +0x24/+0x28, `movs r1,#4` in
  `0x6750`). Driver `0x6750` (`WS2812Send`, 1188 bytes): bit-bangs the 30 bytes at
  `0x20001F57` (G, R, B order per LED), with the long/short pulse helpers
  `0x66D0`/`0x66F0`/`0x66F2`/`0x6730` (nop padding).
* **The only callers of `0x6750` are in `0x6C16`**, which fills all 10 LEDs with
  one of four test colours (argument 0 = red, 1 = green, 2 = blue, 3 = white) and
  sends. `0x6C16` is called only from the screen-state routine around `0x11F58`-
  `0x11FFC` (factory colour test states). So **normal animation never reaches the
  chain** (confirms the earlier note, H now).
* Software engine (H structure): state `0x20000180`: `[0]` frame flag (every
  `[0x12]` ticks via `0xEFF8`), `[1]` effect id (0-8, dispatch `0xE876` switch at
  `0xE8EA`: `0xE808`, `0xE7BC`, `0xE698`, `0xE63E`, `0xE572`, `0xE570`, `0xE50A`),
  `[8]` preset 0-5, `[9]` colour, `[0xA]` speed index, `[0xC]` brightness, `[0xD]`
  brightness level (ROM `0x1551A`: 00 30 60 90 C0 FF FF FF), speed table `0x15522`
  (FF FF C8 96 64 4B 19 19). `0xE43E` converts planes `0x20001D2E` (R), `+0xA` (G),
  `+0x14` (B) and intensities `0x20001D4C` into the GRB buffer (element order from
  `0x154A5`). Presets: `0xE35E` switch -> `0xE2C2`, `0xE21E`, `0xE15A`, `0xE1A2`,
  `0xE0B6`, `0xE08E`. The Fn chord handlers: Fn+, (`0xF0`) -> `0x291E` next preset
  (`[0x188]` mod 5, `0xE070`/`0xE936`/`0xE35E`/`0xE3A4`, then `0xDEEE` saves; the preset index wraps at 5 and the default brightness/speed come from ROM page `0x7000`), Fn+.
  (`0xF1`) -> `0x2956` next colour, Fn+; (`0xF2`) -> brightness step (`0x2BC0`, `[0x18C]`
  0-5, `0xE3A4`). Fn+X (`0x9F`) clears the chain planes. Settings are saved in page
  0x8000 bytes 6-9. All H for what is stored; the result is invisible on this board
  (the engine fills RAM, nothing transmits it).

### 11.2 Indicators (H, `0xB468`)

`S+0x30` bits (H): 0 = Num lock, 1 = Caps lock, 2 = Scroll (all from the host LED
byte `0x200012EC`), 3 = mode indicator (bit `1 << OS mode` of `[0x2000004F]`, drives
the Win-lock LED), 4 = pairing blink phase (toggled in `0xB468` when `[0x200000E0]` /
`[0x200000E1]` are non-zero; period 0x64 or 0xFA 2 ms counts via `[0x200000F6]`), 5 =
"limit reached" flash phase (`[S+0x1B]`), 6 = second blink phase (`[0x200000E2]`,
`[0x200000F8]` 0xC8 counts), 7 = Fn-latch blink (every 0xB4 2 ms counts when
`[0x200000B7]` and `[0x200000D8]`).

### 11.3 Hidden Fn chords and test modes (H, `0x2798`; answer in section 17)

See the table in FIRMWARE_NOTES; verified here by reading the `0x2798` switch
(codes D0, D1, D2, D3, D4-D7, D8, DA, DB, DC-DE, E8, E9, AE, EF, F0-F2, F7, 9F). New
detail: `0xD3` increments the mode index (`[0x20000146]` mod 20, so the cycle
includes 19 = off), resets brightness and speed to the ROM defaults `ROM[0x7004]` and
`ROM[0x7005]`, then `0xD998`, `0xD9AC`, `0xDEEE` (saves page 0x8000). Codes 0xDC-0xDE and 0xD0 enter the per-key profile
editor (state `[0x20000163]`, flash 0x8080-0x8500 slots, `0x1EAE`); no key table
produces them.

---

## 12. Screen, SPI, menu (M)

* Panel: ST77xx-class TFT on a software-driven SPI (backlight on P0.16, sleep-in/out
  commands for Fn+Del, `0x7BB0` window/fill, `0x78B8` init sequence, `0x7822`/
  `0x7AB8`/`0x7B4A` byte writers on ports 0x40046000/0x4004A000/0x40044000). Panel
  size 240x135 (64,800 bytes per image frame in the notes = 240 x 135 x 2).
  External SPI flash holds all UI bitmaps; `0x6D2C`/`0x6D96`/`0x6E78` and the
  read helpers at `0x6DD2`+ talk to it, 4 KB sector erase / 256 B page program in
  `0x6ED0` (M).
* UI state machine `0x10794` (6272 bytes, 27 calls; switch tables at `0x1088A`,
  `0x109E6`, `0x10DD4`, `0x10E1E`, `0x11014`, `0x110E4`, `0x11286`, `0x112BA`,
  `0x1131E`, `0x11392`, `0x11416`, `0x11478`, `0x114F6`, `0x11BFA`, `0x11D38`, `0x11E28`,
  `0x11E9C`); state byte `[0x200001D9]` (0xD = upload/blank, 0xE = loading, 9 = user
  picture, else menu/status screens). Event pump `0xF0AA`/`0xF15C` (4076 bytes; the
  big switch at `0xF0FE` on link/mode); draw helpers `0x10148`, `0x10310`, `0x1061C`,
  `0x10714`, `0x10730`, `0x10764` (event queue, 9 callers).
* Menu: cursor `[0x200001DB]`, items 0..9, events 8/0xA next, 9/0xB previous,
  0xC/0xD select. **Volume** (item 7, state 10) = `0x11D2E` (H): Fn+= writes consumer
  usage `0xE9` (Volume Up), Fn+- `0xEA` (Volume Down) into `0x20000074+1`, sets
  `[0x2000005A]`; no audio output, the bar is part of the bitmap.
* Clock: RTC read `0x7CDC` (I2C `0x13DD4`), set `0x7EC8`/`0x7E6E` (BCD conversion).
  Screen `LOADING %` uses `0x6E78` progress.

## 13. Radio UART protocol (H structure, details in notes rounds 9e/11)

UART at `0x40054000`, init `0x13B7E` (divisor 0x1A), TX byte `0x13BDE` (ISR `0x13ACC`
sends the rest of `0x2000260E`), RX via ISR `0x13A44`/`0x13ACC` into
`0x20001499`. MCU -> module frames are built by `0x4448` (1456 bytes) and resent by
`0x4420`; list in notes round 11 (A1 boot report, A2 NKRO, A3 consumer, A4 system,
A5 state, A6 link command, A7 battery percent, A8 mouse, A9 name `ND75`, AB link
event `A6 FF 01`/`A6 FE 02`). Module -> MCU: 3-byte frames `5A/5B/5C xx chk` (`0x4818`
parser) and 33-byte `0x81` config frames handled by `0x5644` (1400 bytes, 25
calls): cmd 02 read device info, 03/0D keymap words, 05 RGB, 07 settings, 09
macros, 0B music bars, 0C clock, 10/12/14 keymaps and per-key, 20 battery read,
0F/1F resets (never send), 7F/8x screen data. Replies are generated at `0x5B9C`.
Link-mode code: `0x4A82`/`0x4A90`/`0x4A9E`, battery bucket `0x4A38`.

## 14. Battery, I2C, RTC (M)

* I2C master is bit-banged on GPIO P0 (helpers `0x13C48`, `0x13C7E`, `0x13CBC`, `0x13D16`,
  `0x13E1E`, `0x13E5A`, `0x13EA6`, `0x13F00`, port 0x40044000). RTC at 0xA2/0xA3
  (PCF8563 class), battery fuel gauge at 0xC6/0xC7 (CW2015 class, SOC at
  register 4), per FIRMWARE_NOTES. Code: `0x13378`, `0x13480`, `0x1354C`
  (`FuelGaugeRead`, state at `0x20000208`/`0x200021CC`), `0x135EE` (percent
  conversion). I did not re-derive the polling interval or the register map
  here (M).
* The percent lives at `0x200000ED`; bucket `0x200000EC` from `0x4A38`; the
  percent goes out as radio frame A7 and as the radio command 0x20 reply.

## 15. Sleep and wake (H, section 4)

Idle: wireless loop `0x194` as in section 4 (countdown unit 100 ms; presets
0/1/2/3 = off, 1 min, 5 min, 30 min from settings byte 6, written to `0x200000EE` by
`0x4380`, counter `0x20000100`). Over USB `0x2E4` never enters deep sleep unless
the host suspends the bus. Wake sources: GPIO ISRs `0xD24`/`0xD46`/`0xD68` (key
columns), no others: the UART and the module cannot wake it. After wake `0x194` re-inits clocks, peripherals
and queues `A6 FF 01`.

---

## 16. Macro player, bootloader hand-off, factory reset

### 16.1 Macro player (H)

`0x22F6` (`MacroTick`, 330 bytes, H): called from `0x3704` once per 1 ms (the
tick sets `[0x20000068]`; `0x3704` clears it and calls the player). It does nothing
unless the running flag `[0x20000067]` is set (set by key kind 6). Each call adds 1 to
the delay counter `[0x200000A4]`; when it reaches the current event's delay
`[0x200000A8]` (the wait of the event before it; 1 for the first one) the event at pointer `[0x20000088]` (8-byte events, delay in the low
28 bits of bytes 4-7) is executed: type `(byte[3] & 0x70)` 0x10 = mouse button mask
into the mouse report, 0x20 = wheel, 0x30 = keyboard usage `byte[2]` (builder
`0x2176`), bit 7 = press, anything else = pure wait. Then the pointer moves by 8, the
event index `[0x20000084]` by 2 and the next delay is loaded. At the end of the
macro (index reaches the stored count `[0x20000086]`) the run mode `[0x20000064]`
(0 once, 1 `count` times, 2 repeat until pressed again, 3 repeat while held, 4 step
per click) either stops (`0x20C6` releases everything) or restarts from the macro
start (`0x2420`..`0x243C` re-reads the offset table at 0xA000). The wait of the last event is not
used; 10 ms pass between two rounds. Any other macro key also acts on a running macro
(FIRMWARE_DECODE_6 section 4). One delay unit is one
player call = **1 ms** (H: the 1 ms flag drives it). Start is key kind 6
(`0x2640`). Details in notes round 5.

### 16.2 Bootloader hand-off (H, for the record; do not send)

The USB EP0 OUT handler `0x18A6` compares the first 8 bytes of a SET_REPORT with a
fixed 8-byte pair (two 32-bit constants at the literal pool near `0x18BC`-`0x1900`);
on a match it clears a USB RAM block, disables interrupts and peripherals and
jumps through `0x14C` (`str r1,[0x40060024]` then `bx 0x1FFF0301`, the SN32 ROM
ISP). There is no other entry: no key chord, no pin test at boot, no timeout.
Opcode `0x38` is an external-flash write, not a bootloader entry. The ISP on the
updater side expects PID 0C45:7140.

### 16.3 Factory reset (H)

`0x1DC0`, triggered by a missing 0xA5 at 0x8000 at boot, Fn+Esc held (state 29
blink `0xB6FC`, 5 blinks then reset, counter `S[6]` >= 10), and radio commands
0x0F/0x1F. See notes round 6.

---

## 17. Answers to the open unknowns

1. **Second light state (Fn + , . ;).** A real 10-LED WS2812-style chain on P0.2,
   with its own engine (9 effect functions, presets 0-5, colour, brightness, speed,
   saved in page 0x8000 bytes 6-9). The Fn keys step preset, colour and
   brightness and store it. **Nothing ever transmits animated frames:** the only
   caller of the bit-bang sender `0x6750` is `0x6C16`, a four-colour factory test
   called from screen test states. So on this board the chord changes RAM and
   flash settings but there is nothing visible. (Section 11.1, H.)
2. **Key kind 7.** Three taps in a row: `0x2440` plays bytes 1..3 of the entry as
   press and release, one after the other. (H, emulated.)
3. **USB command `0x04 0x01`.** Not an opcode: `0x3E8A` has no case 0x01, the
   result is 0, the reply is the NACK `[3]=0xFF`, and the second stage `0x4040`
   resets the state (`0x409A`). Nothing is written or changed. (H.)
4. **Screen menu "Volume".** Host volume remote: Fn+= sends Volume Up (`0xE9`),
   Fn+- Volume Down (`0xEA`) as consumer reports, nothing local. (`0x11D2E`, H.)
5. **Hidden Fn chords / test modes.** Reachable: Fn+Del backlight, Fn+, . ;
   second light, Fn+X kill, Fn+Esc long press reset. The "colour test" the earlier
   notes mention is, as far as the code shows (`0xE04A`, `S[0x1B]`, `0xB1BA`), the
   all-LED white flash that signals reaching the end of the brightness or speed
   range (palette entry 7, 7 half-cycles); the four-colour pattern to the second
   chain lives in screen test states at `0x11F58..` (M, never reached by a key I
   could find). Unreachable on a stock board: per-key editor (D0, DC-DE), keystroke
   record/play (E8, E9), F7, AE, EF. No double-tap logic and no hold-at-power-on
   logic anywhere (H as far as searched).
6. **How the 19 modes compute colours.** Section 9 and 10: one engine (colour
   planes x intensity plane x brightness level), 192-step hue wheel, 8-entry
   palette, 107-entry random palette, triangle and decay curves, rings / columns /
   rows / diagonals tables. Everything the app needs is in section 20.
7. **"17 modes".** The firmware has 19 effects plus off plus per-key. The Windows
   driver's 17 "custom" names (Stellar Epoch ... Hourglass of Time) map one to
   one onto firmware modes 0..16; modes 17, 18 (Tilt, Shuttle) and 19 (off) are
   the other three (M-H).

## 18. Corrections to FIRMWARE_NOTES.md

* **Core clock is 48 MHz** (H): CLKSEL 4 maps to `0x02DC6C00`; SysTick tick is
  0.5 ms.
* **Idle sleep unit is 100 ms, not 10 ms**: `[0x20000005]` is set every 50 x 2 ms.
  Presets 1/2/3 = 1, 5, 30 minutes (matches the driver).
* The notes' "one count is 20 SysTick ticks" is wrong: 200 ticks.
* The live window counter `0x200000B4` = 0x32 counts 100 ms steps: **5.0 s**
  (FIRMWARE_DECODE_3 section 4.5).
* The effect-id byte at `0x20000145` is `S[1]`, not a separate state: it selects
  both the frame function and the key reaction.
* The second light's sender is not "absent": it exists (`0x6750`) but is only
  reachable from the colour test.

## 19. Open questions and undecoded parts

* Exact meaning of several peripheral register writes (timer prescalers of
  0x40000080-0x4000A080, LED PWM scan timing): U.
* LED modes: exact shift rules of Pulsating (`0xC678`), Tilt (`0xBB5E`), Ripples
  (`0xC59A`) second pair, Launch/Explode edge handling were read at summary level
  (M), not bit-exact. The emulator harness can reproduce them frame by frame if a
  port is wanted.
* Boot reveal (`0xDA5E`), `0xBA28` and the exact use of `0xB768`: M.
* `0xF15C` (4076 bytes) event pump body and the screen state machine bodies: only
  structure read.
* The ISP side of the radio module: not in this image.
* Per-key editor and profile slots: dormant, not traced further.
* Whether the screen needs its backlight pin for `Fn+Del` on all boards: L.

---

## 20. Appendix

### 20.1 ROM tables (image offsets)

| Offset | Size | Content |
|---|---|---|
| `0x1462C` | 144 | matrix position to key slot |
| `0x146D4` | table | base scancode table; Fn tables `0x1477C`, `0x147C2`, `0x14808`, `0x1483E` |
| `0x14884` | 64 | consumer usages for post-keymap codes 0xB0-0xCF |
| `0x148C4` | 8 | row bit masks used by `0x33D0` |
| `0x1493E` | 24 | palette (8 x RGB): FF0000 FF8000 FFFF00 00FF00 00FFFF 0000FF FF0080 FFFFFF |
| `0x14926` | 18 | boot-reveal palette |
| `0x14956` | 40 | per-mode (default colour index, max index) pairs |
| `0x14980` | 27 | static rainbow, 9 ring colours |
| `0x149A4` | 24 | 12 LED pairs for the boot reveal |
| `0x149BC` | 83 | LED output order (physical LED numbers) |
| `0x14A0F` | 9 x 12 | ring table (LEDs per ring), `0x6C` = none |
| `0x14A7B/0x14A7C` | 2 | ring count 9, max per ring 12 |
| `0x14A7D` | 30 | key position to (column, row) for lighting |
| `0x14B6D` | 15 x 8 | column table: LED number per column and row |
| `0x14BE5` | 3 x 21 | diagonal triples |
| `0x14C45` | 1 | diagonal count (32) |
| `0x14C46` | 96 | triangle wave (18 1A 1D 20 ... FF FF ... 18) |
| `0x14CA6` | 1 | wave length 96 |
| `0x14CA7` | 20 | column phase offsets (00 06 0B 11 16 1C ... 60) |
| `0x14CBB` | 40 | ring/diagonal phase offsets (00 0A 14 ... A0 AA B4 BE, 00 03 06 ...) |
| `0x14D01` | 50 | per-ring hue start phases (step 6) |
| `0x14D33` | 108 | misc start tables for rainbow modes |
| `0x14D5D` | 46 | pulse masks (Pulsating) |
| `0x14D8B` | 30 | tilt masks; `0x14D74` (15 bytes) Falling start masks |
| `0x14DA2` | 128 | decay / breath curve |
| `0x14E22` | 2 | 0x40, 0x80 (curve lengths 64 and 128) |
| `0x14E24` | 192 | hue wheel |
| `0x14EE4` | 1 | wheel length 192 |
| `0x14EE5` | 252 | Glittering start planes (2 bytes per LED) |
| `0x14FE1` | 321 | random palette, 107 x RGB |
| `0x1511C` | 144 | slot to LED (0x6C = none) |
| `0x151B0` / `0x151B8` | 8 | brightness levels 00 30 60 90 C0 FF FF FF |
| `0x151C9` / `0x151D1` | 8 | speed factors FF E1 B9 96 64 4B 28 28 |
| `0x151E2` | 12 | second-light preset table |
| `0x154A5` | 10 | second-light LED order |
| `0x1551A` | 8 | second-light brightness levels |
| `0x15522` | 8 | second-light speed factors FF FF C8 96 64 4B 19 19 |

### 20.2 RAM variable index (the ones above)

`0x20000000` tick flags (+1/+0 counters, +2 2 ms, +3 1 ms, +4 tick, +5 100 ms, +6 2 ms
counter); `0x20000040` key engine block (+0x20 = `0x20000060`); `0x20000048` Fn
held; `0x2000004C` OS mode; `0x2000004F` per-mode mask; `0x20000051` debounce
preset; `0x20000058-5D` pending report flags; `0x20000099` boot report;
`0x200000AC` bus suspended; `0x200000B0` command block; `0x200000B1` settings flag
byte; `0x200000B2` live-LED window; `0x200000B5` bit 6 keymap bypass; `0x200000B7`
Fn latch enable; `0x200000D8` latch; `0x200000DE` link mode (0 USB, 1 BT, 2 2.4G);
`0x200000DF` BT slot; `0x200000EB` link flag; `0x200000EC/ED` battery bucket /
percent; `0x200000EE` sleep preset; `0x20000100` idle countdown;
`0x20000144` LED state; `0x20000180` second light; `0x200001D9` UI state;
`0x200001DB` menu cursor; `0x200012D8` USB state; `0x200012EC` feature buffer;
`0x20001353` raw scan; `0x20001408` RGB state RAM copy; `0x2000150F`.. effect
arrays; `0x20001788` copy of page 0x8000; `0x20001D2E`.. second-light planes;
`0x20001F57` WS2812 buffer; `0x200021EC` flash page buffer.

### 20.3 Function index (by area, address -> my name, what, confidence)

Boot: `0x13F44` Reset H, `0xC8` ScatterLoad H, `0x12C` CRT0 H, `0x14C` EnterRomIsp H,
`0x14052` ClockInit H, `0x13FA8` ClockQuery H, `0x6F58` SysTickInit H, `0x6F68`
SysTick_Handler H, `0x900` Tick H, `0x97A` HardFault H, `0x8E54` WatchdogInit M.
Main: `0x778` main H, `0x42A` Work1ms2ms H, `0x194` WirelessLoop H, `0x2E4`
UsbLoop H, `0x804` IdleCheckAlt L, `0x4380` SleepPreset H, `0x7FA4` DelayMs M,
`0x7F78` DelayUs M.
Keys: `0x611C` ScanIsr M-H, `0x388E` ScanColumn H, `0x379E` DriveColumn H, `0x3704`
KeyScanPost H, `0x36B2` KeyMark M, `0x2440` KeyDiff M, `0x2FEA` FnSwap H, `0x2CD8`
ModeKeys H, `0x2798` FnLightKeys H, `0x24DE` KeymapLookup H, `0x258A` EntryDispatch
H, `0x3284` PostKeymap H, `0x2176` BuildKbReport M-H, `0x33D0` KeyLightReaction M-H,
`0x22F6` MacroTick H, `0x2708` KeyRecord (dormant) L.
USB/HID: `0xF06` UsbIsr H, `0x181E`, `0x18A6` (EP0 OUT, magic compare) H, `0x194C`
(EP0 IN) H, `0xA90` WriteEndpoint H, `0x3FD6` CommandBegin H, `0x3E8A`
BeginHandler H, `0x4040` SecondStage H, `0x3C22` WriteData H, `0x3D28` ReadData H,
`0x3B28` EndHandler H, `0x3B8E` ApplyRgbState H, `0x39DC`/`0x3A34` clock/screen
data M, `0x4316` StateTimeout H, `0x4212`/`0x4280` ExtFlashWrite H.
Flash: `0x1EAE` FlashPatch H, `0x1EF4` ZeroKeymaps H, `0x1DC0` FactoryReset H, `0x137E0`
PageErase H, `0x13814` PageProgram H, `0x138FA` ReadVerify M, `0xDEEE` SaveState H.
LED: `0xB000` BrightnessLevel H, `0xB01C` SetPaletteColour H, `0xB03A` ClearPlanes H,
`0xB04C` PlaneInit H, `0xB086` LoadLedState H, `0xB118` PeriodRecalc H, `0xB152`
SetPwm H, `0xB164` LedCompose H, `0xB3D0`/`0xB45C` IndicatorOn/Off H, `0xB468`
IndicatorTick H, `0xB60E` IndicatorTest M, `0xB6A2` SaveLedState H, `0xB6FC`
ResetBlink H, `0xB760` Clear H, `0xB768` Reveal M, `0xB798` ShuttleRainbow M,
`0xBA28` WinPulse M, `0xBB06` RandomColour H, `0xBB5E` Tilt M, `0xBBE4` Shuttle M,
`0xBC8C` SingleOff H, `0xBD04` OutwardRainbow M, `0xBDDA` Outward M-H, `0xBE48`
Colorful M, `0xBEFC` ScrollRainbow M, `0xBFCC` RotateRainbow M, `0xC0A8`
RollRainbow M, `0xC1C0` Spectrum H, `0xC21E` Launch M, `0xC2A6` Explode M-H,
`0xC328` Scroll M-H, `0xC394` Rotate M-H, `0xC3FA` Glitter M-H, `0xC43C` Falling
M-H, `0xC4A4` PerKeyFrame H, `0xC522` SingleOn H, `0xC59A` Ripples M, `0xC678`
Pulsating M, `0xC716` Roll M-H, `0xC776` Breath H, `0xC7DC` Flowing H, `0xC85A`
StaticFrame H, `0xC956` OffInit H, `0xC9C4` ShuttleRainbowInit M, `0xCA90`..`0xD976`
mode inits H, `0xD998` ColourDefault H, `0xD9AC` ModeInit H, `0xDA5E` BootReveal M,
`0xDB7C` Fade H, `0xDB9C` LedFrame H, `0xDCBC` PaletteB M, `0xDCDA` CustomBoot M,
`0xDD12` AllToggle M, `0xDD44` FadeDivider H, `0xDFF4` FrameCountdown H, `0xE00C`
TwoMsTimers H, `0xE04A` BlinkStart H.
Second light: `0xE070` Speed H, `0xE08E`..`0xE2C2` presets M, `0xE35E` PresetSwitch
H, `0xE3A4` BrightnessLevel H, `0xE3D6` LoadSecondLight H, `0xE43E` ToGrb H,
`0xE50A`..`0xE808` effects M, `0xE876` SecondLightFrame H, `0xE936` PresetColour H,
`0xEFF8` Countdown H, `0xF010` Divider H, `0x6750` Ws2812Send H, `0x6C16`
TestFill H.
Screen: `0xF054` FirstDraw M, `0xF0AA` UiPump M, `0x10794` UiStateMachine M,
`0x78B8` PanelInit M, `0x7BB0` PanelWindow M, `0x7822` SpiByte M, `0x10148`
DrawStatus M, `0x10764` UiEvent M, `0x11D2E` VolumeState H, `0x11F58..` test states M.
Radio: `0x13B7E` UartInit H, `0x13BDE` UartTx H, `0x13ACC`/`0x13A44` UartIsr M,
`0x4448` TxFrames H, `0x4420` Resend H, `0x4818` RxParser H, `0x5644` Handle81 H,
`0x5B9C` Reply H, `0x6560` RxConsumer M, `0x4A38` BatteryBucket H, `0x4A82`..
LinkCommand H, `0x4B38` LinkTimer M.
Power/I2C: `0x13480`, `0x1354C` FuelGauge M, `0x13C48`..`0x13F00` I2C bit-bang M,
`0x7CDC` RtcRead M, `0x7EC8` RtcWrite H.
