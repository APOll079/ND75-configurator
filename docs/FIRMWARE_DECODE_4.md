# Firmware decode, round 4

Image: the keyboard MCU image (SN32F299/F290, Cortex-M0, 256 KB). Word sum 0x25FD, SHA-1 3d1ad2ae...
Round 4 is analysis only. Nothing was sent to hardware, and the firmware was only emulated (Unicorn 2.1.4, Capstone 5.0.7), never run on a device.

Confidence tags:
- **H**: seen in emulation with real key-matrix or real UART input and also confirmed by reading the code.
- **M-H**: confirmed by reading the code only, or emulated with a simplified peripheral model.
- **M**: likely, but rests on one assumption.
- **L**: a guess.

Each uncertain item says what would settle it.

## 0. Tools added

- `tools/fw/session.py` is a long-session harness on top of `emu.Emu`.
  - **Main loop and interrupts.**
    - Main runs in slices of 4800 instructions. Each slice counts as 150 us.
    - The timer ISR 0x611C runs after every slice.
    - SysTick 0x6F68 is delivered every 500 us, but only while SysTick CTRL&3 == 3. A CTRL read returns 0x10000|(stored&7).
    - IRQ19 is delivered only while NVIC ISER bit 19 is set.
  - **Peripheral models.**
    - The key matrix comes from the ROWS model in `timing.py`.
    - Flash (FMC at 0x40062000) is modelled and every erase or program is logged.
    - Radio UART TX is captured at 0x13BDE, with an optional automatic `61 0D 0A` ACK. RX frames are injected into RXBUF 0x200025EC / RXCNT 0x2000025B / RXRDY 0x2000025E.
  - **Instrumentation.**
    - Memory write watches and PC marks.
    - LED PWM sampling from the R/G/B buffers at 0x2000179C / 0x200018C2 / 0x200019E8.
    - Snapshot and restore.
    - `power_cycle()`, which keeps the flash contents and boots fresh.
- `tools/fw/decode4.py` reproduces every emulated result in this file.
  - Usage: `python3 -I decode4.py FW.bin [reset|locks|keys|radio|stuck|leds|volume|watch|all]`.
  - It needs the image only. It writes nothing except to stdout.

## 1. Menu item 7, Volume (UI state 10, handler 0x11D2E). H

- **UI state mapping.** The UI state jump table is at 0x107DE (target = 0x107E0 + 2*state).
  - State 10 is 0x11D2E (volume), 11 is 0x11E24 (language), 12 is 0x11E98 (user pictures) and 13 is 0x11F04 (factory test).
  - State 7 has no use.
  - States 0x0E and above have no handler in the table, so key input in those states is ignored by the UI. See section 9.
- **Emulation with real keys.**
  - Pressing Fn+= seven times and then Fn+Enter enters state 10 with cursor 7.
  - **Holding Fn+=:**
    - Over USB it puts `03 E9 00` (Volume Up) in the consumer buffer 0x20000074, with pending flag [0x5A]=1.
    - Over 2.4G it sends `a3 e9 00 8c` once at press and `a3 00 00 a3` at release. So it is a held Volume Up, not a repeated tap.
  - Fn+- sends 0xEA (Volume Down) in the same way.
  - While the key is held, draw events 0x5F and 0x5D alternate every 100 ms. This is the speaker icon animation.
  - Fn+Enter goes back to the menu (state 2, cursor 7).

## 2. MCU-side meaning of A6 xx and 5B 2x. H unless marked

