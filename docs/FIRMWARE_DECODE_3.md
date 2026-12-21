# Firmware decode, round 3

The image is the SN32F299 firmware from the updater: 262,144 bytes, word sum `0x25FD`. This
round settles more of the M/L items in `FIRMWARE_COMPLETENESS.md`. It used static reading with two
new cross-reference scripts, and a cycle-counting Unicorn run of the real scan ISR and main loop.

All addresses are image offsets (flash). RAM is written `[0xNN]`, which means `0x200000NN`, unless a
full address is given. Each claim has a confidence tag:

* **H**: read instruction by instruction, or emulated, with no assumption left.
* **M**: the code is clear, but a number depends on a model (for example cycle timing), or an
  indirect write cannot be ruled out.
* **L**: an inference.

Analysis only. Nothing here was sent to a device. Bootloader, ISP and flashing paths were not
analysed, under the owner's rule.

## 0. New tools (`tools/fw/`)

| Script | Purpose |
|---|---|
| `xref.py IMG ADDR[-END] ...` | Static data cross-reference. Tracks registers loaded from literal pools through `movs`/`adds`/`subs`/`lsls` and reports every R/W/LIT access to an address range. Path-insensitive: one register may hold different bases on different paths, so check hits by reading (see 5.3) |
| `funcs.py IMG [--list / --callers ADDR / ADDR]` | Function starts (vectors, `bl` targets, `push {..lr}` after a return). For one function it prints callers, callees, and the RAM, peripheral and flash addresses it reaches |
| `timing.py IMG [--ws N --preset P --col C --row R --trials N --boot-ms MS --state FILE]` | Cycle-model emulation on top of `emu.py`. Delay loops really run. It has a key-matrix model on the row pins and delivers IRQ19 and SysTick at their timer periods. It boots (or loads a snapshot), then reports ISR length, slice period, scan-pass period, main-loop pass, and press-to-accept latency |

Cycle model (Cortex-M0 TRM): ALU 1, LDR/STR 2, PUSH/POP 1+N, POP {pc} 4+N, taken branch 3,
untaken conditional 1, BL 4, BX 3, exception entry and exit 16 each. `--ws` adds flash wait states
per fetch. The manual gives no wait-state figure, so `--ws 0` and `--ws 1` bracket it.

## 1. Settings page `0x9000`, field by field

### 1.1 Who reads which byte (H)

* **Boot loader `0xB0F2`** reads only three bytes of `0x9000`:
  * `[5]` goes to `[0xB7]` (Fn latch enable),
  * `[6]` goes to `[0xEE]` (sleep preset),
  * `[8]` goes to `[0x51]` (debounce preset).

  Then it calls `0x4380` (idle reload).
* **Write path `0x3C6C`.** It runs only when the write base is `0x9000`; the radio config path
  `0x57F8` does the same. It applies the page like this:

  | Byte | Goes to | Meaning |
  |---|---|---|
  | `[0]` | `[0xB1]` bit 0 | no reader |
  | `[1]` | `[0xB1]` bit 4 | no reader |
  | `[2]` | `[0xB1]` bit 5 | Disable Alt+Tab |
  | `[3]` | `[0xB1]` bit 6 | Disable Alt+F4 |
  | `[4]` | `[0xB1]` bit 7; also `[0x4F]` bit 0 when OS mode `[0x4C]` = 0 | Win lock (bit 7 has no reader) |
  | `[5]` | `[0xB7]` | Fn latch enable |
  | `[6]` | `[0xEE]` | sleep preset |
  | `[8]` | `[0x51]` | debounce preset |

  Then it calls `0x4380`.
* **The only reader of `[0xB1]` is `0x325A`.**
  * Bit 5 drops usage `0x2B` (Tab) while Alt is held. The Alt flag `[0x4E]` is set at
    `0x323E`/`0x3246` for `0xE2`/`0xE6`.
  * Bit 6 drops `0x3D` (F4) while Alt is held.

### 1.2 Consequences

