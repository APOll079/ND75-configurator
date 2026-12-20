# ND75 firmware and driver: how complete is the decoding (round 15)

Scope: Chilkey ND75 ISO firmware V1.03 (SN32F290, 262,144-byte image, word sum
`0x25FD`, embedded in the updater at file offset `0x1BAA4C`, RCDATA 4000) and the
Windows driver (DeviceDriver.exe, mui.dll, language file, device XML). Static
analysis plus the Unicorn emulator only. Nothing was sent to any hardware.
Nothing in this file touches the bootloader, opcodes 0x38/0xF0 or flashing.

Confidence tags as in the other docs: H = read directly from code or the
manual and checked; M-H = strong, one step inferred; M = inferred from code
flow; L = guess with some support.

## 0. Plain-English summary

* **Almost all of the firmware code has a name now.** About 97% of the code bytes
  (450 of 485 functions) are covered by the docs. The 35 unnamed
  functions are small: USB stub handlers, the unused "second light" code, a
  random-number seed and a 1 us delay loop.
* **Being named is not the same as being certain.** About a third of the code is
  understood to a high standard (H). Another third is "probably right" (M), and
  the rest is a guess (L) or carries no tag.
* **USB commands: done.** Every opcode the firmware accepts (21 begin
  opcodes plus the `0xF0`/`0xF5`/`0xF6` side paths) is documented.
* **Radio (2.4G) commands: done at the command level.** This round
  added the detail for the key-write commands `03`/`0D` and the image upload `7F`/`8x`, and decoded
  the module-to-keyboard event frames down to which RAM bytes they change. What the
  module means by each event (for example "link up") still needs the radio module's own firmware or a
  capture.
* **Things that cannot be decoded from the files we have:**
  * the pictures stored on the keyboard's external flash chip (they are not in the updater or the driver)
  * the charger and wake pins on the circuit board
  * the radio module's own firmware
  * real timings measured with a scope
* **Questions closed this round, from the SN32F290 manual and the emulator:**
  * the CPU clock is 48 MHz
  * the timer slice is about 140-155 us, and the LEDs refresh at about 300-340 Hz
  * the slideshow timer counts in 2 ms steps
  * the screen states never time out on their own
  * the Fn-swap key tables sit at slightly different addresses than the docs said
  * settings byte `0x10` is effectively unused
  * the battery gauge is a CW2217-family part
* **Corrections.** Several older labels are wrong. "timer E" is really the pin-mux block, "UART IRQ6" is
  really the SPI0 DMA interrupt, the "wake pin ISR" is really the noise detector, and the pins called "P4" are really P3.
  Most of these were also found on their own by the separate manual check
  (`SN32F290_MANUAL_CHECK.md`).
* **A virtual ND75 is realistic.** The best route is to run the real firmware
  image in an emulator with models of the peripherals: timers, GPIO matrix, SPI panel, UART module and USB.
  Two pieces are missing for a 1:1 replica: a dump of the external flash (the boot and menu
  pictures), and a USB device-controller model.

## 1. How coverage was counted

* **Functions.** I used `funcs.json` (487 function starts from the earlier rounds). I
  dropped `0x6FE4` and `0x8F78`, which are data that were mistaken for code. Each function runs to
  the next start, cut at the segment ends `0x7000`, `0x8000`, `0x8F80` and
  `0x14390`. That leaves 485 functions and 69,156 code bytes.
* **"Named".** A function counts as named when its start address appears as a hex number
  in any of these docs:
  * FIRMWARE_MAP.md
  * FIRMWARE_MAP_2.md
  * FIRMWARE_NOTES.md
  * FIRMWARE_LED_EXACT.md
  * HANDOFF.md
  * README.md
  * ND75_PROTOCOL_SPEC.md
  * ND75_BOOT_PAD_CHECKLIST.md

  It also counts when it is cited as an address inside a named range. This file and
  SN32F290_MANUAL_CHECK.md were excluded, so the numbers are the state before this round.
* **Confidence.** A function takes the H/M/L tag written on the doc table row or list
  item that names it. LED-engine functions cited in FIRMWARE_LED_EXACT.md count as H,
  because that file is bit-exact and was checked against vectors. This is a heuristic: a
  row tagged "H (structure), M (names)" counts as H.
* **Data.** Every hex address in the docs that falls in `0x14390..0x1A000` was taken
  as a cited table start. The gaps were then checked by eye.
* **Driver.** Driver features were taken from the device XML menu flags, the 369 English UI
  strings and the key encoder at VA `0x4181A0`. Each was checked by a
  case-insensitive substring search over `docs/*.md` and over the app source
  (`desktop/**/*.rs|ts|tsx|svelte`).

Scripts, all run with `python3 -I`, are in the session scratchpad under `r15/s/`:

| Script | What it does |
|---|---|
| `audit.py` | coverage counts |
| `data.py` | data-table citations |
| `strcov.py` | driver string coverage |
| `isr.py` | ISR instruction count |
| `uito*.py` | UI heartbeat runs |
| `basewr.py` | finds RAM writers through a literal base plus offset |

The scratchpad is not durable. Each method is described in this file so that it can be rebuilt.

## 2. Coverage numbers

### 2.1 Code

| Measure | Functions | Bytes | Share |
|---|---|---|---|
| Total code (excluding data pseudo-functions) | 485 | 69,156 | 100% |
| Named in docs | 450 | 66,832 | 96.6% of bytes, 92.8% of functions |
| Named or cited inside a named range | 452 | 67,014 | 96.9% |
| Not named | 35 | 2,324 | 3.4% |

By confidence (heuristic, see section 1):

| Confidence | Functions | Bytes | Share of code |
|---|---|---|---|
| H | 119 | 22,602 | 32.7% |
| M-H | 14 | 3,060 | 4.4% |
| M | 118 | 19,106 | 27.6% |
| L | 98 | 8,204 | 11.9% |
| Named, no tag on the line | 101 | 13,860 | 20.0% |
| Not named | 35 | 2,324 | 3.4% |

Without the LED_EXACT override, H is 110 functions, 30.0% of the code.

**The 35 unnamed functions:**

* **Second-light orphans `0xE9BC..0xEF4A` (11 functions).** Effect code for a second LED
  chain that the ND75 does not drive; nothing ever selects it.
* **USB stub handlers.** `0xE4A..0xE88`, `0x11CC`, `0x120A`, `0x1B02..0x1CBE`, `0xBA8` and
  `0x14C4`. These are per-endpoint and class-request stubs: each does a short register write and
  returns.
* **`0x6FBA`.** The PRNG seed: constants `0x66D619E1` and `0x10DCD`, a 55-word table. This is
  probably the "random colour" generator behind the LED effects (M).
* **`0x7FBE`.** A delay loop of about 1 us (H, emulated).
* **`0x12710` and a few 2-6 instruction helpers.**

### 2.2 By subsystem (bytes named / bytes in subsystem)

| Subsystem | Named | Main confidence | Notes |
|---|---|---|---|
| Reset, clocks, power, sleep/wake | 100% | H (clock now from manual) | wake pins listed in 4.4 |
| USB device stack (ISR, EP0, descriptors) | 74% of functions / 84% of bytes | M | stubs unnamed; behaviour known |
| HID command engine (opcodes) | 100% | H | all 21 begin opcodes |
| Keymap, Fn layer, FnSwap/OS tables | 100% | H | table addresses corrected in 4.3 |
| Macros (store, player) | 100% | H | |
| Settings page `0x9000` | 100% | M-H | byte `0x10` of page `0x8000` resolved (4.6) |
| Lighting engine, 21 modes | 100% | H (bit-exact) | FIRMWARE_LED_EXACT |
| Per-key RGB `0x9C00` | 100% | H | editor slots in FIRMWARE_RADIO_IMAGE 11.3 |
| Second light (side strip) | 72% of functions / 64% of bytes | L | dead on ND75 (driver `sidelight=0`) |
| Screen: UI state machine, draw events | 100% | M (gaps H) | gaps closed in FIRMWARE_RADIO_IMAGE 11.2 |
| Fonts | 100% | H | glyph map in FIRMWARE_RADIO_IMAGE 11.1 |
| Battery, gauge, charger | 100% | M-H gauge / L charger pins | CW2217-family (4.8) |
| Radio UART protocol | 100% | H framing / M event meaning | 4.10 and 4.11 |
| Flash layout, page loaders and savers | 100% | H | |
| SysTick and tick dispatch | 75% | H | |
| RTC (external I2C clock chip) | 91% | M | |
| Bootloader / ISP | not analysed on purpose | n/a | owner rule |

### 2.3 Image regions

| Range | Content | Status |
|---|---|---|
| `0x0000..0x0193` | vector table | H |
| `0x0194..0x6FFF` | code | 96-97% named |
| `0x7000..0x77FF` | default pages (`0x7000`, `0x7400`) | H |
| `0x7800..0x7FFF` | code, with ROM halfword `0x7FFC` = 35 (FnSwap pair count) | H |
| `0x8000..0x8BFF` | runtime / user pages (`0x8800..0x8BFF` all zero) | H |
| `0x8C00..0x8F7F` | code | named |
| `0x8F80..0x8FFF` | device info (read by radio cmd `02`) | H |
| `0x9000..0xAFFF` | user pages (zero in the image; `0x9000` has `[6]=2`, `[8]=2`) | H |
| `0xB000..0x1438F` | code | named |
| `0x14390..0x19F94` | data, 23,556 bytes | cited almost entirely; see below |
| `0x19F95..0x3FEFF` | erased (0xFF) | n/a |
| `0x3FF00..0x3FFFF` | end block; last 4 bytes `55 55 AA AA` | **not decoded** (L: an option/security marker; not looked at further, owner rule on boot areas) |