| Code | Direction | Meaning on the MCU |
|---|---|---|
| A6 00 A6 | MCU to radio | Sent when R[0xB] is set, meaning a report is pending while link-down R[7] is set. No retry, then a 3 ms delay. |
| A6 51 | MCU to radio | Sent 2.96 s into a held Fn+W (the BT pairing hold). It is repeated 0.5 s later because [0xF5]=2. Holder writes are at 0x6F6/0x712. The same value is armed at 0x118F8, the Fn+Enter timer in UI state 8. |
| A6 52 | MCU to radio | Built only by 0x4AF4. Its only caller is 0xE50A (second-light effect id 7). Id 7 is set only by 0xEEF8, which has no callers and no pointers anywhere in the image. **Dead code.** |
| A6 53 | MCU to radio | Built by 0x4AE6, which has no callers. **Dead code.** |
| A6 55 | MCU to radio | Sent in BT mode when the idle countdown reaches 5. Emulated: it arrives about 9.4 s into idle with the link down, and sleep and wake follow. |
| 5B 21 | radio to MCU | Sets word R[0x1E]=600 (at 0xFA). Its only reader is the dead 0x804. Calls 0x440E, which sets blink counter [0x154]=0, R[6] ([0xE2])=1 and [0xF8]=200. [0xE2] toggles flag bit 6 of S+0x30 every 400 ms through [0x10F]. The LED composer (0xB1C0..0xB346) tests only bits 1, 3, 4, 5 and 7. **So there is no visible effect** (emulated: no LED change). |
| 5B 22 | radio to MCU | Sets the idle countdown [0x100]=100, which means sleep in 10 s. |
| 5B 23 | radio to MCU | Clears R[0x1E], R[6] and R[8]. R[8] ([0xE4]) is the TX-suspend gate read at 0x4458. Nothing sets it, so that gate is dead. |
| 5B 31 | radio to MCU | Sets [0xE0]=1 and [0xE1]=0, giving the fast pairing blink (section 6). Enters UI state 8 (the pairing screen). |
| 5B 32 | radio to MCU | Link up. Clears [0xE0] at 0x4934. |
| 5B 33 | radio to MCU | Link down. The host LED state goes to 0. |

What the radio module means by these codes on its side is still not known. That needs the module firmware or a bus capture.

## 3. Factory reset. H

**Trigger.** Fn+Esc gives Fn-function code 0xD2, in both the Win and the Mac Fn tables.
- On press, if [0x20000009] != 0 the reset is instant (0x1DC0 then 0xB086). No write to [0x09] was found statically, and none happened in any emulated session, so the instant path is dead (M-H).
- Otherwise a hold timer starts ([0x6E]=30, in 100 ms units). After about 2.95 s of hold, 0xDE12 starts the white confirmation blink.

**Emulated timing** (`decode4.py reset`):
- Released at 2.5 s: no blink and no reset.
- Held 3.2 s or 6.4 s:
  - The blink starts at +2952 ms.
  - 0xB6FC is called 10 times, 300 ms apart.
  - 0x1DC0 runs at +5952 ms.
  - Releasing the keys once the blink has started does not cancel it.
  - So the whole reset takes about 6 s from the press. FIRMWARE_NOTES says about 1.5 s, which is wrong.
- The sequence after the blink is 0x1DC0, then 0x7AA4 (sets GPIO bit 16), then 0xB6A2, 0xB086 (the settings reload), 0xE3D6 and 0xF054.

**What 0x1DC0 does to flash** (emulated page diff from a non-default starting state):

| Page | Result |
|---|---|
| 0x8000 (main settings) | Copied from ROM 0x7000. Then [0xA]/[0xB] (link mode and BT slot) are written back from RAM by 0xB6A2. Byte 0x12 ends as 00 instead of the ROM's 08, because bytes 0x11..0x13 are taken from RAM 0x20001799... |
| 0x8400 | Copied from ROM 0x7400. |
| 0x9000 (settings page) | Zeroed except [6]=2 (sleep) and [8]=2 (debounce). Bytes 0x3E/0x3F (AA 55 in the image) become 00. No reader of 0x903C..0x903F was found. |
| 0x9400 (base keymap) | All zero, so every key reads the ROM default. |
| 0xAC00 (Fn keymap) | All zero. |
| 0x9800 (lighting), 0x9C00 (per-key colours), 0xA000 (macros) | **Untouched. They survive a factory reset.** |

**The link mode and BT slot are kept.**
- Test: before the reset link=2 and slot=2. After the reset, and again after a power cycle, both are still 2.
- 0xB6FC saves [0xDE]/[0xDF] before 0x1DC0 and restores them afterwards.
- This settles the disagreement between FIRMWARE_NOTES and FIRMWARE_UI_WIRELESS: the link is kept.

