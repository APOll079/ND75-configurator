# Firmware decode, round 5: radio-module contract, battery scaling, macro playback

Image: the keyboard MCU image V1.03 (SN32F290 family, Cortex-M0, 262,144 bytes, word sum 0x25FD,
SHA-1 3d1ad2ae...), taken from the updater exe at file offset 0x1BAA4C.
This round is analysis only. Nothing was sent to a keyboard, a dongle or any USB device. The image
was only read and emulated (Unicorn 2.1.4, Capstone 5.0.7). No exe was run.

Confidence tags (as in round 4):
- **H**: seen in emulation and confirmed by reading the code, or settled on hardware earlier.
- **M-H**: read in the code only, or emulated with a simplified peripheral model.
- **M**: likely, but rests on one assumption, which is named.
- **L**: a guess.

Times from the emulator are virtual: 150 us per scan slice and a 0.5 ms SysTick (see
`tools/fw/session.py`). The macro timings below come from the SysTick count, which is exact at
48 MHz. The radio wire times come from a model.

## 0. Tools added

| Script | What it does |
|---|---|
| `tools/fw/macro_emu.py FW [usb\|modes\|edge\|cross\|radio\|all]` | Encodes macros the way `macros.rs` does, writes them to page 0xA000 of a copy of the image, binds matrix keys to `[6, idx, mode, count]` and presses them. Prints every state change of the boot, mouse and consumer reports over USB, or every UART frame over 2.4G. The 2.4G model holds TX busy for the frame's wire time plus 1 ms and ACKs 300 us after the frame. |
| `tools/fw/battery_emu.py FW [scale\|init\|charger\|poll\|all]` | Replaces the two gauge register helpers (`0x8C00` read, `0x8C8C` write) with a register file, then calls the real gauge, percent and bucket routines. It also drives the charger pins and measures the poll. |
| `tools/fw/radio_contract.py FW [silent\|noevent\|retry\|down\|modekey\|all]` | Plays module behaviours (silent, ACK only, ACKs stop, link lost) against the real link code and prints what the MCU sends, plus sleep entries. |
| `tools/fw/blob_scan.py FILE...` | Looks for Cortex-M vector tables, 8051 vector patterns and radio-vendor strings in any file. |

All four need only the image (or the file to scan) and write only to stdout.

---

## 1. The radio module's side of the link

**No firmware for the radio module or the dongle exists in any file we have** (section 1.8).
What follows is everything the MCU code demands of the module. It is the module-side contract, seen
from the MCU. It says nothing about how the module implements it.

### 1.1 Physical layer (H unless marked)

- **UART2 at 0x40054000.**
  - The boot routine `0xA58` writes `0xF00` to `0x40042000 + 8`. By the manual (section 6.4.3), that
    address is **PFPA_UART**. Value 0xF00 sets URXD2 = 11b, which is **P1.6**, and UTXD2 = 11b, which is
    **P1.7**. So the module's TX line goes to MCU P1.6, and MCU P1.7 drives the module's RX. (H: code
    value plus the manual.)
  - `FIRMWARE_MAP_2.md` calls 0x40042000 "timer E". It is the PFPA pin-assignment block. Its other
    writes there (`[0]=0x3302`, `[4]=0x700`, `[0x10]=0xF5BF`, `[0x18]=1`, `[0x24]=0xAA`) are pin
    assignments for the timers and SPI.
- **Line settings.** 48 MHz / (16 x 26) = 115,385 baud, 8N1, FIFO on (round 3).
- **Frame boundaries.** A frame ends when the line has been idle for 2 SysTicks, which is 0.5 to 1.0 ms
  (`0x13BBA`).
  - **The module must not pause for 0.5 ms or more inside a frame.**
  - It must leave at least 1 ms between frames.
- **RX buffer.** The buffer is 34 bytes at `0x200025EC`. The TX buffer starts right after it, at
  `0x2000260E`.
  - **The RX ISR `0x13ACC` has no bound check.** It stores at `RXBUF[count++]` with an 8-bit count.
  - A burst of more than 34 bytes without a gap therefore overwrites the TX frame buffer and then RAM
    up to `0x200026EB`, which includes the RTC buffer at `0x20002630`.
  - Bytes that arrive while a frame is still waiting to be parsed are appended to it. The longer frame
    then has an invalid length and is dropped.
- **Accepted lengths.** These are 3, 6, 9, 12 and 34 bytes. Any other length is discarded silently
  (`0x49D8`).
- **No module control lines found (M).**
  - No GPIO was found that resets, enables or powers the module.
  - The sleep chain (`0x234..0x29E`) talks to the module only through the notices in 1.3.
  - UART2 RX (P1.6) is not one of the deep-sleep wake pins. The P1 wake mask is `0x8C006`: bits 1, 2,
    14, 15 and 19. So the module cannot wake a sleeping keyboard by sending bytes.
  - Whether one of the three non-row wake pins (P0.10, P1.1, P1.2) is wired to the module is not
    known. That needs the board.

### 1.2 Framing rules the module must follow (H, parser `0x4818`, emulated in round 3 and here)

- **Triples.** A triple is `T C S` with `S = (T + C) & 0xFF` and T in 0x5A, 0x5B or 0x5C.
  - A wrong sum is dropped, with no ACK.
  - A right sum is ACKed by the MCU with `61 0D 0A`, before any other pending frame (scheduler
    priority 2).
- **ACK.** The ACK is `61 0D 0A`, the same in both directions.
- **Any received frame clears link-down `R[7]`.** This includes a bad or unknown frame, because the
  flag is cleared at `0x4824`, before any check.
- **Bursts of 6, 9 or 12 bytes.** These are handled one triple per pass:
  - ACKs count in any position;
  - other triples take effect only if they are the last triple of the burst.