Data not explained:

* `0x151EE..0x154A5` (695 bytes): second-light tables, read by `0xE174..0xEEDE`. Dead on the ND75.
* `0x154AF..0x1551A` (108 bytes): unknown, probably also second-light data.
* The fonts at `0x1552A..0x19F94` are cited, but no glyph-level map has been made.

So 23,556 - 803 = about **96.6% of the data bytes are explained**, or 21% if the
fonts are counted as unexplained at glyph level.

### 2.4 Commands

| Interface | Commands accepted by firmware | Documented | Notes |
|---|---|---|---|
| USB HID begin opcodes (`0x3E8A`) | 21 | 21 | `05 10 11 12 13 14 15 16 17 18 19 20 22 23 26 27 28 38 72 AB E0`; side paths `F0`/`F5`/`F6` also documented; everything else NACKs |
| Radio `0x81` config frames (`0x5644`) | 15 command values, plus `8x` | 15 + `8x` | `02 03 05 07 09 0B 0C 0D 0F 1F 10 12 14 20 7F 8x`; this round added byte-level detail for `03`/`0D`/`7F`/`8x` |
| Module-to-MCU 3-byte frames (`0x4818`) | `5A xx`, `5B 21/22/23/31/32/33/42/43`, `5C xx`, `61 0D 0A` | all, at RAM-effect level | meanings M (4.10) |
| MCU-to-module frames (`0x4448`) | `A1..A9`, `AB`, `91` reply, `61 0D 0A` ping | all | FIRMWARE_NOTES section 7 |

### 2.5 Driver

| Area | Total | In docs or app | Gaps |
|---|---|---|---|
| English UI strings (language file, 369 lines of at least 3 characters) | 369 | 152 in docs, 145 in app source; 192 in neither | most of the 192 are window chrome, the macro-recorder dialog text, the GIF editor, update prompts, 22 effect names that belong to other products, and duplicates |
| Device XML menu flags for the ND75 | 11 | 11 after this round | `sidelight=0` and the wireless `screen=0` were undocumented |
| Key-encoder kinds (VA `0x4181A0`) | 13 types | 13 after this round | Windows Shortcut list, PC-side actions and the consumer id list are new here (4.12) |
| USB opcodes the driver sends | `02 05 F0 10 11 12 13 15 18 19 26 27 28 72` + `20` (live) | all | |
| Dongle (2.4G) commands the driver sends | as FIRMWARE_NOTES rounds 9-10 | all, except the hidden `7F` image path | `7F` length 03 at VA `0x4237D0`, hidden by `screen=0` |
| UI pages | Main, My Config, Macro Manager, User Lighting, Real-time Lighting, System Settings, Side Light, TFT/GIF editor, Firmware/Driver update | all but Side Light and the update pages were in docs | Side Light is disabled for the ND75; update pages are inert (`firmware file=""`) |
| Lighting effects (21 firmware modes, real-time effects) | | all (LED_EXACT, round 13) | |

## 3. Every still-undecoded piece, and why

| Piece | Where | Why still open | What would settle it |
|---|---|---|---|
| Boot / menu / slideshow bitmaps | external SPI flash from `0x740000` down (and other ext addresses) | **needs hardware**: not in the updater .rsrc (only RCDATA 4000 firmware and 4011 zip of another board) and not in the driver; the firmware has no ext-flash read opcode | an SPI-flash read of the chip on the board (clip on SPI1: SCK P0.12, MOSI P1.11, MISO P1.10, CS P0.13) |
| Charger state pins P1.17 / P1.16 meaning | `0x2018` | **needs the board**: code samples them but the polarity and charger chip are not visible | trace the PCB or read the levels while charging |
| Non-row wake pins P0.10, P1.1, P1.2 | `0xDBA` | **needs the board**: armed for both edges; candidates are a module wake/IRQ line and VBUS detect | PCB trace or logic probe |
| Meaning of the module events `5B 21/22/23/31/32/33/42/43` and the `5A` host-LED frame | `0x4818..0x49F6` | **needs the radio module firmware or a capture**: RAM effects are decoded (4.10), the module-side trigger is not | UART capture between module and MCU (P1.6/P1.7) during pairing, link loss and sleep |
| Exact slice and ISR cycle time | `0x611C` | **needs a scope**: the emulator counts instructions and the manual gives no flash wait-state cycle figures | scope on a PWM pin |
| Live-effect frame timing on the wire | driver | **needs capture**: the speed mapping is settled (FIRMWARE_RADIO_IMAGE 11.5: slider 0..15, divider `15 - s`, no 1..5 mapping); the tick period of the stream is not | usbmon capture while the driver runs |
| Key Response Time latencies | driver strings | the driver quotes wired latencies of 2-3 / 5-6 / 8-9 / 13-14 / 17-18 ms for levels 1-5. The firmware debounce counts 2/3/7/10/14 scan passes. At my pass estimate of 2.1-2.3 ms that gives about 4-32 ms, which does not match. The text is shared with other products (M87, Timeless82), so it may not describe the ND75 | measured key latency on hardware |
| Second-light orphan effects and tables | `0xE174..0xEF4A`, `0x151EE..0x1551A` | **not looked at, dead**: the ND75 has no side strip (`sidelight=0`) | not worth it |
| Dongle forwarding of radio `7F` / `8x` | dongle | **needs the dongle firmware**: none in the updater or driver (FIRMWARE_RADIO_IMAGE 9) | the dongle's firmware |
| Ext flash chip size and erase time | board | 16 MB inferred from `gif_maxframes = 141` (M-H); erase time decides whether the 500-read busy poll is enough | chip marking |
| Size-18 font past `'9'`, 12 px Chinese blitter | `0x15F8E`, `0x12C16` | table misaligned past 26 glyphs; 12 px path reads the 16 px table (firmware bugs, L whether reachable) | trace callers of `0x12C16` |
| Unnamed USB stubs | 2.1 list | **just not looked at**, low value | |
| End block `0x3FFFC` = `55 55 AA AA` | image tail | **deliberately not pursued** (boot/option area) | not needed for the app |
| nRF24 build option (MAP_2 Q9) | P3.5/P3.6 code | **not possible** from this image: the code is present but compiled out by config; the ND75 build uses the UART module | another build |