**RAM after the reset:**
- Win lock 0, Fn latch 0, sleep 2, debounce 2.
- The lighting state S[0..2] becomes 08 0B 0A.
- The Alt locks [0xB1] stay at E0 in RAM until the next power cycle. They are not cleared by the reset itself.

**Other callers of 0x1DC0:**
- 0xDA5E, the boot path taken when 0x8000[0] != 0xA5 (first boot or a corrupted page).
- 0x2D44, the instant path above (dead).
- 0xE50A (dead).

**Radio-side resets** (for documentation only; never send these):
- Radio 0x0F calls 0xDE12, the same blink plus reset. Emulated: pages 0x8000, 0x8400, 0x9000, 0x9400 and 0xAC00 are erased at +3 s.
- Radio 0x1F calls 0x1EF4, which zeroes only 0x9400 and 0xAC00 (keymaps).

## 4. Validity word at page+0x23C and the per-key paths. H

- The slot table 0x1462C maps the matrix (index col*8+row) to slots 0..121 (0x79). Empty matrix positions map to slot 0. Slot 143 (0x8F) is never produced.
  - The validity word 0x55AA0000 sits at page+0x23C = 4*143, i.e. 0x963C in the base page and 0xAE3C in the Fn page. It can never be overwritten by a real key.
- **Read path.** KeymapLookup 0x24DE reads page+4*slot when that page's validity word matches. Otherwise it returns 1, meaning "use the ROM default" from 0x146D4. The base and Fn pages are checked independently.
- **Write path.** Radio 03 (base) and 0D (Fn) call FlashPatch at offset p[1]*4. The maximum is 0x3FC, which stays inside the 1 KB page. The validity word is then rewritten.
  - Emulated for slots 5, 143 and 255: each changes 4 bytes plus the validity word, and the reply is `91 03 <slot> 00 ...`.
  - A write to slot 143 is therefore overwritten by the validity word, and a write to a slot ≥122 has no effect on any key.

## 5. Writers of [0x10E], and related bytes. H

- A write watch over a mixed 10 s USB session and a 15 s BT session found no runtime writer of [0x2000010E]. The sessions covered keys, the menu, link events, sleep, a factory reset and a stuck upload. Only the C runtime zero-init at t=0 writes it.
  - So the "sleep now" branch that tests [0x10E] is dead.
- [0x10C] is set to 1000 by the RW data initialiser (scatter-load). It counts down once per 2 ms block at 0x4EE and expires at 2.0 s, sending the one-shot boot link announcement A6 11 / A6 30 / A6 31 at 2002 ms.
- [0xFA] (R[0x1E]) is written only by 5B 21 and 5B 23. [0xE4] is only ever cleared, by 5B 23.

## 6. Indicator LED patterns. H for the mechanism, M for exact milliseconds

The ms values below come from the emulator's 150 us-per-slice timebase. Real timings may differ by a few percent. Measuring one blink on hardware would settle the scale.

| Indicator | Trigger | LED | Pattern |
|---|---|---|---|
| Mode change | Fn+Q/W/E (BT1/2/3) or Fn+R (2.4G); sets [0xE1]=1 | the mode key: Q blue, W cyan 00FFFF, E purple A020F0, R green 00FF00 | Slow blink, 500 ms on / 500 ms off. It stops after at most 49 phases (24.5 s), when link up arrives, or when UI state 8 clears it at 0x11BBC (about 11 s, the Fail screen). |
| Pairing | 5B 31; [0xE0]=1 | the same mode key | Fast blink, 200 ms on / 200 ms off, until 5B 32. |
| Caps Lock | host LED report, [0x12EC] bit 1 | LED 0x3F | Steady white for as long as the bit is set. |
| Win lock | Fn+LGui | LED 0x6A (LWin) | Steady white. |
| Fn latch | settings byte 5 = 1, then a Fn tap toggles [0xD8] | LED 0x73 (Fn) | Red, blinking 360 ms on / 360 ms off while latched. A second tap stops it. |
| Fn held | Fn pressed (seen with Fn+LGui) | LED 0x73 | Red for one 360 ms phase. M |
| 5B 21 | | none | No visible change (section 2). |