* **The Alt+Tab and Alt+F4 locks are lost at power-off (H, modulo an indirect write).**
  `[0xB1]` is not rebuilt at boot: `0xB0F2` does not touch it. So the locks hold only until power
  is lost, and come back only when the page is written again. Whether the Win lock `[0x4F]`
  survives depends on another saver; that was not checked this round.
* **The sleep preset is reloaded raw every second (H).** In the 100 ms block, every tenth pass
  (`0x744..0x75A`) reloads `[0xEE]` from raw flash `0x9006`, with no clamp.
* **Defaults.** The image holds `0x9000` = zero except `[6]` = 2 and `[8]` = 2 (H). Preset 2 is the
  out-of-box sleep (5 min) and debounce (threshold 3) value.

### 1.3 Idle reload `0x4380` (H)

| `[0xEE]` | Countdown `[0x100]` (100 ms units) | Time |
|---|---|---|
| 0 | not reloaded | never sleeps |
| 1 | 600 | 1 min |
| 2 and any other value | 3000; the preset is also forced to 2 | 5 min |
| 3 | 18000 | 30 min |

* If the link is not up (`[0xEB]` = 0), the countdown is replaced by 100 (10 s).
* Callers: `0x194`, `0x804`, `0x318E` (every key event), `0x3C22`, `0x4448`, `0x5644`,
  `0xB086`, `0xB6FC`, `0x10794`.

## 2. Other flash pages

| Page | Finding | Conf. |
|---|---|---|
| `0x8000` | `0xDEEE` writes `0x14` bytes through `0x1EAE` from RAM `0x20001788`. Bytes `0..0x10` are as MAP_2. Bytes `0x11..0x13` come from `0x20001799..0x2000179B`, just past the struct | H |
| `0x8000` | `0xB6A2` (called from `0xB6FC`, the reset blink) changes only `[0xA]`/`[0xB]` (link mode and BT slot) and copies the rest back from flash | H |
| `0x8000 + 0x30` | `0xDFC6` writes 7 bytes of `0x20001408` (`[4..6]`, `[0xB..0xE]`) there. **It has no caller (orphan)** | H |
| ROM `0x7004`/`0x7005` | brightness and speed defaults. `0x7006` is read only at `0xE36C` (second light, dead) | H |
| `0x8080..0x8480` | five literals at `0xCB68..`: per-key profile slots, as FIRMWARE_RADIO_IMAGE 11.3 | H |
| `0x8840` | sequence store, used at `0x2492` | H |
| `0x8F80` | device info, read only by USB `05` (`0x40B8`) and radio `02` (`0x56F6`) | H |
| `0x9400`, `0x9800`, `0x9C00`, `0xAC00` | erased on begin of `11`, `13`, `23`, `27` (and `0x9000` on `17`); written 64 B per packet by `0x3C22` (section 4). Byte layouts are as the earlier docs; no new field was found | H for the write path |
| `0x9800` | after the last packet, `0x3C22` sets `S[0]` = `0xFF`, calls `0x3B8E`, and sets `[0xB6]` = 1 (reload flag) | H |
| `0x9400` | the validity word at offset `0x23C` overlapping slot 143 was **not settled** this round | open |

## 3. USB stack (was M, now H for code)

### 3.1 ISR `0xF06` dispatch (H)

| INSTS bit | Handler |
|---|---|
| 0 or bit 25 | `0xEEC` |
| 31 bus reset | `0xEEC`, then `0x12FC` |
| 30 suspend | `0x1326` (sets flag bit 1) |
| 29 resume | `0xEEC`, then `0x1332` (flag bit 2) |
| 23 SETUP | `0x181E` |
| 22 EP0 IN | `0x18A6` |
| 21 EP0 OUT | `0x194C` |
| 20, 19 | clear, and stall EP0 |
| ACK 8..13 (EP1..EP6) | `0xEBE`, `0xEB2`, `0xEA0`, `0xE94`, `0xE88`, `0xE7C` |
| NAK 0..5 | `0xE72`, `0xE68`, `0xE5E`, `0xE54`, `0xE4A`, `0xE40` |
| 26 (with INTEN bit 30) | `0x1358` |

* **The ACK and NAK stubs** only write their INSTSC clear bit.
* **EP3 OUT.** `0xEA0` also calls `0xB2C`, which reads 16 words per packet into `0x20000298`.
  After 64 packets it sets `[0x30]` = 1.