## 4. Decoded this round

### 4.1 Q1/Q2: timer meaning, slice time, refresh rate (H for registers, M for totals)

The details below agree with `SN32F290_MANUAL_CHECK.md` section 2.1, which was written at the same
time by another agent from the same manual.

* **Clock.**
  * PLLCTRL `0x8002` gives IHRC 12 MHz, M=8, P=2, so 48 MHz.
  * CLKCFG = 4 selects the PLL, and AHBCP = 0, so HCLK is 48 MHz (H).
* **Timer setup.** `0x1368E` sets PRE = `0x17` (/24) on CT16B0/1/2/3/5, so one tick is 0.5 us.
* **Slice timer.** CT16B3 has MR0 = `0xFF` with MR0IE|MR0RST, so 256 ticks = **128 us** to
  the interrupt (IRQ19).
* **ISR `0x611C`.**
  * It stops CT16B3, then stops and zeroes the PWM timers (`0x1364C`) and puts the PWM pins back to GPIO (`0x13764`).
  * It scans one key column, then re-enables PWM (`0x13614`).
  * It loads 15 match registers (`0x5D04`: CT16B1 MR4-MR10, CT16B2 MR0-3, CT16B0 MR0-3) and sets the pins (`0x5E08`).
  * Finally it restarts all timers.
* **Emulated ISR length.** 462 instructions without a scan, 744 with a scan and the LEDs on, and 458
  when the scan is complete. That is about 12-28 us at 48 MHz. The manual check's cycle model gives
  835 and 1,321 cycles, which agrees.
* **Totals (M).**
  * One slice is about 140-155 us.
  * 21 slices make one LED frame of about 2.9-3.3 ms, so the LEDs refresh at about 300-340 Hz.
  * A 15-column key pass takes about 2.1-2.3 ms.
* **PWM mode 1.** The output is low while TC < MR, so LED on-time is about
  value x 0.5 us per slice (M-H on polarity). CT16B5 PWM2/3 are enabled but always
  have MR = 0. Their role is L.
* **Reproduce.**
  1. Load the image with `fmtools/emu.py` `Emu()`.
  2. Write 1 to `0x400060A8` (CT16B3 RIS MR0IF).
  3. Set `[0x20000042]` (scan-done flag), `[0x20000145]` (LED on) and `[0x2000017D]`.
  4. Count `UC_HOOK_CODE` hits for `e.call(0x611C)`.

### 4.2 Q10: slideshow timer unit (H)

`0x12044` is called at `0x52E`, inside the 2 ms block of the main loop `0x42A`, so
the unit is **2 ms**. The frame limit is header byte `[frame+1]`. Values of 15 or less are
replaced by 25, so the minimum frame time is 50 ms.

### 4.3 Q11: FnSwap / OS tables and the 0xDF key (H)

* **Tables.** There are four tables of 35 pairs each (70 bytes; the count is ROM halfword `0x7FFC` = 35):

  | Address | Table |
  |---|---|
  | `0x1477C` | OS 0, Windows |
  | `0x147C2` | OS 1, Mac |
  | `0x14808` | OS 2 |
  | `0x1483E` | OS 3 |

  **Correction:** the docs give `0x147C0` / `0x14804` / `0x1483A` and 68 bytes. Those are wrong.
* **Lookup.** `0x2FC6` always searches the key column of table `0x1477C`. `0x2FEA` then takes the
  byte at +1 (Fn held, `[0x20000048]`) or at +0, from the table picked by `[0x2000004C]`.