- **There is no low-battery LED.** The battery level [0xEC] is read only by command F6 (0x3FC6) and by the UI (0x101C4, 0x10888).
  - The bucket thresholds at 0x4A38 are: >95 gives 5, >75 gives 4, >50 gives 3, >25 gives 2, >5 gives 1, otherwise 0. These drive the screen icon only.
- The "limit reached" flash (brightness or speed at its end stop) was not re-emulated in round 4. MAP's description stands: 7 half-cycles of 360 ms (M).

## 7. Persistence across a power cycle. H

| State | Persists? | How |
|---|---|---|
| Win lock set with Fn+LGui (code D1, writer pc 0x29C2) | **Yes** | Saved by 0xDEEE to 0x800E. 0xB086 restores [0x4F] from 0x800E at boot. While it is on, LGui alone gives an empty boot report. |
| Win lock set through the settings page (radio 07; the USB path 0x3C6C is the same code, M-H) | **No, unless another save follows** | Sets RAM [0x4F] but does not save page 0x8000 (0x800E stayed 00). It is lost at a power cycle. Any later 0xDEEE save makes it stick: in emulation Fn+F5 wrote 0x800E=01 and the lock then survived. |
| Fn latch, sleep timeout, debounce | Yes | Page 0x9000 bytes 5, 6 and 8. |
| Alt+Tab / Alt+F4 locks ([0xB1]) | **No, never** | Booting with 0x9000 bytes 2..4 = 1 still gives [0xB1]=00. The boot path does not restore them. |

**App implication:** after a Win-lock change through the configurator, the lock is lost on power-off unless a page-0x8000 save happens.

## 8. Key kinds and boot-report codes. H (emulated, USB and 2.4G)