* **`0xECA(ep)`** stalls an endpoint: EPnCTL = `0xE0000000`. It stalls EP0 only if PRESETUP is clear.
* **Any USB interrupt clears `[0xAC]`** (at `0xF16`). While `[0xAC]` is set, LED compose blanks.

### 3.2 EP0 OUT `0x194C` (H)

* **Data stage of a SET_REPORT (state `[0x12FE]` = 1).** It copies 16 words into `0x12EC+0x14`.
* **Reserved signature.** If the first 8 bytes equal the reserved bootloader signature, the packet
  is acknowledged and dropped here: `[0x3C]` bit 0 is not set. That path was not followed, under
  the owner rule.
* **Otherwise** it sets `[0x3C]` bit 0, the request for the command engine.
* **Live per-key stream.** If state `[0xB0]` = 2 and live `[0xB2]` != 0, it clears bit 0 again and
  handles the packet in place. That is 16 records of `(index, R, G, B)`. The index goes through the
  LED map `0x15120`, and the value is stored as a halfword into the PWM arrays `0x2000179C`,
  `0x200018C2` and `0x200019E8`. Then the `[0xBC]` count is decremented; at 0 the state becomes 3.
  So opcode `20` frames never touch flash.
* **Other data stages** go to `0x1240` with `[0x34]`, and bit 13 of the flags is set.
* **The status stage** is re-armed with `0x119E(0, 0)`.

### 3.3 Standard requests, table `0x17CC` (H; corrects MAP_2's names)

| bRequest | Handler |
|---|---|
| 0 GET_STATUS | `0x1724` |
| 1 CLEAR_FEATURE | `0x1674` |
| 3 SET_FEATURE | `0x1600` |
| 5 SET_ADDRESS | `0x15CA` |
| 6 GET_DESCRIPTOR | `0x1566` |
| 7 SET_DESCRIPTOR | `0x14BA` (stall) |
| 8 GET_CONFIGURATION | `0x147A` |
| 9 SET_CONFIGURATION | `0x13E6` |
| 10 GET_INTERFACE | `0x13AA` |
| 11 SET_INTERFACE | `0x1362` |
| other | stall |

### 3.4 HID class requests, table `0x1D62` (H; these were the "unnamed stubs")

| bRequest | Handler | Behaviour |
|---|---|---|
| 1 GET_REPORT | `0x1CDC` | **IF0:** Input → `0x1CBE` (8 B); Output → `0x1C9C` (host LED byte); Feature → `0x1C60`, which sets `[0x3C]` bit 1 and returns 64 B from `0x12EC+0x14`. **IF3:** Feature → `0x1C60`. **IF1/IF2:** Input, only when protocol = 1 → `0x1C42` / `0x1C24` (5 B) |
| 2 GET_IDLE | `0x1BE4` | IF0 only |
| 3 GET_PROTOCOL | `0x1BA4` | |
| 9 SET_REPORT | `0x1B72` | IF0 or IF3 only. Type 2 (Output) → `0x1B50`; type 3 (Feature) → `0x1B3E`, which sets `[0x12FE]` = 1. Anything else stalls |
| 10 SET_IDLE | `0x1B02` | interface ≤ 3; stores `[0x12FC]` |
| 11 SET_PROTOCOL | `0x1AB8` | interface ≤ 2; stores `[0x12FD]` |

**New:** the 64-byte feature command channel answers on **interface 0 as well as interface 3** (H).

### 3.5 Helpers (H)

| Address | What |
|---|---|
| `0x116C` | clear EPTOGGLE |
| `0x117A` | EPnCTL = 0 |
| `0x118C` | enable + NAK |
| `0x119E(ep, cnt)` | enable + ACK + count |
| `0x11B4` / `0x11F6` | USB SRAM window 2, read / write |
| `0x11CC` / `0x120A` | byte read / read-modify-write in an EP buffer. **No callers** |
| `0x1240` / `0x125C` | window 1, read / write |
| `0x1274` / `0x1286` / `0x12A2` | NVIC ISER / ICER / ICPR |
| `0x14C4` | pack 4 bytes into a word |
| `0x12FC` | bus reset: clear INSTS, flags = 1, state 0, ADDR 0, stall EP0, disable EP1..6 |
| `0x1344` | USB_CFG \|= `0x48000000`, clear bit 25 |
| `0x1078` | **remote wakeup**: SGCTL = 6, wait `0x5DC` loops (about 156 us), SGCTL = 5, wait `0x13880` loops (about 8.3 ms), clear flag bit 2 |