- **Config frames.** These are `81` + 32 bytes + outer sum, 34 bytes in total, and are accepted
  **only in 2.4G mode**. In BT and USB mode they are dropped. The reply is a `91` frame of the same
  shape. The inner layout is in `FIRMWARE_RADIO_IMAGE.md` and round 4, section 10.

### 1.3 What the module receives (MCU to module) and what it is expected to do

The "Expected module action" column is inference (M or L), except where the driver or hardware
shows it. The MCU never checks that any of these actions happen.

| Frame | When the MCU sends it (H) | Expected module action |
|---|---|---|
| `A1` + 8 + sum | Boot keyboard report changed (not in USB mode) | Forward to the host as the 8-byte boot report (M) |
| `A2` + 14 + sum | NKRO bitmap changed (6th and later keys). Only 14 of 15 bytes are sent, so usages 0x70..0x77 are lost | Forward as the NKRO report (M) |
| `A3 lo hi s` | Consumer usage | Forward as a consumer report (M) |
| `A4 x s` | System control (power, sleep, wake) | Forward (M) |
| `A5 v s` | Probably dead: no writer of its flag was found (L, round 3) | none |
| `A6 c s` | Link commands, see below | Change radio mode (M) |
| `A6 00 A6` | A report is pending while link-down `R[7]` is set (after `5B 33`). It is not saved, not retried, and is followed by a 3 ms busy wait. It is raised again for every new report until any module frame arrives | "Reconnect / wake" (M) |
| `A7 p s` | Battery percent. Sent at about 2.5 s after boot and after every idle gauge poll (30 s, section 2.3) | Keep it for the host's battery query (H: the dongle answers driver command `20` with the percent; the owner's dongle replied `64`) |
| `A8` + 5 + sum | Mouse: buttons, x, y, wheel, pan. **x, y and wheel are not cleared after sending** (USB clears them, `0x404..0x40A`; the radio sender `0x4664..0x4694` does not) | Forward (M). The host sees a repeated wheel or motion value in every later mouse frame (section 3.6) |
| `A9 04 'N' 'D' '7' '5' s` | Once, about 20 ms after the boot announce | Device name for BT (M) |
| `AB a b c s` | Vendor report ID 5: `A6 FF 01` (2.4G, about 1.5 s after link up, and on wake), `A6 FE 02` (2.4G, about 0.2 s before sleep) | **Forward as HID report 5 `[a b c]` on the dongle**. H: seen on the owner's dongle, interface 2, as `05 a6 ff 01` and `05 a6 fe 02`. The driver uses it as online / offline. |
| `91` + 32 + sum | Reply to a config frame | Strip `91` and the outer sum, and give the 32 bytes to the host (H: the driver's 32-byte replies on dongle interface 3 match the MCU's reply layout byte for byte) |
| `61 0D 0A` | After every valid module triple | none |

`A6` link-command codes (H for the codes, M for the meaning):

| Code | Meaning |
|---|---|
| `11` | USB |
| `30` | 2.4G |
| `31..35` | BT slot 1..5 |
| `51` | Pair (a mode key held for 3 s, or the Fn+Enter hold in the connection chooser) |
| `55` | BT, about to sleep. Sent when the idle countdown reaches 5, which is 0.5 s before sleep |
| `00` | Reconnect while link down |
| `52`, `53` | Dead code (round 4) |

### 1.4 Timing rules (H, emulated with `radio_contract.py`)

- **ACK deadline.** The MCU saves every data frame (A1..AB and 91) and expects `61 0D 0A` (or
  `5B 42 9D`) within 6 ms.
  - Without one, it resends the frame at about 6 ms intervals, at most 2 times. That is 3 sends in
    total.
  - It then **drops the frame silently**. The link is not marked down, no error is counted, and no
    screen changes.
  - Emulated with ACKs stopped: `a1 .. 04 ..` at +6.8, +12.2 and +18.1 ms, then nothing. The release
    went the same way at +86, +92 and +98 ms.
- **Sending rate.**
  - One frame per scheduler pass, and only when TX is ready.
  - Real TX ready returns 2 SysTicks after the last byte has left (TEMT ISR, then `0x4B38`). A 10-byte
    A1 frame therefore takes about 0.9 ms on the wire plus 0.5 to 1 ms of gap.
  - The report state is sampled when TX is ready. Changes faster than about 2 ms merge (section 3.6).
- **Boot sequence to the module (emulated, 2.4G mode, nothing connected).**

  | Time after reset | Frame |
  |---|---|
  | 2002 ms | `a6 30 d6`, the mode announce from the `[0x10C]` 2 s timer. `A6 11` in USB mode and `A6 31..` in BT mode. |
  | 2022 ms | `a9 04 4e 44 37 35 ab` ("ND75") |
  | 2505 ms | `a7 ff a6`, the battery percent. 0xFF here because the emulator has no gauge, see 2.4 |

- **Silent module.** With no ACKs, each of these frames goes out 3 times. A key tap at +4.0 s also
  goes out 3 times, and its release too. **The keyboard enters deep sleep at 14.0 s**, which is 10 s
  after the last key. The reason: `0x4380` loads the idle word `R[0x24]` with 100 (10 s) whenever
  "link established" `R[0xF]` is 0.
  - With ACKs but no `5B 32`, the result is the same: one copy of each frame, then sleep at 14.0 s.
  - **So a module that never reports link-up gets the keyboard to sleep 10 s after every activity,
    whatever the sleep setting.**
- **Link lost, then link up.** After `5B 33`, a key press sends `A6 00 A6`. The emulator's module ACKs
  that frame. The ACK clears link-down, so the pending A1 is sent next. Whether a real module ACKs
  `A6 00` is not known.
- **Mode key Fn+R from USB (module only ACKs).** One `a6 30 d6` at +65 ms and the Linking screen (UI
  state 8). No sleep followed within 12 s. The fail screen comes at 9 s (`FIRMWARE_UI_WIRELESS.md` 1.1).