**Kind 2 (keyboard), codes 0x78..0xFF.** These are not skipped. They go straight into the boot report slot (IF0's descriptor has logical max and usage max 0xFF) and into the radio A1 frame. The exceptions are:

| Code | Result |
|---|---|
| 0x92 | LAlt+Tab |
| 0x93 | LGui+E |
| 0x94 | LGui+Tab |
| 0x95 | LGui+Q |
| 0x96 | LAlt+Esc |
| 0x97 | LGui+E |
| 0x98 | sent raw |
| 0x99 | LCtrl+Up |
| 0x9A | LGui+Space |
| 0xA8 / 0xA9 / 0xAA | system bits 1 / 2 / 4 (A4 frame) |
| 0xAF | swallowed (this is the Fn code) |
| 0xB0..0xCF | consumer usages through table 0x14884 (A3 frame): B5 B6 B7 CD E0 E2 E3 E4 E5 E9 EA 152 153 154 155 18A 221 223..227 22A 192 194 183 202 203 207 218 6F 70 |
| 0xE0..0xE7 | modifiers |

**Fn-function codes in a user keymap.** Codes 0xD0..0xDF and 0xEA..0xF7 placed in a user keymap do **not** trigger their functions: no reset and no flash writes. They go out raw in the report.

**More than five keys.** Only the first five keys use the boot slots. From the sixth key on, the NKRO bitmap 0x20001381 is used, and only for codes below 0x78. Codes ≥0x78 there are dropped (BuildKeyboardReport 0x2176).

**Other kinds:**
- **Kind 1 (mouse).**
  - [1,1,mask] sets the buttons and sends an A8 frame.
  - [1,3,v] sets the wheel. Over USB the sender zeroes 0x8E..0x90 after sending (0x404..0x40A).
  - On radio the A8 release frame repeats the wheel value, so the wheel may scroll twice per press over 2.4G (M-H). A capture on a 2.4G host would settle it.
  - [1,2,x] does nothing.
- **Kind 3 (consumer).** Bytes are lo/hi of the usage, sent as an A3 frame.
- **Kind 4 (system).** The value goes into the system bits as is (e.g. 0x81), sent as an A4 frame.
- **Kind 5.** [5,2,id] sends vendor report `05 00 id 00` over USB, or `ab 00 id 00` over radio. [5,1] and [5,3] do nothing.
- **Kind 7 (tap sequence).** Bytes 1..3 are tapped in order, about 9 ms apart, as boot reports or A1 press/release frames. The sequence plays once per press however long the key is held. The consumer is KeyDiff 0x2440 through [0x62]/[0x66]. **This corrects MAP and NOTES, which say kind 7 does nothing.**
- **Kind 6 (macro)** was not emulated in round 4 (open).

## 9. Stuck LOADING state 0x0E. H

Test: radio 7F with total 10, then only chunks 0..3 (`decode4.py stuck`).

**While stuck:**
- UI stays in state 14 and IRQ19 stays disabled, so the LEDs are dark.
- **Keys still work.** In state 0x0E the 2 ms block calls a polled full-matrix scan 0x61E4 (from 0x48A). Key "a" gave boot report `00 00 04 ...` and frame `a1 00 00 04 ...`.
- The idle countdown keeps running. After 30 s it was still in state 14.

**Ways out** (emulated):

| Action | UI | IRQ19 / LEDs |
|---|---|---|
| 5B 31 (pairing) | state 8 | still off |
| Fn+R | state 8 | still off |
| Send the missing chunks 4..9 | state 12 (complete) | on |
| Send only the last chunk 9 | state 12 | on |
| New 7F plus a full upload | state 12 | on |
| Sleep and wake | still 14 | on (0x1368E / 0x6F58) |
| Fn+Esc factory reset | 0 | still off |
| Power cycle | normal | normal |

**App implication:** the cleanest recovery is to finish the upload or start a fresh complete one. A power cycle always works.

## 10. Radio command handler 0x5644: validation and replies. H

**Validation.** Only two checks are made: [0]==0x81, and the outer sum (bytes 0..32 against byte 33). On failure there is no reply. The inner sum byte [31] is not checked.

**Reply.** The reply is built **before** the handler runs:

    91, p[0], p[1], p[2], per-command fields..., zeros, [31] = sum, [33] = outer sum

It is not an echo (FIRMWARE_NOTES 9e is wrong). Every well-formed frame is answered, including unknown commands such as 0x33 and 0xFF.

| Cmd | Effect |
|---|---|
| 02 | Reply [3..] = the 0x8F80 block: `40 30 00 00 b5 36 a7 2b 03 01 ff ff`. |
| 20 | Reply [3] = [0xED] (battery or charge byte; FF in the emulator). |
| 03 / 0D | Key slot write (section 4). |
| 05 | FlashPatch 0x9800 with 16 bytes, then apply. If mode ≥0x14 and != 0x80, the apply is skipped, but the flash has already been written. Otherwise it sets S[0]=0xFF, mode, brightness etc., then calls 0xB118 and 0xDEEE (which saves page 0x8000). |
| 07 | FlashPatch 0x9000 with 28 bytes, then apply: [0xB1] bits, Win lock (when OS is 0), [0xB7], [0xEE], [0x51], then 0x4380. **No 0xDEEE**, which is why section 7 applies. |
| 0B | [0xB2]=1, [0xB4]=0x32 (5 s), then the bar display. |
| 0C | Clock set. Needs p[5] (data[2]) == 0x5A, otherwise only 0x4380 runs. It stores p[6..11] into 0x1C4 at [0,1,3,4,5,6], then does the RTC write 0x7ECA. If UI sub-state 0x1E4 == 0, it sets UI state 1 and calls DrawStatus. This settles DECODE_3's "+3 offset" question. |
| 09 / 10 / 12 / 14 | Each writes 7 words at base + chunk*28. A page is erased whenever a word lands on a 1 KB boundary. **There is no bound check on the chunk index.** |

**Hazard (H in emulation; whether the hardware write-protects the FMC is M):**
- 09 chunk 146, 12 chunk 36 and 14 chunk 182 each erase internal **code** page 0xB000. The emulated CPU then crashes (fetch from an erased page at 0xB36E).
- 10 chunk 36 erases 0x9800 (lighting).
- 09 chunk 109 erases 0xAC00 (the Fn keymap).
- The erase (0x137E0) and program (0x13814) helpers check only that the address is ≥0x8000. There is no upper bound.
- The desktop crate already limits these writes to 21 frames (keymap and per-key) and 109 frames (macros), so it stays inside its pages. Any future change must keep those limits.
- What would settle the hardware side: the SN32F290 manual's FMC protection bits, plus the option bytes in the image. This must not be tested on a device.

## 11. Coverage and confidence, updated honestly

Round 4 adds no newly named functions; COMPLETENESS already reports 96.6% of functions named. What changed is confidence: about 25 functions or code paths move to H from M or L. The main ones are:
- 0x11D2E, 0x1DC0, 0xB6FC, 0xB6A2, 0xDE12, 0x1EF4
- 0x440E, 0x43F8, 0x4AE6, 0x4AF4, 0xE50A, 0xEEF8
- 0x2440, 0x2176, 0x24DE
- 0x5644 per-command branches, 0x61E4, 0x4A38
- the kind 1/3/4/5/7 branches
- the A6/5B dispatch arms in 0x4448

As a rough estimate, the H share of code moves from 32.7% to about 35–36%, with M and L shrinking by the same amount. Function sizes for these paths total about 7 KB. I did not re-run the COMPLETENESS counter, so treat this as an estimate.

Newly identified as dead code:
- 0x4AE6, 0x4AF4 and the 0xE50A/0xEEF8 id-7 effect
- the [0x10E] sleep-now branch
- the [0xE4] TX-suspend gate
- the reader 0x804 of R[0x1E]
- the instant-reset path through [0x09]

## 12. Still open

- **Charger and battery pins.** Absolute battery voltage scaling is not known. What [0xED] means on real hardware is not known.
- **Absolute ms timings.** The emulator timebase is assumed. One scope measurement of a blink would settle the scale.
- **Radio module semantics.** What the module does with A6 00/51/55 and when it emits 5B 21/22/23 needs the module firmware or a UART capture.
- **External SPI flash contents and layout** beyond what the image addresses. Needs a flash dump.
- **Kind 6 (macro) playback** timing and the macro page format beyond round 3.
- **Hardware FMC write protection** for code pages (section 10).
- **Out-of-range chunks.** Whether the stock driver or dongle ever sends chunk indexes that are out of range for commands 09/10/12/14. Needs the driver exe or a USB capture.
- **Bytes 0x903C..0x903F (AA 55).** No reader was found. They might be a marker for the updater (L).
- **Radio wheel repeat** (section 8). M-H.

## 13. Suggested edits to other docs (not applied)

- **FIRMWARE_NOTES**
  - Fn+Esc is a 3 s hold, then a 3 s blink, then the reset, about 6 s in total, not about 1.5 s. The reset keeps the link mode, the BT slot, lighting, per-key colours and macros.
  - Kind 7 is a 3-key tap sequence, not a no-op.
  - Codes ≥0x78 are not skipped in the boot report (section 8 table).
  - The 9e radio reply is not an echo (section 10 format).
- **FIRMWARE_MAP:** change the kind 7 entry, and add the 0x92..0x9A shortcut table.
- **FIRMWARE_UI_WIRELESS**
  - The factory reset keeps the link mode and slot.
  - A6 52 and A6 53 are dead.
  - 5B 21 has no visible effect, and 5B 22 means sleep in 10 s.
- **FIRMWARE_DECODE_3**
  - 0xB0F2 lies inside 0xB086 (the settings reload), not in a separate function.
  - The Win lock is restored from 0x800E at boot.
  - The 0C "+3 offset" is resolved (section 10).
- **FIRMWARE_COMPLETENESS:** add the dead-code list from section 11 and the confidence changes.
- **README / tools list:** add `session.py` and `decode4.py`.
- **Desktop app**
  - After a Win-lock change through the settings page, trigger a page-0x8000 save, or warn the user that it will not survive a power-off.
  - Keep the 21/109 frame limits.