RAM layout:

| Address | Content |
|---|---|
| `0x200012D8` | setup packet (wValue `0x12DA`, wIndex `0x12DC`, wLength `0x12DE`) |
| `0x200012E0` | configured |
| `0x200012E8` | flags: bit 1 suspend, bit 2 resume, bit 7 remote-wake enabled, bit 18 key wake |

## 4. Command engine, full error paths (H)

### 4.1 Begin `0x3E8A`

* **Returns 1 (accepted)** for `05 10 12 14 15 16 22 26 28 38 72 AB E0 F1 F2 F3`.
* **Erase at begin:**

  | Opcode | Page erased |
  |---|---|
  | `11` | `0x9400` |
  | `13` | `0x9800` |
  | `17` | `0x9000` |
  | `23` | `0x9C00` |
  | `27` | `0xAC00` |

* **Flag-only opcodes:**
  * `18`: `[0xB5]` &= ~`0x40`.
  * `19`: `[0xB5]` \|= `0x40`.
  * `20`: `[0xB4]` = `0x32`.
* **Side paths:**
  * `F0`: save (`0xDEEE`) and `[0xB8]` = 0.
  * `F4` and anything ≥ `F7`: NACK.
  * `F5`: clear `[0x3C]` bit 1, `[0xB4]` = `0x32`.
  * `F6`: reply `[4]` = `[0xEC]` (battery bucket).
* **Every other value returns 0.**

### 4.2 Header check `0x3FD6`

* It runs only if `[0x3C]` bit 0 is set and byte 0 is 4.
* The count is the 16-bit value at bytes `[8..9]`.
* **ACK:** `[3]` = 1, `[0xB5]` \|= `0x11`.
* **NACK:** `[3]` = `0xFF`, `[0xB5]` = 0.

### 4.3 Second stage

It runs on GET_REPORT (feature), with `[0x3C]` bit 1 and `[0xB5]` bit 4 set.

* **Count check `0x3E6A(max)`.** The request passes if count ≤ max:

  | Opcode | Max count |
  |---|---|
  | `05` | 2 |
  | `10`/`11` | 9 |
  | `26`/`27` | 9 |
  | `12`/`13` | 1 |
  | `22`/`23` | 9 |
  | `14` | `0x30` |
  | `15` | `0x31` |
  | `16`/`17` | 1 |

* **`0x3E60(base, count, state)`** sets base `[0xC4]` and count `[0xBC]` (+1 for reads). State 1
  means read, 2 means write.
* **Per opcode:**
  * `20`: state 2, `[0xB2]` = 1 (live stream, 3.2).
  * `F5`: `[0xB9]` = 1, `[0xB3]` = 0, state 1.
  * `38`: state 5. Ext address 0, counters reset, NVIC and peripherals off, cursor 0, UI state `0xE`.
  * `72`: the same as `38`, with ext address `0x740000` and cursor 9.
  * `28`: state 6.
  * `AB`: state 4.
* **An unknown opcode or a failed count** resets the `[0xB0..]` fields.

### 4.4 State dispatch `0x42CE` (switch on `[0xB0]`)

| State | Handler | What it does |
|---|---|---|
| 0 | `0x3FD6` | header check (4.2) |
| 1 | `0x3D28` | read: 16 raw flash words per GET, with a running sum. In F5 mode it returns `[slot, R, G, B]` low bytes from the PWM arrays through `0x15120`. At count 0 → state 3 |
| 2 | `0x3C22` | write: erase on each 1 KB boundary, program 64 B with `0x1FB0`, sum. Applies settings when the base is `0x9000` (1.1). Last packet → state 3 |
| 3 | `0x3B28` | END. It needs `04 02`. Reply `[3]` = 1 and `[4..7]` = sum; `[0xB5]` \|= `0x10`; RTC read; `[0xBA]` = 2. Otherwise `[3]` = `0xFF`. Afterwards `[0xB8]` = 0 if `[0xB6]` = 0 |
| 4 | `0x3B12` | `AB` |
| 5 | `0x3A34` | `38` / `72` (ext flash) |
| 6 | `0x39DC` | `28` |