### 1.5 The module-side contract as a state machine

Each state below is the state the MCU believes the link is in. Each transition names the module
message that causes it. Built from the parser (`0x4818`), the scheduler (`0x4448`), the idle reload
(`0x4380`), the UI (state 8) and the wireless loop (`0x194`). The transitions are H; the names are M.

```
             (boot, link byte 0x800A = 2 or 1)
                         |
                         v  at +2.0 s MCU sends A6 <mode>, A9 name; +2.5 s A7 pct
   +--------------------------------------+
   | WAIT_LINK   R[0xF]=0, idle = 10 s      |<--------------------------------+
   | keys go out as A1.. (3 tries, no ACK   |                                 |
   | needed for anything to "work")         |                                 |
   +--------------------------------------+                                 |
     | 5B 32  or  5A xx (any xx)            | 5B 31                            |
     v                                      v                                  |
   +-------------------------------+   +--------------------------------+     |
   | LINKED  R[0xF]=1, R[7]=0        |   | PAIRING  R[4]=1, R[0xF]=0       |     |
   | idle = sleep setting (1/5/30m) |   | Pairing screen, fast blink,    |     |
   | 2.4G: AB A6 FF 01 after 1.5 s  |<--| 60 s timeout (screen only)     |     |
   | 5A xx -> host LEDs (xx<8)      |5B32+--------------------------------+     |
   +-------------------------------+                                          |
     | 5B 33 (not in USB)                                                      |
     v                                                                         |
   +-------------------------------+   any module frame (ACK, 5B 42 9D,       |
   | LINK_LOST R[7]=1, host LEDs 0  |   5B 43 9E, garbage) clears R[7]           |
   | each new report -> A6 00 A6     |----------------------------------------->+
   | idle = 10 s                     |   (to WAIT_LINK; 5B 32 goes to LINKED)
   +-------------------------------+
   Any state: 5B 22 -> sleep in 10 s; idle reaches 5 (BT) -> A6 55; reaches 2 (2.4G, linked)
   -> AB A6 FE 02; reaches 0 -> deep sleep, the module is not told anything more;
   wake (key) -> 2.4G and linked: AB A6 FF 01. Mode key -> A6 30/31..33 (+ Linking screen,
   fail at 9 s if no 5B 32 and link flag). Mode key held 3 s -> A6 51 (x[0xF5]=2, 0.5 s apart).
```

Messages the module may send in any state, and their effect:

| Module frame | Effect | Conf. |
|---|---|---|
| `61 0D 0A` | Cancels the pending retry, clears link-down and the A6-00 request | H |
| `5B 42 9D` (3-byte frame only) | Like an ACK: cancels the retry, clears link-down. The MCU ACKs it | H |
| `5B 43 9E` | Dropped with no ACK. Only clears link-down | H |
| `5A xx` | BT or 2.4G only. Host LED byte = xx if xx < 8 (bit 0 Num, 1 Caps, 2 Scroll). Always sets "link established". In 2.4G, the first one arms the `AB A6 FF 01` notice. ACKed in every mode, even in USB, where it has no other effect | H |
| `5B 21` / `5B 23` | No visible effect (round 4) | H |
| `5B 22` | Sleep in 10 s | H |
| `5B 31` | Pairing screen and fast blink. The pairing timer is 60 s | H |
| `5B 32` | Link up. Ends the Linking or Pairing screens with Success, reloads the idle timer | H |
| `5B 33` | Link lost (BT or 2.4G only) | H |
| `5C xx`, other valid triples | ACKed and ignored | H |
| `81` 34-byte frame | Config command (2.4G only). The idle timer is reloaded except for commands 0x20 (battery) and 0x0B (music bars) | H |

### 1.6 What the MCU does if the module is silent or misbehaves (H unless marked)

- **Silent module.** Nothing breaks. Every frame is tried 3 times, then dropped, and the keyboard
  sleeps 10 s after the last activity (1.4). There is no link timeout, no module reset and no error
  screen, except the Linking "Fail" after a mode key (9 s) and the pairing timeout (60 s).
- **Wrong checksum.** Dropped, no ACK, but link-down is still cleared.
- **Wrong length, or a 34-byte frame outside 2.4G.** Dropped.
- **A burst over 34 bytes.** RAM overwrite (1.1). This is the one module fault that can corrupt MCU
  state.
- **ACKs that come back late (> 6 ms).** These cause duplicate frames. The MCU resends, and a late ACK
  only stops later resends. The host may then see the same report twice, which is harmless for
  reports.
- **The MCU never resets, re-initialises or re-announces to the module on its own after boot.** The
  only things that cause new `A6` frames are mode keys, pairing holds, the pre-sleep notice and the
  link-down ping.
  - The 2 ms countdown `[0x10C]` re-sends the mode command, but it is only loaded at reset
    (round 4, section 5).
  - (M-H: this rests on a literal and xref search, plus the sessions above.)

### 1.7 What the PC driver and the hardware add about the module side

| Fact | Source | Conf. |
|---|---|---|
| The driver's dongle entry is `05AC:024F`, "2.4G TYPE-A", config on interface MI_03. The owner's dongle is `0C45:FEFE`. | `config.xml`; FIRMWARE_NOTES round 9b | H |
| The driver frame is 32 bytes: cmd, len, chunk, data[28], sum. The MCU frame is `81` + the same 32 bytes + outer sum. So the dongle and module add the `81` header and the outer sum on the way in, and strip `91` and the outer sum on the way out. The owner's dongle answered `02` and `20` with exactly the MCU's reply bytes. | driver `0x44F4D0`; MCU `0x5644`; hardware | H |
| Vendor report 5 (`A6 FF 01` / `A6 FE 02`) arrives on dongle interface 2. So the module/dongle turns `AB a b c` into HID report 5. | hardware, round 10d | H |
| The driver polls battery (`20`) every 15 s, only in 2.4G mode. A reply percent above 100 is clamped to 100. | driver `0x435875` | H |
| BT configuration does not work. The MCU drops `81` frames unless the link byte is 2, so even a module that tunnelled them in BT would be ignored. | `0x49D2` | H |