* **The 0xDF key.** Key codes `0x31` and `0x32` (the ISO "#" position) map to `0xDF` in tables 0 and 1. Tables 2 and 3
  hold codes for another layout.
* **Consumer table.** It is at `0x14884` (used at `0x21D6`), not `0x14880` (correction).

### 4.4 Peripheral and pin corrections (H, manual)

Most of these were found independently by the manual check.

| Old label | Correct |
|---|---|
| `0x40042000` "timer E" | PFPA pin mux, written only by `0xA58`. Panel SPI0: SCK P3.0, MOSI P3.2, MISO P3.1, CS P1.8. Ext-flash SPI1: SCK P0.12, MOSI P1.11, MISO P1.10, CS P0.13. UART2: TX P1.7, RX P1.6. PWM pins as in the manual check section 1.4 |
| IRQ0 "wake pin ISR" `0x962` | NDT 5 V noise detector. It sets `[0x20000026]`, which SysTick clears after `0x5A` ticks (45 ms) of quiet; read at `0x10CE` |
| IRQ6 "UART ISR" `0x13A44` | SPI0 DMA done. It clears RIS, **sets `[0x20000258]` = 1** (this answers MAP_2's "who sets 0x20000258"), raises both chip selects (P0.13, P1.8) and disables IRQ6. `0x13A84` is the timeout fallback. Raising the flash CS suggests flash data is streamed straight to the panel (M-L) |
| nRF24 pins "P4.x" (MAP_2 9.6) | `0x4004A000` is GPIO3, so the pins are **P3.5 / P3.6** |
| `0x13B76` "baud divisor" | UART IE = `0x317`. The baud rate is 48 MHz / (16 x 26), FD = 0, which gives **115,385** (H) |
| `0x40034000` | LCD controller block (Reset writes 2 and toggles AHBCLKEN) |
| Round 12 verdict 5, "UART wakes the MCU" | Wrong. Deep sleep (`PMU_CTRL` `[0x40032040]` = 2) wakes only on GPIO, RTC, LCD or reset. |

`0xDBA` arms these wake pins:

| Port | Pins |
|---|---|
| P0 | P0.10 (both edges), P0.18, P0.19 |
| P1 | P1.1, P1.2 (both edges), P1.14, P1.15, P1.19 |
| P3 | P3.19 |

The rows P1.14, P1.15, P1.19, P3.19, P0.19 and P0.18 are among them. UART RX P1.6 is **not** armed.

### 4.5 Q5: timeouts of UI states 8-12 (H, emulated)

* **No timeout.** Feeding only the 100 ms heartbeat (input `0xE`) for 3,000 steps (300 s), none
  of states 1-12 changes state, so there is no inactivity timeout.
* **State 1 with battery bucket 0.** Every 5 heartbeats (0.5 s) it queues draw event `0x11`
  (one-bar icon), or `0xE` while charging. The code is `0x109B0..0x109D8`, with counters `[UI+0x24]`
  and `[UI+0x26]`.
* **State 8.** It blinks every 0.4 s, alternating draw events `0x48` and `0x39`.
* **Reproduce.**
  1. Use `m2/ui_emu.py`: `e = mk(state, 0xE)`.
  2. Each step, write `0xE` at `QBASE + head` (`QBASE = 0x200020D9`, head `[UI+1]`, `UI = 0x200001D4`) and advance the head mod 50.
  3. Call `0x10794` and record the stubbed draw calls.
  4. For the battery case, set `[0x200000EC]` (bucket), `[0x20000055]` (charging) and `[0x20000056]` (full).

### 4.6 Q6: page `0x8000` byte `0x10` = `[0x2000004D]` (M-H)

It is written only by the loader `0xB0F2` and read at three places:

* `0x20A8` in `0x2092`, gated by the countdown `[0x20000057]`, which has **no writer**. That path is dead,
  so MAP_2's "UI input `0xA` from `0x2092`" never fires.
* `0x6270` in `0x626E`, which sets `[0x2000019C]` and periods `0x50` / `0xC8` for `0x2000019A`.
  `0x626E` has **no caller**.
* `0xDF4C`, which saves it back.

So the byte is effectively unused, with a ROM default of 0. "No writer" was checked with
`basewr.py` (literal base plus offset) and a direct literal search. An indirect
write through a computed pointer cannot be ruled out, hence M-H.

### 4.7 New dead feature: WASD / arrow swap (H code, M "dead")

* **What the code does.** `0x320E` remaps codes `0xF8..0xFF` through 8 pairs at `0x14874`, swapping W/A/S/D with
  Up/Left/Down/Right, when the flag `[0x2000004A]` is set.
* **Why it is dead.** `[0x2000004A]` has no writer, and the base table `0x146D4` holds no code at or above `0xF8`.
* **Use for a virtual ND75.** Ignore it.

### 4.8 Q8: fuel gauge (M-H)

* **Register access.**
  * Bit-banged I2C to address `0xC6` / `0xC7`.
  * Register 8 is written `0xF0`, then `0x30`, then `0x00`.
  * An 80-byte battery profile is written from register `0x10` (`cmp r4, #0x50` at `0x133F8`).
  * Register `0x0B` gets `|= 0x80` (profile-update flag).
  * SOC is read from registers 4/5, VCELL from 2/3, and register 6 is also read.
* **Part.** This is the CellWise **CW2217-family** register map (CW2217B / CW2218), not CW2015, which uses a
  64-byte profile at `0x10`. The basis is my knowledge of the vendor's Linux driver, not a datasheet here.
* **Charger.** The charger chip is still unknown (needs the board).

### 4.9 Q3: is there an external-flash content pack anywhere? (H: no)

* **Updater resources.** The updater `.rsrc` (raw offset `0x1B2400`, 420 KB) holds only:
  * cursors, icons, dialogs and strings
  * RCDATA 4000, the firmware
  * RCDATA 4011, a zip with the hex file of a different SN32F290 board, 8 UI BMPs for that board, a Thumbs.db, an ini and a guide
  * short strings: 4008 "36B5", 4009 "2BA7", 4010 "SN32F290", 4013 "Build time:2025/06/11 17:41", 4014 "25FD", 4016 "SN32F290.hex"
  * an 8-character password-like string (4007), not reproduced here
* **Driver.** It has no pack either, and it never sends `0x38`.
* **Result.** The ND75's boot and menu pictures exist only on its SPI flash.

### 4.10 Module-to-MCU frames, byte by byte (H for RAM effects, M for meanings)

**Parser `0x4818..0x49F6`** (inside `0x4448`).

* **Buffer.** Frames are received into `0x200025EC`; the "frame ready" flag is `[0x2000025E]` and the
  byte count is `[0x2000025B]`.
* **State block.** Call the state block `R = 0x200000DC`. Then `R+2` = `0x200000DE` is the link mode (0 USB, 1 BT, 2 2.4G).
* **Framing.**
  * `61 0D 0A` ("a\r\n") is a sync/reset. It clears `R+7`, `R+9`, `R+0xB`, `R+0x16`, `R+0x17`, the buffer and the count.
  * Other frames are 3-byte triples `type code check`, with check = type + code (mod 256).
  * Up to 4 triples can arrive back to back. At counts 6, 9 and 12 the buffer is shifted down by 3 and
    parsed again.
  * A count of `0x22` (34 bytes) in link mode 2 goes to the `0x81` config handler `0x5644`.
    Any other count is dropped.
* **Effects.** After a valid triple, `R+0xA` = 1 (frame seen) and the type selects the effect:

| Frame | RAM effect | Likely meaning |
|---|---|---|
| `5B 43 9E` | count := 0, flag := 0 (abort) | resync (M) |
| `5B 42 9D` (count 3) | `R+7` := 0, `R+0x16` := 0, `R+0xA` := 1 | link-status reset (L) |
| `5A xx` (link mode not 0) | if xx < 8, host LED byte `[0x200012EC]` := xx (Num/Caps/Scroll bits); in 2.4G, if `R+0xF` == 0, then `R+0x13` := 15 (queues `A6 FF 01` after about 15 ticks); then `R+0xF` := 1 | host LED report from the PC (H) |
| `5C xx` | ignored | |
| `5B 21` | `R+0x1E` (`0x200000FA`) := 600; call `0x440E` | link timer start: pairing/searching (M) |
| `5B 22` | word `R+0x24` (`0x20000100`, the idle countdown) := 100 | short sleep countdown, 10 s (H effect) |
| `5B 23` | `R+0x1E` := 0, `R+6` := 0, `R+8` := 0 | link timer stop (M) |
| `5B 31` | `R+0xF` := 0, `R+0x19` := 0, word `R+0x28` (`0x20000104`) := 600; call `0x43F8` (sets `0x200000E0` = 1, pauses the idle countdown) and `0x43B2` (link screen) | link lost / reconnecting (M) |
| `5B 32` | in 2.4G with `R+0xF` == 0, `R+0x13` := 15; `R+4` := 0, `R+7` := 0, `R+0xF` := 1; reload the idle countdown `0x4380` | link up (M-H) |
| `5B 33` (link mode not 0) | host LED byte := 0, `R+7` := 1, `R+0xF` := 0; reload `0x4380` | link dropped (M-H) |

So `R+0xF` (`0x200000EB`) is the "link up" flag that the docs call the link flag,
and `R+0x13` (`0x200000EF`) is the `FF 01` countdown already in FIRMWARE_NOTES.
Reproduce by reading `ann.txt` lines `4818..49F6` (or llvm-objdump of `img.bin` at
that range). No emulation is needed.

### 4.11 Radio config commands, new byte-level detail (H)

* **`03` / `0D`: write one key.** `03` is the base layer, `0D` the Fn layer. The handler calls
  FlashPatch on page `0x9400` (`03`) or `0xAC00` (`0D`) at offset `[1] x 4` with 4 data bytes. It then
  writes the validity word at offset `0x23C`, which is two page rewrites per key.
* **`7F`: image upload begin** (handler `0x5A08`).
  * The total chunk count is data bytes 1..3 (24-bit), stored in `[0x200000D4]`. The counter `[0x200000D0]` := 0
    and the ext address `[0x200000CC]` := `0x740000`.
  * It disables IRQ19, stops the PWM, LEDs and matrix, sets the menu cursor `[0x200001DB]` := 9 and UI state `0xE`.
* **`8x`: image chunk** (handler `0x5ACC`).
  * The index is `(cmd & 0xF) << 16 | chunk << 8 | len` (round 16: verified in the emulator and in the
    driver; there is no length field).
  * 28 bytes go to `0x740000 + 28 x index` via `0x6F06`, which erases a 4 KB sector whenever the
    address is 4K-aligned.
  * It shows "LOADING" at index 1, then a percentage.
  * On the last chunk it saves (`0xDEEE`) and sets `[0xB0]` := 3. It then enters user pictures if the cursor is
    9, otherwise it goes to UI state 1 plus the status screen. Then it runs `0x1368E` (timers back on). (Round 16: `0x4380`, the idle reload, runs at the start of every `8x`.)
* **Driver side.** The driver's dongle image upload is `7F` with length 03 (VA `0x4237D0`). It is hidden for the
  ND75 because `menu_wireless screen=0`.
* **Round 16:** full frame layout, replies, failure cases, the 24-bit wrap into the factory assets and example
  frames are in [FIRMWARE_RADIO_IMAGE.md](FIRMWARE_RADIO_IMAGE.md).

### 4.12 Driver features not documented before (H, static strings and code)

* **Device XML** (ND75 entry in the Inno stream at offset `0xA7E866`).
  * `menu`: macro=1, light_mode=1, **sidelight=0**, user_light=1, custom_light=1,
    music=1, screen=1.
  * `menu_wireless`: the same, but **screen=0**.
  * `function`: fn_layer=1, sleep_time=1, key_respondtime=1. There is no Win-lock / Alt+F4 / Alt+Tab
    flag, so the "Disable Windows Key / ALT+F4 / ALT+TAB" strings are probably hidden for the ND75 (M).
  * `firmware version=100 file="" url=""`, so the update page is inert. `config.xml` URLs are empty.
  * `cmd_delaytime 35`.
  * `screen`: gif_headlength=256, gif_maxframes=141, 135x240.
  * `light`: default mode 11, brightness 5/5, speed 3/5.
  * 81 keys, 17 columns, 6 rows.
* **Side Light page.** Strings 660-670: Flowing Light, Red, Yellow, Green, Ice Blue, Blue, Pink,
  White, Neon, Off. It is disabled for the ND75, which matches the dead second-light code.
* **Key-encoder kinds, VA `0x4181A0`.**

  | Kind | Type | Bytes sent |
  |---|---|---|
  | 1 | disable key | `05 03` |
  | 2 | key | `02 mod usage` |
  | 3 | macro | `06 idx run count` |
  | 4 | default | nothing |
  | 5 | mouse | |
  | 6 | multimedia | `03` + one of `CD B7 B6 B5 E9 EA E2` |
  | 7 | Windows Shortcut | see below |
  | 8..0xB | PC-side actions | `05 02 id` |
  | 0xC | consumer list | via `0x419440`, see below |
  | 0xD | multi-key | `07 a b c` |

  * **Kind 7, Windows Shortcut:** 1 Win+D, 2 Win+E, 3 Win+L, 4 Ctrl+W, 5 Alt+Tab,
    6 Ctrl+C, 7 Ctrl+V, 8 Ctrl+X (combo filled at `0x411A97..0x411C80`). Values `0xB` and `0xA` give `02 01 00`
    and `02 02 00`, of unknown origin. The strings "Log Off / Sleep / Shutdown / Restart" (256-259) are present but not offered.
  * **Kind 0xC, consumer list** (ids 500-517): `0x194`, `0x192` Calculator, `0x18A` Mail, `0x183`, `CD`, `B7`,
    `B6`, `B5`, `E9`, `EA`, `E2`, `0x223` Home, `0x227` Refresh, `0x226` Stop, `0x224` Back,
    `0x225` Forward, `0x22A` Bookmarks, `0x221` Search.
* **Correction.** The "0x2B" in the round-10a USB opcode list is a false positive: `0x2B04` at VA
  `0x418486` is the Alt+Tab key encoding.
* **Other driver-only items, PC-side.** None of these need firmware support:
  * Automatic Start
  * Minimize to Tray
  * Export Lighting Scheme / Export Macro
  * "Save data and upload boot animation" (string 848, the GIF upload via `0x72`)
  * Fn Switch Momentary/Toggle (settings byte `[5]`)
* **Not checked.** The app (`desktop/nd75-app/src/actions.rs`, `nd75-protocol/src/keycodes.rs`)
  already has ShowDesktop, SwitchWindows, Calculator and Homepage. I did not check whether the app
  sends the same bytes as the driver.

### 4.13 Small items

* **`0x7FBE`.** A delay loop of about 1 us (emulated).
* **`0x6FBA`.** PRNG seeding (M). The LED random paths read the SysTick VAL (range 0..23999), as the
  manual check also notes.

## 5. Corrections to existing docs (not applied; listed for the owner)

1. The FnSwap table addresses are `0x1477C` / `0x147C2` / `0x14808` / `0x1483E`, 70 bytes each, not
   `0x147C0` / `0x14804` / `0x1483A` with 68 bytes. The consumer table is at `0x14884`, not `0x14880`.
2. `0x40042000` is PFPA, not timer E. IRQ0 is NDT, not a wake pin. IRQ6 is SPI0 DMA, not UART.
   `0x13B76` writes UART IE, not the divisor.
3. The nRF24 pins are P3.5 / P3.6, not P4.
4. The UART cannot wake deep sleep; Round 12 verdict 5 is wrong.
5. `[0x20000258]` is set by the SPI0 ISR `0x13A44`.
6. MAP_2 "UI input `0xA` from `0x2092`" is dead (no writer of `[0x20000057]`).
7. Driver opcode `0x2B` is a false positive.

## 6. Virtual ND75 readiness

| Component | Decoded enough to model? | Missing |
|---|---|---|
| CPU and code | yes: the image is complete and runs in Unicorn today | nothing for the code itself |
| Clock / SysTick / CT16B timers | yes (48 MHz, 0.5 ms tick, 128 us slice) | real cycle timing (scope) for exact frame rate |
| Key matrix | yes: rows and columns via GPIO + PFPA, scan in the ISR, debounce presets | physical key-to-matrix map is in docs; nothing missing |
| LEDs | yes: bit-exact frames (LED_EXACT) and PWM pin map | gamma / colour of real LEDs (cosmetic) |
| Screen (135x240 TFT on SPI0; the panel controller part is not identified) | yes for commands, UI states, internal fonts | **ext-flash pictures (needs SPI-flash dump)**; without them, boot/menu screens render blank or with placeholders |
| External flash | write path known (SPI1, `0x6F06` sector erase + program) | its contents |
| USB | descriptors, HID engine and all opcodes known | a **USB device-controller model** (`0x4005C000` registers, EP0 / EP1-4 FIFOs) to feed SET/GET_REPORT into the real code; or bypass by calling the command engine directly |
| Radio module | UART frames both ways known at byte level | module behaviour (when it sends each `5B` event) has to be scripted |
| Battery / gauge / charger | gauge register map known | charger pin polarity; a simple model is fine |
| Sleep / wake | PMU, wake pins known | which non-row pin is which (cosmetic for a virtual board) |

Two ways to build it:

1. **Run the real image.** Use Unicorn plus peripheral models: timers firing IRQ19, the GPIO
   matrix, SPI0 to a framebuffer, SPI1 to a flash file, UART2 to a scripted module, USB
   registers. This is the most faithful approach and also tests custom firmware. Most of the work is the USB
   controller model and the IRQ scheduling. The existing `emu.py` and `ui_emu.py` already
   run large parts (the ISR, the UI state machine, the LED engine).
2. **Re-implement.** Re-implement from the docs, using LED_EXACT for lighting and the UI state tables for the screen.
   This is faster to build but cannot run custom firmware.

## 7. Ranked next steps

1. **Dump the external SPI flash on real hardware.** This is the only way to get the boot and menu images, and
   the single biggest gap for a 1:1 virtual screen. It is a read only: never write.
2. **Build a USB device-controller model for the emulator.** This unlocks running the
   real image end-to-end with the app talking to it.
3. **Capture the module UART (P1.6 / P1.7) during pairing, link loss and sleep.** This turns
   the `5B` event meanings in 4.10 from M into H.
4. **Map the glyphs** by emulating the text routine, for pixel-exact text without hardware.
5. **Emulate the draw-event gaps** (MAP_2 Q4) and the per-key editor slots (Q7). These are cheap and need only the emulator.
6. **Check that the app's Windows-Shortcut and consumer bytes match the driver encoder** (4.12).
7. **Measure the slice time with a scope** on one PWM pin, to settle the refresh-rate and debounce-latency
   figures.
8. **Apply the corrections in section 5** to the older docs, when the owner wants.
9. Low value: the second-light orphans, the USB stubs and the `0x3FFFC` marker.