**Timeout `0x4316` (H code, M time).** `[0xBE]` counts calls, one per 1 ms block. Past 2000 calls
(about 2 s with no traffic) it zeroes the feature buffer and sets `[0x3C]` = 0, state 0 and
`[0xB8]` = 0. This is the only recovery from a half-finished transfer.

### 4.5 Live window `[0xB4]` (H, corrects "100 ms")

`[0xB4]` is decremented in the 100 ms block. So `0x32` means **5.0 s**, not 5 ticks.

* It is loaded by begin `20` and `F5` (`0x3FAE`/`0x3FB4`) and by radio `0x58AC`.
* At 0 it clears `[0xB2]`, which ends the live stream.
* The app's 6 s keep-alive guard fits this.

## 5. Power, sleep and wake

### 5.1 Main 100 ms block `0x540..0x75A` (H)

* **UI heartbeat.** Input `0xE` is queued when the UI state is not 0.
* **Battery poll.** `[0x10A]` counts only while no key is down (`[0x99]` = `[0x9B]` = 0). At 300
  (30 s) it runs `0x135EE` (gauge read), then `0x4A38`. After wake it is set to `0x118` (280), so
  the first poll comes about 2 s after wake (M: assumes no key is held).
* **RTC read.** `0x7CDC` runs every 100 ms while `[0xBA]` = 0 and the command state is not 1 or 2.
* **Hold timer `[0x6E]`.** It counts in 100 ms units and is loaded with `0x1E` (3 s) by `0x2CD8`
  (`0x2DD6..0x2F38`). On expiry, the action depends on the held code `[0x46]`:

  | Code | Action |
  |---|---|
  | `0xD2` | reset blink `0xDE12`; clears `[0xE0]`, `[0x17C]`, `[0x163]` |
  | `0xEF` | white flash `0xE04A(7)`, toggles `[0x40]`, sets OS mode `[0x4C]` = `[0x40]` (Win/Mac). Queues draw 7/6 on the home screen, then saves |
  | `0xEA`/`0xEB`/`0xEC` (BT) and `0xF6` (2.4G) | while `[0xF5]` > 0: decrement it, `[0x6E]` = 5 (repeat every 0.5 s), `[0xFD]` = `0x51`, `[0xE9]` = 1 (send a link command) |
  | `0xDF` | UI state `0xD` (factory test), timer `0x2EE` |

* In `0x2CD8`, `0xD2` and `0xDF` load `[0x6E]` only while key-down `[0x49]` != 0, and clear it
  otherwise (H).

### 5.2 Wireless loop `0x194`, per 100 ms (H)

* **`[0xEF]` countdown.** At 0 it sends vendor report `05 A6 FF 01` (`[0x5D]` = 1, `[0x80+1..3]`).
* **The idle countdown `[0x100]` decrements only when all of these hold:**
  * the countdown is not 0,
  * `[0xE0]` = 0 (pairing/connecting flag; not the charge flag),
  * the preset `[0xEE]` is not 0,
  * no key is down (`[0x99]` = `[0x9B]` = 0).

  **Correction to MAP:** this loop does not test Fn `[0x48]` or `[0x141]`. Those tests are in
  `0x804`, which has no live caller.
* **Pre-sleep notices.**
  * At 5 in BT mode: `[0xE9]` = 1, `[0xFD]` = `0x55`.
  * At 2 in 2.4G with the link up: `05 A6 FE 02`.