The driver contains no code that talks to the module directly (no UART, no module commands). It
sees only the dongle's USB side. Nothing about the module's own radio protocol can be inferred from
it.

### 1.8 Is there a module, dongle or bootloader image anywhere? (H: no)

`blob_scan.py` was run over:
- the updater exe;
- the zip embedded in the updater (RCDATA 4011, offset 0x1FAA7C), decompressed and converted from
  Intel hex;
- `DeviceDriver.exe`, `mui.dll` and the driver installer.

| File | Cortex-M vector tables | 8051-like patterns | Radio vendor strings |
|---|---|---|---|
| updater exe | one: 0x1BAA4C (the keyboard image, SP 0x20002D98) | 0 | none ("2.4G" and "Pair" are the keyboard image's UI strings and an MFC class name) |
| zip `SN32F290.hex` (256 KB) | one at 0 (SP 0x20002B18, reset 0x7EE5) | 1 false hit inside code | UI strings only |
| `DeviceDriver.exe`, `mui.dll` | none | 8 and 2 false hits in data tables | none (a "BK3" hit is inside unrelated data) |
| driver installer (compressed) | none | false hits in compressed data | none |

- **The zip's hex is a sibling keyboard image, not a module image.**
  - It is an SN32F290 build, USB `0C45:8801` (FIRMWARE_NOTES), with the same screen strings.
  - Its UART2 parser (`0x4140..0x4204` in that image) handles exactly the same module codes: `61 0D 0A`,
    `5B 43 9E`, `5B 42 9D`, `5A`, `5C`, and `5B 21/22/23/31/32/33`.
  - So the module protocol is a stable vendor contract shared by at least two keyboards (H). The
    sibling adds no new codes.
- There is no UART bootloader image and no wireless-module firmware blob.
- The driver's `firmware` folder is empty.

### 1.9 What stays unknowable without a UART capture or the module image

- When and why the module sends `5B 21`, `5B 22` and `5B 23`, and whether it ever sends `5B 42` or
  `5B 43`.
- The module's own timeouts: how long it tries to reconnect, when it gives up, and whether it reports
  `5B 33` on its own.
- Whether the module ACKs `A6 00` and the other `A6` commands, and how fast it ACKs in general.
- The radio protocol between the module and the dongle, and how the dongle builds its USB reports from
  A1..AB.
- The BT behaviour: advertising, bonding slots, and what `A6 31..35` and `A6 51` do in the module.
- The module chip itself.

All of these are settled by one passive logic-analyser capture of P1.6 / P1.7 (receive only, at
115200 8N1) during boot, a mode switch, pairing, link loss and sleep.

---

## 2. Battery voltage scaling

### 2.1 There is no ADC battery measurement (H)

- **The MCU ADC is never used.**
  - The ADC block is at `0x40026000` (manual 7.5). No literal in `0x40020000..0x4002FFFF` exists
    anywhere in the image.
  - A memory hook over that whole range saw no access during boot, 5.5 s of run time and a forced
    gauge poll (`0x135EE` and its three callees ran).
  - So there is no ADC channel, ADC reference, divider, ADC averaging or ADC count per level.
- **The battery is read from an external fuel gauge over bit-banged I2C** (slave 0xC6/0xC7, round 3).
  The gauge measures the cell and computes the state of charge (SOC) itself. The MCU only scales the
  gauge's SOC.
- **The gauge is a CellWise CW2217-type part (M-H).**
  - It uses an 80-byte battery profile at registers 0x10..0x5F (`0x133CE` writes 80 bytes). The
    CW2015 uses 64 bytes.
  - TEMP is in register 6, as `reg/2 - 40` degrees C.
  - VCELL is in registers 2/3, at 312.5 uV per count.
  - Chip ID register 0 is compared with 0xA0.
  - These match the CW2217 register map as known from the vendor's Linux driver. No datasheet is in
    the project.

### 2.2 Conversions (H, emulated with `battery_emu.py scale`)

| Quantity | Code | Formula | Examples (emulated) | Used by |
|---|---|---|---|---|
| Shown percent | `0x1354C` | `p = floor((reg4*256 + reg5) * 100 / 24576)`, capped at 100. That is gauge SOC x 100/96, so **96 % SOC shows as 100 %**. | SOC 25 % shows 26; SOC 49 shows 51; SOC 73 shows 76; SOC 93 shows 96; SOC 96 shows 100 | screen, `A7`, radio `20` reply |
| Hysteresis | `0x135C4..0x135E8` | If the new p is within +-1 of the old one, the new value is taken only when its hundredths are 20..80. Otherwise the old value stays. Steps of 2 or more are taken at once. p = 0 with hundredths <= 10 gives 0 directly. | old 50: 51.04 % keeps 50; 51.56 % gives 51; 49.48 % gives 49 | same |
| Invalid SOC (reg4 > 100) | `0x13582..0x13596` | The previous percent is kept. The error word `0x20000204` counts up; at the 6th invalid reading in a row the gauge is re-initialised (reg 8 = 0x30, then the full init `0x13500`). | re-init on read 6 | - |
| VCELL | `0x13228` | `mV = ((reg2 << 8) + reg3) * 5 / 16` | 0x3000 gives 3840 mV; 0x3333 gives 4095; 0x3400 gives 4160 | **nothing**: stored at `0x200021D0`, no reader |
| TEMP | `0x13200` | `0.1 degC = reg6 * 10 / 2 - 400` | 130 gives 25.0 degC; 170 gives 45.0 | **nothing**: stored at `0x200021D8`, no reader (MAP_2 called it "RRT/alert") |

The "no reader" claims come from a literal search for `0x200021CC`: only the gauge code and the poll
read `+8`. That is M-H, because a computed address would not be found.

### 2.3 Levels, poll rate and what goes out (H)

- **Bucket** (`0x4A38`, input = the shown percent p): p > 95 gives 5, > 75 gives 4, > 50 gives 3, > 25
  gives 2, > 5 gives 1, otherwise 0.

  In gauge SOC terms (emulated):

  | Bucket | From gauge SOC |
  |---|---|
  | 1 | 6 % |
  | 2 | 25 % |
  | 3 | 49 % |
  | 4 | 73 % |
  | 5 | 93 % |

- **Where p and the bucket are stored.** The percent p goes to `[0xED]`, the bucket to `[0xEC]`. A
  change of either queues UI input 5 (battery icon redraw).
- **Poll.** The 100 ms block steps `[0x10A]` only while no modifier and no boot key is held. At 300
  (30 s) it reads the gauge and sets the A7-pending flag `R[0xE]` (`0x200000EA`).
  - Emulated: one step per 100 ms. The poll sent `a7 3e e5` (62 %, from SOC 60) right after the read.
  - The first read comes when the boot screen ends (about 2.5 s), and again about 2 s after a wake.
- **Who sees what.**
  - USB host: only the bucket, via `04 F6`, reply `[4]`.
  - Radio host: the percent, in the reply byte `[3]` of `20`, from `[0xED]`.
  - Module: `A7 p`.
  - Screen: the icon (bucket) and the number p.

  No millivolt value, charge state or temperature leaves the keyboard on any path.
- **Millivolts per level.** The firmware has **no voltage thresholds**. Levels are SOC thresholds from
  the gauge's own model of the cell, set by the 80-byte profile. The profile is opaque and lives in RAM
  `0x20000208`, built by the C runtime from the image.

  The profile bytes, registers 0x10 to 0x5F, for a future virtual gauge:

  ```
  10: 32 00 00 00 00 00 00 00 ad c7 bd ae 9e 98 ec e6
  20: e6 af 9c 88 70 54 48 3f 34 2e 28 8f 8f d3 44 ff
  30: ff fb d3 cc ca c7 c4 b9 ad a5 a3 ab 81 6e 65 64
  40: 6d 78 91 a7 bb cc a1 27 00 00 ab 02 00 00 00 00
  50: 00 00 64 00 00 00 00 00 00 00 00 00 00 00 00 58
  ```

  Any mV figure per bucket is a property of the cell and the profile, not of this firmware. As a
  generic reference only, for a typical 3.7 V LiCoO2 cell at rest: 6 % SOC is about 3.5 to 3.6 V and
  93 % is about 4.1 to 4.15 V (L, not from the image).

### 2.4 Gauge failure (H, emulated with I2C NACK)

- **What the firmware does.** Any NACK makes the read routines return -1. The percent word becomes
  0xFFFFFFFF, `[0xED]` becomes **0xFF** and the bucket becomes **5** (0xFF > 95).
- **What each consumer sees.**
  - The screen shows the full icon and a 2-digit field for 255 (the exact glyphs were not rendered).
  - The module gets `A7 FF`.
  - The radio `20` reply carries 0xFF, which the driver clamps to 100 %.
  - The USB `04 F6` reply gives 5.
- **So a dead or missing gauge reads as a full battery everywhere.** The emulator shows `[0xED]=FF`
  for this reason (round 4).

### 2.5 Gauge init (H, emulated)

`0x13500` runs once at boot. It calls `0x13480` up to 4 times while it fails, then `0x132E4`, then the
first read `0x13282`.

- **Profile check.** `0x13480` reads reg 8 and reg 0x0B. If reg 8 != 0 (not active), or bit 7 of reg
  0x0B is clear, or any of the 80 profile registers differs from the RAM copy, it rewrites the profile.
- **Profile rewrite (`0x133CE`).**
  1. Write the 80 bytes.
  2. Set reg 0x0B |= 0x80.
  3. Restart: reg 8 = 0xF0, 0x30, 0x00, with about 10 ms waits.
  4. Poll register 0 while it reads 0xA0, at most 11 times about 10 ms apart. (M for the purpose.)
  5. Wait up to 30 x about 10 ms for SOC <= 100.
- **Alert setup (`0x132E4`).** It writes reg 0x0A = 0 and reg 0x0B = (old & 0x80) | 0. So no alert
  thresholds are set. The temperature limit writes (0x0C/0x0D, 45 degC / 0 degC) are skipped because
  the condition bits come from a zero local, so that path is dead (M-H).
- **Emulated results.**
  - Blank gauge: 86 writes (80 profile bytes, 0x0B=0x80, 8=F0/30/00, 0x0A=0, 0x0B=0x80).
  - Gauge already programmed: only 2 writes (0x0A, 0x0B). Chip ID 0xA0 is read and the percent is
    computed.

### 2.6 Charger pins P1.16 / P1.17 (H for the logic, L for the board meaning)

`0x2018` runs every **2 ms** (emulated: 1498 calls in 3 s; MAP_2's "100 ms pass" is wrong).

- **Sampled value.** Bit 0 = P1.17, bit 1 = P1.16.
- **Debounce.** Any change restarts a 100-call debounce, which is **200 ms** (not 10 s as in MAP_2
  6.3). A 100 ms glitch is ignored (emulated).
- **When the value is stable:**

  | Input | Result |
  |---|---|
  | P1.17 high | "charging" `[0x55]=1` |
  | P1.17 high and P1.16 high | "charging" and also "full" `[0x56]=1` |
  | P1.17 low | both flags cleared. P1.16 alone means nothing |

  Every change queues UI input 6.
- **Effect.** The only effect is the home-screen icon: the charging icon when charging and not full,
  otherwise the level icon. The flags do not change the poll, the gauge, the sleep timer or any report.
- **Board meaning.** The polarity is "high = active". P1.17 could be a VBUS / charger-present sense
  and P1.16 a charge-done line. That needs the board (L).
- **Emulator note.** The emulator's GPIO inputs default to high, so the emulated keyboard looks like
  it is charging and full.

### 2.7 Low battery (H)

- **What happens at low charge.** At bucket 0 (shown p <= 5) the home screen blinks the battery icon
  every 0.5 s (`0x109B0`).
- **What does not happen.** There is no low-battery LED, no forced sleep, no power-off and no report
  to the host or the module beyond the normal `A7`.
- **Reasoning.**
  - The readers of `[0xEC]` and `[0xED]` are only the `F6` reply, the radio `20` reply, the `A7`
    sender and the UI.
  - The idle sleep ignores the battery.
  - So any cut-off is done by hardware (the cell's protection circuit or the charger's UVLO), outside
    this firmware.

---

## 3. Macro playback (key kind 6)

### 3.1 Storage format read by the player (H, `0x2420..0x243C`, `0x2640..0x26B8`, emulated)

- **Key entry.** `[6, idx, mode, count]` is read from the base keymap 0x9400 (or the Fn page 0xAC00)
  by the dispatcher at `0x2556`.
- **Macro pointer.** `ptr = 0xA000 + u32[0xA000 + 4*idx]`.
  - idx is not checked. The 400-byte table holds 100 entries, and idx >= 100 reads event bytes as
    offsets.
  - **An erased table entry (0xFFFFFFFF) gives ptr = 0x9FFF.** The halfword read there is unaligned,
    which on a Cortex-M0 is a HardFault, and the HardFault handler resets the keyboard. A zero entry
    gives ptr = 0xA000, so the table itself is played as events. That is mostly long silent waits
    (M-H).
- **Header and events.** Header: `u16[ptr]` = event count x 2. Events start at `ptr + 8`, so bytes 2..7
  of the header are ignored.
- **Event layout.** Each event is 8 bytes:

  | Bytes | Meaning |
  |---|---|
  | `[2]` | value |
  | `[3]` | bit 7 = down; bits 4..6 = type |
  | `[4..7]` | delay = low 28 bits of the little-endian word, so the top nibble of `[7]` (the `5` of `0x50`) is ignored |
  | `[0]`, `[1]` | unused |

- **Event types.**

  | Type `[3] & 0x70` | Action |
  |---|---|
  | `0x30` key | `[0x46] = value`, `[0x49] = down`, then the normal report builder `0x2176`. So E0..E7 become modifiers, **0xB0..0xCF become consumer usages** through the table at 0x14884 (for example 0xB5 gives 0xE2 Mute, emulated), 0xA8..0xAA become system power / sleep / wake, codes below 0x78 go to the boot or NKRO report, and 0x78..0xA7 go into a boot slot as raw usages (emulated: 0x80 lands in slot 1). |
  | `0x10` mouse buttons | buttons \|= value on down, &= ~value on up; mouse pending = 1 |
  | `0x20` wheel | wheel byte = value, with **no pending flag**, so it goes out with the next mouse event |
  | other | pure wait |

  There is no event type for mouse X/Y movement or horizontal pan.
- **Limits.**
  - The event count is 16-bit, and the player has no bound on the data pointer.
  - Storage is bounded only by the write path: page 0xA000..0xABFF, 3072 bytes, 48 packets. Running
    past the stored data plays whatever follows (an erased event waits 0x0FFFFFFF ms, about 74 h).
  - The longest single delay is 268,435,455 ms.

### 3.2 Timing (H)

- **Tick.** One player tick = **1 ms**. SysTick is 0.5 ms (reload 23999 at 48 MHz). `0x900` sets
  `[0x68]` every 2nd tick, and the main loop at `0x377C` calls `MacroTick 0x22F6` once per set flag.
  - Emulated: 461 calls in 460 ms.
  - The flag is a boolean. If one main-loop pass takes more than 1 ms, ticks are lost and a macro runs
    slower, never faster. The median pass is about 0.3 ms (round 3).
- **Delay rule.** `delay` is the wait **after** its event. Each tick adds 1 to the counter `[0xA4]`.
  When the counter reaches the target `[0xA8]`, the next event fires and the target becomes that
  event's delay.
  - Emulated: `A down (50), A up (50)` gave down at t0, up at t0 + 50.1 ms.
  - Delay 0 acts as 1.
- **First event.** It fires on the **first tick after the key press is accepted** (target = 1, about
  1 ms). There is no initial delay.
- **Last event.** Its delay is **ignored**. In mode 0 the macro stops in the same tick as the last
  event. In the repeating modes the next pass starts 10 ms after the last event, because the restart
  `0x2420` sets the target to 10.
  - Emulated, mode 1 x3 with `A down 30, A up 30`: down at 7, 47 and 87 ms, up at 37, 77 and 117 ms.
    So the gap is 10 ms, not 30.

### 3.3 Run modes (H, emulated with `macro_emu.py modes` and `cross`)

| Mode | Press | Release | End of pass |
|---|---|---|---|
| 0 once | starts. If a macro is running: release-all, then restart from event 0 | nothing | stop + release-all |
| 1 count times | as 0 | nothing | counter `[0x72]` + 1; if below count, repeat after 10 ms. Count 0 or 1 means once |
| 2 toggle | if this mode is running: release-all and **stop** (any macro key does this, section 3.4); otherwise start | nothing | repeat after 10 ms, forever |
| 3 while held | as 0 | sets the stop request `[0x69]` | counter + 1; repeat while counter < count; after that stop if the stop request is set, else repeat. So it plays **at least `count` passes**, then until the end of the pass in which the key was released. Count 0 means at least once |
| 4 step | release-all of the keys the last step left down, then **one event** | **one event** | restart at event 0 and wait for the next edge |

Mode 4 detail: each press and each release runs exactly one event. A macro `A down, A up` therefore
follows the physical key: A goes down on press and up on release (emulated). The event index is kept
between presses while the same mode stays selected (`[0x65]`). The firmware does not check which
macro the index belongs to. Pressing a second mode-4 macro key in the middle therefore continues
the second macro from the first one's position (M-H: code read, not emulated).

### 3.4 Interrupt, stop and held-key behaviour (H, emulated)

- **One macro at a time.** The state is global: `[0x63]` idx, `[0x64]` mode, `[0x67]` running. The
  kind 6 handler does not check which macro key was pressed or released.
  - **Another macro key pressed while a mode-2 macro runs stops it and does not start the new one.**
    Emulated: macro 1 never played.
  - While a mode 0, 1, 3 or 4 macro runs, another macro key replaces it, after a release-all.
  - **Releasing any macro key** sets the stop request of a running mode-3 macro, or steps a running
    mode-4 macro (M-H: code read, not emulated for a second key).
- **Release-all `0x20C6`.** Called at every stop and every restart by key. It clears the whole boot
  report, the NKRO bitmap, consumer, system and mouse, and raises every pending flag.
  - **Physically held keys and modifiers are dropped too.** Emulated: Shift held across a macro end is
    gone from the report until Shift is pressed again.
  - **A key the macro leaves down is released at the end.** A press in the last event is wiped in the
    same tick, so the host never sees it. Emulated: `A down, B down` gave B for 0 ms.
- **Holding the macro key** does nothing extra in modes 0, 1 and 2. It keeps mode 3 running. In mode
  4 it waits. The key itself sends no report, because the handler zeroes `[0x46]`.
- **Sleep.** The idle sleep countdown counts only while no modifier and no boot key is in the report.
  A macro holding a key therefore delays sleep, and a macro of waits and mouse events does not.

### 3.5 USB

- **Path.** The player writes the same report buffers as the keys. The USB loop sends each changed
  report on its next pass (EP1 boot, EP2 for the others, 1 ms interval).
- **Wheel and motion.** x, y and the wheel are cleared after each mouse report is sent, so one wheel
  event gives one scroll step (H).
- **Fast delays.** Delays of 1 ms are reproduced in the buffers. Whether a 1 ms state survives to the
  host depends on the host polling every 1 ms, which is likely at interval 1 (M).

### 3.6 2.4G and BT (H for the code; the wire timing is a model, M)

- **Path.** The same buffers go out as `A1` / `A2` / `A3` / `A8` frames. A frame is sent only when TX
  is ready again, which is about 1.9 ms for a 10-byte frame.
- **Delays of 2 ms or more** gave every state as its own frame (emulated with 2, 3 and 5 ms).
- **Delays of 1 ms merged states.**
  - `A down 1, A up 1, B down 1, B up 1` went out as `04`, `05`, `00`. The A release and the B press
    shared one frame.
  - **Two taps of the same key with 1 ms delays would lose the second tap.**
- **The wheel value is repeated in every later `A8` frame of the macro**, because the radio sender
  does not clear it.
  - Emulated, `wheel FF, carrier press, left click`: `a8 00 00 00 ff 00` and then
    `a8 01 00 00 ff 00`. So the click scrolls again.
  - The value is cleared only by the release-all at the end of the macro.
- **Lost frames.** A frame the module does not ACK is resent twice and then lost (1.4). A lost
  key-up frame would leave a key stuck on the host until the next report.

### 3.7 Comparison with the app (`desktop/nd75-protocol/src/macros.rs`, app `macros.rs`)

The byte layout matches what the player reads (H):
- offset table;
- `events*2` as u16;
- events at `+8`;
- `[0, 0, value, type, lo, hi, 0, 0x50]`;
- types B0/30, 90/10, 20;
- mouse masks 1 / 4 / 2 / 0x10 / 8.

The official driver uses the same masks: recorder type 4/5, value 1/2/3 gives mask 1/4/2, at
`0x42D886..0x42D8F3`.

Mismatches:

1. **The delay unit is 1 ms, not 10 ms (H).**
   - The app shows and records `delay x 10 ms`:
     - `MacroStep.delay` doc: "10 ms ticks";
     - the UI `ms = delay * 10`;
     - the recorder `elapsed_ms / 10`;
     - Fixed `fixed_ms / 10`.
   - The firmware waits `delay` ms. **Every macro written by the app plays 10x faster than shown.**
   - The official driver writes **milliseconds**:
     - `0x42D909..0x42D93A`: `delay = max(record.delay_time, 10)`, stored as lo/hi;
     - its recorder measures intervals in ms (`_Xtime_get_ticks` x 100 / 1,000,000, capped at
       31,000 ms, `0x42D380`);
     - its UI says "Delay(ms)".
   - So "0 is sent as 10" in the app matches the driver's 10 **ms** minimum, not 100 ms.
   - Fix:
     - store the delay in ms;
     - write bytes 4, 5 and 6 and the low nibble of byte 7 for waits over 65,535 ms;
     - divide nothing.
     - The app's `MAX_DELAY_MS` = 300,000 needs 19 bits, which fits in the 28-bit field.
   - Old saved macros (in ticks) would need x10 on import.
   - The 255-tick split rule in `decode_macros` (`prev_long`) can stay for reading old data.
   - `docs/ND75_PROTOCOL_SPEC.md` 5b ("delay in 10 ms units") and HANDOFF section 8 should change too.
2. **The last step's delay has no effect (H).** In the repeat modes the gap between passes is fixed at
   10 ms. The app lets the user edit the last delay and shows it as a wait. To get a gap between
   repeats, the app could append a pure-wait event (type 0x00) at the end. The firmware runs it as a
   wait (H: any type other than 0x10/0x20/0x30 is a wait). It must not be the last event, so put it
   before a final key-up, or accept that a trailing wait is ignored too. The simplest correct UI is to
   grey out the last delay.
3. **A key left down at the end is never seen, and release-all drops physically held keys (H).** The
   app already warns "Some keys are pressed but never released". It could add that the last press
   will not register at all, and that modifiers held by hand are released when a macro ends.
4. **Wheel over 2.4G repeats (H code, M wire).** The app's wheel step is a wheel event and then an
   empty `0x90` press carrying the wait. Over the radio, every later mouse event of the same macro
   re-sends the wheel value. Fix: after the carrier, add a `0x20` event with value 0 (and delay 1).
   That zeroes the wheel byte without sending, so later mouse frames carry 0. It costs one event per
   wheel step.
5. **1 ms delays over 2.4G can merge states (M, wire model).** The app's "None" interval writes delay
   1, which is now 1 ms. Repeated taps of the same key would lose taps over the radio. With the unit
   fixed (item 1), use at least 10 ms between events. The driver's minimum is 10 ms.
6. **`RunMode::ReleaseToStop` with a count (H, a feature, not a bug).** Mode 3 plays at least `count`
   passes. The app always sends count 0 for it, which is fine: at least one pass.
7. **Consumer and system codes inside macros (H, a feature).** A key event with value 0xB0..0xCF plays
   the consumer usage from the table at 0x14884:

   ```
   B5 B6 B7 CD E0 E2 E3 E4 E5 E9 EA 152 153 154 155 18A 221 223 224 225 226 227 22A 192 194 183 202 203 207 218 6F 70
   ```

   For example 0xB9 gives 0xE9 Volume Up. The app's step picker could offer media keys this way. Do
   not offer 0xA8..0xAA (power, sleep, wake).
8. **Unchecked macro index (H).** A key bound to a macro index whose table entry is erased resets the
   keyboard (HardFault), and an index >= the number of macros plays garbage. The app writes the whole
   table with zeros after the last macro. Binding a key to a deleted macro index therefore plays the
   table as waits (a zero entry) and does not reset. The app should rebind or clear keys that point
   past the last macro whenever it writes macros. `keymap.rs` flags changed modes and counts, but not
   dangling indexes.

---

## 4. What is still open, and what would settle it

| Item | Now | Settled by |
|---|---|---|
| Module-side semantics of `5B 21/22/23/42/43`, `A6 00/51/55`, BT slots | not knowable from our files | passive UART capture on P1.6/P1.7 |
| Whether a real module ACKs `A6 00` | unknown | same capture |
| Charger pin board meaning (P1.16/P1.17), and which board signals the non-row wake pins P0.10/P1.1/P1.2 carry | L | PCB trace, or reading the levels while charging |
| Gauge part number (CW2217 vs a pin-compatible one) | M-H | the chip marking |
| Real playback timing (lost ticks while the screen redraws) | M | a USB capture of a macro with 50 ms steps |
| Radio merging of fast macro steps | M (wire model) | a dongle-side USB capture of a 1 ms macro |
| Kind-6 cross-key release effect on mode 3/4 | M-H | emulate a second key's release while mode 3 or 4 runs |

## 5. Suggested edits to other docs (not applied)

- **FIRMWARE_MAP_2.md**
  - 0x40042000 is the PFPA pin-assignment block, not "timer E". `[8] = 0xF00` puts UART2 on P1.6 (RX)
    and P1.7 (TX).
  - 6.1: the gauge error counter is `0x20000204`, not `0x200021C8`. `0x13200` is TEMP (0.1 degC), not
    RRT/alert. VCELL is `raw*5/16` mV. Neither has a reader.
  - 6.3: `0x2018` runs every 2 ms, so the debounce is 200 ms, not 10 s. P1.16 counts only while P1.17
    is high.
- **FIRMWARE_COMPLETENESS.md**
  - 4.8: add the conversions in section 2.2 here, and that a NACKing gauge reads as 100 % / bucket 5.
  - Battery row: no ADC is used.
- **FIRMWARE_UI_WIRELESS.md**
  - 2.1: add the pins (P1.6/P1.7), that the RX buffer has no overflow check, and the accepted lengths
    3/6/9/12/34.
  - 2.4: after 2 retries the frame is dropped silently.
  - 2.5: any received frame clears `R[7]`, even a bad one. `5A` is ACKed in USB mode too.
  - Add the boot sequence `A6 mode` (2.0 s), `A9` (2.02 s), `A7` (2.5 s), and the 10 s sleep while
    link-up is missing.
- **FIRMWARE_MAP.md 16.1 and FIRMWARE_NOTES round 5**
  - The delay is the wait after its event. The first event comes 1 ms after the press, and the last
    event's delay is ignored. The gap between repeats is 10 ms.
  - Mode 3 plays at least `count` passes. Mode 4 steps on both press and release.
  - A mode-2 macro is stopped by any macro key.
  - Release-all also drops physically held keys.
  - An erased offset entry resets the keyboard (unaligned halfword read, HardFault).
  - Macro key events accept consumer codes 0xB0..0xCF and system codes 0xA8..0xAA.
- **ND75_PROTOCOL_SPEC.md 5b and HANDOFF section 8**
  - The macro delay is in **ms** (the driver writes ms, minimum 10; the firmware ticks at 1 ms), not
    10 ms units.
- **Desktop app** (see 3.7)
  - Switch macro delays to ms.
  - Grey out the last step's delay.
  - Add a wheel-reset event after each wheel step.
  - Use a 10 ms minimum delay.
  - Clear key bindings that point past the last macro.
- **tools/fw/README.md**: add `macro_emu.py`, `battery_emu.py`, `radio_contract.py` and `blob_scan.py`
  with the usage lines from section 0.