* **Sleep** starts at 0, or at once if `[0x10E]` != 0. `[0x10E]` has no static writer (5.3).
* **Sleep sequence:**
  1. SysTick off; `0x98C(0x13)`.
  2. `0x13764`, `0x13782` (PWM pins to GPIO, LEDs off), `0x60C0`, `0x386C`, `0x39B0`.
  3. WDT off; `0xB45C`, `0x6BF4`, `0x7C66`, `0xDBA` (arm the wake pins).
  4. USB_CFG &= ~`0x48000000`; `0x7F78(10)`; `0x1096` (switch to ILRC).
  5. AHB prescaler 2; PMU_CTRL = 2 (deep sleep); WFI.
* **Wake:**
  1. PMU 0; `0xEEC`, `0x8E54`, `0x1368E` (timers), `0x393C`, `0x6F58` (SysTick), `0x7C90`, `0x4380`.
  2. `[0x10A]` = `0x118`.
  3. In 2.4G with the link up, queue `A6 FF 01`.

### 5.3 `[0x10E]` (M)

* It is read at `0x22E` (sleep now) and `0x874` (dead `0x804`).
* `xref.py` reports writes at `0x2D4E`..`0x2D62`. Reading the code shows these are false hits:
  on that path `r6` = `0x20000040`, so the stores go to `[0x6E]`, the hold timer. The path that
  loads `r6` = `0x200000E0` branches elsewhere.
* So `[0x10E]` is only zero-initialised, and the "sleep at once" branch is dead (M).
* To settle it: emulate a full session with a write watch on `0x2000010E`.

### 5.4 USB (wired) loop `0x2E4` (H)

* `[0x108]` is decremented every 100 ms.
* It suspends when (suspend flag bit 1 or `[0xAC]`) and `[0x108]` = 0.
* The suspend sequence: `0x7FA4(100)` (about 83-100 ms), the shutdown chain as in 5.2, then
  `0x10C2`, then re-init, `0x42CE`, and the pending reports.

### 5.5 USB suspend `0x10C2` (H code, M times)

1. Clear flag bit 1. Abort if the NDT noise flag `[0x26]` = 1.
2. If `[0xAC]` is set, poll up to 620,000 loops (about 140 ms) while INSTS bit 30 stays set,
   feeding the WDT.
3. USB_CFG off; `0xDBA`; delay; `0x1096`. Then PMU_CTRL = 4 (sleep, not deep sleep); WFI.
4. On wake: `[0xAC]` = 1, `0xEEC`, `[0x108]` = 100 (10 s before it may suspend again).
5. If flags bit 7 (remote wake allowed) and bit 18 (key wake) are set, and the device is
   configured, it signals remote wakeup with `0x1078`.

**GPIO wake ISRs `0xD24`/`0xD46`/`0xD68` (H).** They clear the port interrupt (P0 mask `0xC0400`,
P1 mask `0x8C006`, P3 bit 19), set flag bit 18 and clear-pending/disable the NVIC line. The P0 and
P1 masks are exactly the `0xDBA` wake pins.

### 5.6 Delays (H loops, M µs)

The times are for 48 MHz with 0 wait states.

| Function | Loop | Time |
|---|---|---|
| `0x7F78(n)` | n x (`0x50` >> AHBPRE) loops of 5 cycles | about 8.3 us per n |
| `0x7FA4(n)`, `0x7F8A`, `0x7F5E` | n x (WDT feed + 100 x `0x7F78` or `0x7F4C`) | about 0.83 ms per n (about 1 ms with wait states) |
| `0x7FBE` | 13 x 6 cycles | about 1.6 us |
| `0x7FCA` | | about 0.4 us |
| `0x7FD6(8)` | 3 x `0x7FBE` | about 5.6 us |

### 5.7 Battery and charger (not advanced)

`0x135EE` timing is above (30 s, idle only). The charger pin meaning (`0x2018`, P1.16/P1.17)
still needs the board, as `FIRMWARE_COMPLETENESS` section 3 says.

## 6. Key scan and the Key Response Time discrepancy

### 6.1 Scan ISR `0x611C` gating (H)

* A column is scanned only if `[0x42]` = 0 **and** `[0x145]` (S[1], effect id) != 0.
* During the boot reveal (effect id 0) no keys are scanned. That covers the first ~2.5 s after
  reset (emulated: main loop reached at ~506 ms, reveal ends `[0xE8]` = 1 at ~2.52 s).
* The column counter `[0x17E]` is separate from the slice counter `[0x17D]` (which wraps at `0x15`).

### 6.2 Debounce `0x3704` (H)

* On a raw change the counter is set to 1, then incremented in the same pass.
* The key is accepted when the counter reaches T, which is T − 2 further stable passes.
  Acceptance calls `0x36B2`.
* T depends on the debounce preset:

  | Preset | 1 | 0, 2, others | 3 | 4 | 5 |
  |---|---|---|---|---|---|
  | T | 2 | 3 | 7 | 10 | 14 |

### 6.3 Measured in emulation (M: cycle model, no real wait-state data)

These are `timing.py` runs, booted 2.7 s, key (col 3, row 2), 10 trials per preset.

| Quantity | ws=0 | ws=1 |
|---|---|---|
| ISR cycles, no scan | about 593-640 | about 819 |
| ISR cycles, with scan | about 1050-1150 (max 1311) | about 1200-1550 (max 1924) |
| Slice period, min/median/max | 139.6 / 150.0 / 155.9 us | 144.2 / 152.5 / 167.2 us |
| Scan pass (15 columns) | 2.18 / 2.46 / 2.59 ms | 2.43 / 2.47 / 2.58 ms |
| Main-loop pass, median | about 308 us | about 377 us |

Press to accept (call of `0x36B2`), ws=0:

| Preset | Range | Mean | Driver text |
|---|---|---|---|
| 1 | 2.0-4.0 ms | 3.1 ms | 2-3 ms |
| 2 (default) | 4.5-6.4 ms | 5.6 ms (ws=1: 4.5-6.9, 5.8) | 5-6 ms |
| 3 | 14.6-16.2 ms | 15.2 ms | 8-9 ms |
| 4 | 20.6-22.9 ms | 22.2 ms | 13-14 ms |
| 5 | 30.0-32.3 ms | 31.3 ms | 17-18 ms |

Then add up to 1 ms of USB polling.

**Verdict (H for the debounce counts, M for the absolute ms).**

* Levels 1 and 2 match the driver text.
* Levels 3-5 are about 1.7x longer than the text claims. The scan pass is fixed by the 128 us
  slice timer, so wait states cannot close the gap.
* The driver strings are shared with other products, so they likely describe a different scan.
* To settle the ms values: a scope on a column pin plus a switch, or a USB timing capture.

## 7. C runtime and the PRNG (was M/unnamed, now H)

| Address | What |
|---|---|
| `0xC0` | `__main` |
| `0xC8` | `__scatterload` (region table `0xFC`, entries `0x19DF8..0x19E18`) |
| `0x104` | zero-init |
| `0x14278` | decompress |
| `0x12C` → `0x1422E` | `__rt_entry`: libspace `0x8F78` → `0x20002734`, stack setup, zero 64 B |
| `0x120` | `__rt_lib_init`: calls `0x6FE4` = `srand(1)` |
| `0x778` | `main` |
| `0x8F68` → `0x13E` → `0x128` | exit; empty shutdown |
| `0x1426C` | `_sys_exit` (semihosting `bkpt 0xAB`, `0x18`, `0x20026`); never reached |
| `0x13F6C` | `__user_initial_stackheap`: heap `0x20002798..0x20002998` (512 B), stack top `0x20002D98` (1 KB) |
| `0x6FB8` | `srand` (the doc's "`0x6FBA`"): 55-word additive table at `0x200026CC`, pointers at `0x2000272C`, constants `0x66D619E1` / `0x10DCD` |
| `0x15C` | `rand` |
| `0x6FF4..0x6FFA` | four `bx lr` stubs |

**Random colour `0xBB06` (H).** This is the only caller of `rand`. It works like this:

1. A counter `[0x166]` goes up by 1 and wraps at 100.
2. It calls `srand(SysTick CVR & 0xFF)`, so it reseeds from the timer on every call.
3. `idx = (rand() + counter) & 0x7F`. If `idx` > 106 (count byte at `0x1511F`), it subtracts 106.
4. It loads R, G, B from the table `0x14FE1 + 3*idx` into `0x20001B0E`/`0x20001B8C`/`0x20001C0A`.

So colours are not uniform: indices 1..21 are twice as likely.

**Bug (H).** `idx` = 106 passes the `bls` test and reads past the 106-entry table. That gives
`(0x6A, map[0], map[1])` from the LED map at `0x15120`.

It is used by every effect when the colour is 8, or `0xFF` with rainbow set (FIRMWARE_LED_EXACT).

## 8. Orphans confirmed (H; `funcs.py --callers` found no caller)

* `0xD8C`: wake GPIO init variant.
* `0x138A4`.
* `0xDFC6`: page `0x8000+0x30` saver.
* `0x11CC`, `0x120A`.
* `0x804`: the old wireless loop.
* `0x626E`: already known.

`0xD0A` is live. It is called from `0x42A`, `0x2CD8` and `0x10794`, adjusts USB_CFG and calls
`0x1286`.

## 9. Still open, and what would settle each item

| Item | Status | What would settle it |
|---|---|---|
| Menu "Volume" item `0x11D2E` and the remaining UI states | **not reached this round** | Trace with `m2/ui_emu.py` from state 1 with the menu inputs |
| Radio `0x5644` per-command error paths | not redone; the earlier docs stand | Read each case of the switch for its NACK path |
| `0x9400` validity word at `0x23C` / slot 143 | open | Find the reader of `0x9400+0x23C` with `xref.py 0x963C` and read the loader |
| `[0x10E]` writer | M: none found | Emulator write watch over a long session |
| Charger pins, non-row wake pins | need the board | PCB trace |
| Absolute slice and latency ms | M | Scope |
| Bits 0/4/7 of `[0xB1]` (settings bytes 0, 1, 4) | H: no reader in this build | none needed |
| 7F/8x and other driver decoding | blocked on uploads | Re-upload the updater, `DeviceDriver.exe`, `mui.dll`, the language file and the device XML |

## 10. Suggested updates to `FIRMWARE_COMPLETENESS.md`

| Row or item | Change |
|---|---|
| 2.1 "35 unnamed functions": USB stubs `0xE4A..0xE88`, `0x1B02..0x1CBE`, `0x11CC`, `0x120A`, `0x14C4` | All named: NAK/ACK clear stubs, HID class requests (3.4), helpers (3.5). `0x11CC`/`0x120A` are orphans |
| 2.1 `0x6FBA` "PRNG seed (M)" | `0x6FB8` = C library `srand`, `0x15C` = `rand`; one user, `0xBB06` random colour (H). Add the index bug |
| 2.1 `0x7FBE` | Keep H; add the delay table from 5.6 |
| 2.2 USB device stack: 74% / M | 100% named, H for code (section 3). Note that the feature channel also answers on IF0 |
| 2.2 Settings page `0x9000`: M-H | H. Add: Alt locks not restored at boot, sleep preset reloaded every 1 s, bytes 0/1/4-bit7 unused |
| 2.2 Reset, clocks, power, sleep/wake | Add the sleep and wake sequences (5.2, 5.5) and the idle table (1.3). `0x804` is dead; `[0x10E]` is probably dead (M) |
| 2.2 HID command engine | Add the count limits, state table and 2 s timeout (section 4) |
| 2.3 add `0x00C0..0x0193` | C runtime (section 7), H |
| 3, "Key Response Time" | Replace the estimate with the emulated numbers (6.3). Levels 1-2 match, 3-5 do not (H counts, M ms) |
| 3, "Exact slice and ISR cycle time" | Narrowed: 140-167 us per slice, ISR 600-1900 cycles across ws 0-1 (M). A scope is still needed for the exact value |
| 3, "Unnamed USB stubs" | Remove: done |
| MAP / NOTES "live window 0x32 = 100 ms" | Correct to 5.0 s (H) |
| MAP wireless idle "checks Fn / `[0x141]`" | Correct: only `0x804` (dead) checks those |
| MAP_2 USB standard request names | Replace with table 3.3 |
| Byte 0x8000 `0x11..0x13`, orphan `0xDFC6` | Add (section 2) |
