# ND75 firmware V1.03: screen UI, radio-module UART, USB HID and clock

Scope: the MCU firmware V1.03 (SN32F290, Cortex-M0, 262144 bytes, word sum `0x25FD`,
found at file offset `0x1BAA4C` of the updater exe). All addresses are image
addresses (flash base 0). This file adds to `FIRMWARE_MAP_2.md` and
`FIRMWARE_COMPLETENESS.md`. It does not repeat them, except where it corrects them
(see the last section).

Confidence:
* **H**: read in the disassembly and run in the emulator with the same result.
* **M**: read in the disassembly only, or one indirect step.
* **L**: inference.

Every claim here comes from static analysis or Unicorn emulation. Nothing was sent to a
keyboard, a dongle or any USB device.

## 0. Method and tools

* `tools/fw/ui_emu.py` boots the image in Unicorn through `tools/fw/emu.py`, which already
  handles the reset, the peripheral model and the LCD/DMA model. It then drives the real
  UI state machine `0x10794` with real UI input bytes through `PushUiInput 0x10764`. It
  also runs the real draw-event pump `0xF0AA` until its ring at `0x20002075` is empty.
  The firmware draws every rectangle, number, ASCII glyph and Chinese glyph itself into
  the 135x240 framebuffer, using its own fonts from the image.
  * Hooks: the RTC I2C read (`0x7CE4`) returns fixed BCD 2026-12-20 10:24:37. The flash
    save `0xDEEE` is skipped and logged. The busy-wait delay `0x7FD6` is skipped. The UART
    TX routine `0x13BDE` is captured.
  * Usage: `python3 -I tools/fw/ui_emu.py fw.bin docs/img/ui [--scale 2] [--log calls.txt]`.
    The log lists every primitive call per screen with its arguments.
* `tools/fw/link_trace.py` runs the real link service `0x4448`, which is the UART TX
  scheduler plus the RX parser `0x4818`. It raises one "pending" flag at a time, injects
  module frames into the RX buffer the way the RX ISR does, and prints the bytes the
  firmware gives to the UART. Usage: `python3 -I tools/fw/link_trace.py fw.bin`.

### 0.1 Placeholder disclaimer (read this before looking at the PNGs)

All backgrounds, icons, menu pictures, link and pairing artwork and user pictures are
**not in the firmware image**. They are streamed from the keyboard's external SPI flash by
`BlitExt 0x7BB0`. In the PNGs, every such blit is a **placeholder**:
* a hatched box in a colour derived from the md5 of its external-flash address;
* a white border;
* the hex address, written in the firmware's own 6x12 font (`0x1552A`).

Only the position, the size and the address are real. The colours and hatching are made
up. Everything else in the PNGs is real firmware output: text, digits, fills, the clock
roll, "LOADING nn%", "Colour NG!!!" and the factory colour fills. To see the real pictures,
the external flash would have to be dumped. That is not done here.

## 1. Screen catalogue (`docs/img/ui/`, 96 PNGs, 444 KB, 270x480 = scale 2)

Fixed scene values unless a row says otherwise:
* USB mode, battery bucket 4 at 78 %, language EN;
* clock 2026-12-20 10:24:37;
* menu cursor values 1..8 are the 8 menu rows. The firmware draws pages 1 and 2 as two
  backgrounds plus a 30x3 underline bar from ext `0x000000` at (23|85, 124|210).

| File | State |
|---|---|
| `00_boot_frame.png` | state 0 after boot: factory picture frame 0 from ext 0x290100 |
| `01_home_usb.png` | home (state 1), USB, battery bucket 4, 78 %, 2026-12-20 10:24:37 |
| `01_home_24g.png` | home, 2.4G link icon |
| `01_home_bt1.png` .. `01_home_bt3.png` | home, BT slot 1 / 2 / any other slot |
| `01_home_locks_mac.png` | home, Num + Caps + Win-lock on, OS mode 1 (Mac) icon |
| `01_home_charging.png` | charger present and not done: charging icon 0x289EC2 |
| `01_home_full100.png` | charge done: level icon 5, 3-digit 100 % |
| `01_home_low.png` | bucket 0, 3 % |
| `02_clock_roll_0..3.png` | seconds 37 to 38, draw event 0x4E, steps 0..3 of the flip roll |
| `03_menu_en_item1..8.png`, `03_menu_cn_item1..8.png` | menu (state 2), cursor 1..8 |
| `04_conn_en_sel0..5.png`, `04_conn_cn_sel0.png` | connection chooser (state 8 sub 0); selector 0 USB, 1 2.4G, 2..4 BT1..3, 5 back |
| `05_usb_{en,cn}_prompt.png` | USB chosen: event 0x40 ("please connect") |
| `05_usb_{en,cn}_success.png` | 0x41, the bus is configured after 2 s |
| `05_usb_{en,cn}_fail.png` | 0x58, not configured after 5 s |
| `05_{24g,bt1}_{en,cn}_linking.png`, `05_bt2_en_linking.png`, `05_bt3_en_linking.png` | 0x42 header + "Linking" |
| `05_{24g,bt1}_{en,cn}_anim.png` | linking animation frame (0x51..0x53 BT, 0x54..0x56 2.4G) |
| `05_{24g,bt1}_{en,cn}_success.png` | 0x45 success (link flag `0x200000EB` set) |
| `05_{24g,bt1}_{en,cn}_fail.png` | 0x44 fail, 9 s |
| `06_pair_{en,cn}_bt2.png` | UART `5B 31` in BT mode: 0x48 + 0x46 "Pairing" |
| `06_pair_{en,cn}_success.png` | 0x47 |
| `06_pair_{en,cn}_timeout.png` | 0x43, 60 s |
| `07_os_{en,cn}_opt0/1.png` | OS mode (state 9), Windows / Mac |
| `08_effect_en_modeNN.png` | effect page (state 3) for effect 10, 16, 3, 5, 9, 19 |
| `09_colour_en_0.png` | colour (state 4) on entry |
| `09_colour_en_refused.png` | colour with an effect that has no colour (5): event 0x62 "Colour NG!!!" |
| `10_brightness_en_entry/down.png`, `10_speed_en_entry/down.png` | states 5 / 6, on entry and after Fn+- |
| `11_volume_en.png`, `11_volume_en_press.png` | volume remote (state 10); after Fn+= press and release (consumer 0xE9, blink pictures 0x28D836 / 0x28CD46 at 41,58) |
| `12_lang_{en,cn}_a/b.png` | language (state 11) on entry / toggled |
| `13_user_pictures.png` | user pictures (state 12), frame from ext 0x740100 |
| `14_factory_test_0..3.png` | factory test (state 13): full fills F800, 07E0, 001F, FFFF |
| `15_loading_1.png`, `15_loading_1157.png` | radio 7F/8x image upload: "LOADING nn%" |

Background addresses seen (H, because the emulated blit arguments are logged):

| Screen | EN | CN |
|---|---|---|
| menu page 1 | 0x226E1C | 0x172444 |
| menu page 2 | 0x236B3C | 0x182164 |
| connection chooser | 0x2170FC | 0x10D044 |
| OS mode | 0x24685C | 0x191E84 |
| language | 0x26629C | 0x1B18C4 |
| volume | 0x25657C | (same) |

Other backgrounds:
* effect pages: 0x1C7F5C / 0x1D7C7C / 0x1E799C / 0x1F76BC
* colour: 0x2073DC
* speed: 0x08E744
* link screens: BT 0x120874, 2.4G 0x13B6C4
* result: fail 0x162724, success 0x152A04

ASCII strings the firmware draws over them (H, from the call log): `USB`, `2.4G`, `BT1`,
`BT2`, `BT3`, `Mode`, `Link`, `Linking`, `USB Cable!`, `Success!`, `Fail!!!`, `Pairing`,
`Colour NG!!!`, `LOADING   %`. Chinese strings, decoded with the image's GB font:

| Chinese | Meaning |
|---|---|
| 模式 | mode |
| 请连接 | please connect |
| 连接成功 | connected |
| 连接失败 | connection failed |
| 回连中 | reconnecting |
| 回连失败 | reconnect failed |
| 配对中 | pairing |
| 配对成功 | paired |
| 配对超时 | pairing timeout |

### 1.1 UI timings in the connection flow (H, emulated)

The UI heartbeat is input `0x0E`, every 100 ms from `0x42A`. The state 8 sub-state is
`UI+0x10` (`0x200001E4`).

| Sub-state | Behaviour |
|---|---|
| 0 chooser | Opens on the selector of the current link mode. Fn+= / Fn+- move it. Selection happens on the Fn+Enter **release** (`0x0D`). The press (`0x0C`) sets `UI+0x28 = 30`. |
| 1 USB wait | `UI+0x20` counts heartbeats. At 20 or more (2 s) with the USB-configured word `[0x200012E0] == 1`, event `0x41`. At 50 (5 s), event `0x58`. |
| 3 linking | One animation frame every 3 heartbeats (300 ms). Frames are `0x51..0x53` for BT (ext 0x11CD64 / 0x130594 / 0x1340A4) and `0x54..0x56` for 2.4G (0x137BB4 / 0x14B3E4 / 0x14EEF4). Success `0x45` comes when `UI+0x22 >= 10` (3 s) and the link flag `0x200000EB` is set. Fail `0x44` comes at `UI+0x22 = 30` (9 s). |
| 2 pairing | Entered by UART `5B 31` (`0x43B2`, event `0x46`). Success `0x47` comes when `[0xEB] = 1` and `[0xE0] = 0`. Timeout `0x43` comes when the word `0x20000104` (600 heartbeats = 60 s) runs out. |
| 4 result | Returns to home after 20 heartbeats (2 s). |

The press timer `UI+0x28` counts down. When it expires in state 8, the firmware queues the
pair request `A6 51` (M; this is how a long Fn+Enter on a BT entry starts pairing).

## 2. Radio-module UART (MCU side)

### 2.1 Physical layer and buffering (H)

* UART at `0x40054000`, IRQ 8. Init is at `0x13B7E`:
  * LCR `0x83`, DLL `0x1A`, which gives 48 MHz / 16 / 26 = 115384 baud (about 115200, 8N1);
  * FIFO control 7, IER `0x317`, CTRL `0xC1`.
* RX ISR `0x13ACC` appends to `0x200025EC` and counts in `0x2000025B`. It also sets the
  silence timer `[0x2000025F] = 2`.
* `0x13BBA`, which runs on each 0.5 ms SysTick, counts that timer down. After 2 ticks
  (about 1 ms) without a byte it raises frame-ready `[0x2000025E]`. **Frames are
  delimited by line silence, not by length or by a start byte.**
* TX `0x13BDE` writes byte 0 of `0x2000260E`. The THRE ISR sends the rest (index
  `0x2000025C`, length `0x2000025D`).
* When the TEMT interrupt fires, `R[0x18] = 2`. Two SysTicks later `0x4B38` sets TX-ready
  `R[0] = 1`. So there is a gap of about 1 ms after each frame before the next one can
  start.

`R` = `0x200000DC` is the link block. `R[2]` (`0x200000DE`) is the link mode: 0 USB,
1 BT, 2 2.4G. `R[3]` (`0x200000DF`) is the BT slot.

### 2.2 Framing (H, emulated)

* Most frames in both directions are **type, payload, checksum**. The checksum is the
  8-bit sum of every earlier byte, including the type byte.
* MCU to module types are `A1..AB`, plus `0x91` for config replies.
* Module to MCU frames are 3-byte triples `5A xx s`, `5B xx s` and `5C xx s`, the ACK
  `61 0D 0A`, and 34-byte `0x81` frames (the config tunnel, see `FIRMWARE_RADIO_IMAGE.md`).

### 2.3 MCU to module frames (H, every row produced by `link_trace.py`)

Scheduler `0x4448` sends at most one frame per pass, and only when TX is ready (`R[0] = 1`)
and not suspended (`R[8] = 0`). It checks in the order below.

| Prio | Trigger | Frame | Content |
|---|---|---|---|
| 1 | `R[0xB]` | `A6 00 A6` | Sent instead of a boot report when link-down `R[7]` is set. Followed by 3 ms of delay. Meaning (M): "wake / reconnect". The report stays pending and is sent once the link is back. |
| 2 | `R[0xA]` | `61 0D 0A` | ACK, sent after every valid module triple |
| 3 | `[0x20000058]` | `A1` + 8 + sum (10 B) | Boot keyboard report from `0x20000099`. Not in USB mode. If `R[7]` is set, `R[0xB]` is raised instead. |
| 4 | `[0x2000005C]` | `A2` + 14 + sum (16 B) | NKRO bitmap bytes `0x20001381..0x2000138E`. **Only 14 of the 15 bitmap bytes**, so usages 0x70..0x77 never go over the radio. No `R[7]` check. |
| 5 | `[0x2000005A]` | `A3 lo hi s` | Consumer usage from `0x20000075` |
| 6 | `[0x2000005B]` | `A4 x s` | System control byte `0x20000071` |
| 7 | `[0x200000AE]` | `A5 v s` | v = `0x10` if `[0x20000049] != 0`, else 0. No writer of the flag was found (L: dead). |
| 8 | `R[0xD]` | `A6 c s` | Link command `R[0x21]`, see 2.5. Has the `R[7]` check. |
| 9 | `R[0xE]` | `A7 p s` | Battery percent `R[0x11]` (`0x200000ED`) |
| 10 | `[0x20000059]` | `A8` + 5 + sum (7 B) | Mouse: buttons, dx, dy, wheel, pan from `0x2000008D` |
| 11 | `[0x2000005D]` | `AB a b c s` | 3 vendor bytes `0x20000081..83`. Seen: `A6 FF 01` (2.4G wake) and `A6 FE 02` (2.4G about to sleep). |
| 12 | `R[0xC]` | `A9 n name s` | Device name, n = `R[1]` bytes from `0x148CC` |
| 13 | `R[9]` | resend | Resends the saved frame (see 2.4) |
| 14 | `[0x20000142]` | `91` + 32 + sum (34 B) | Config reply from `0x20001479` |

Emulated examples, all from `link_trace.py`:
* `a1 02 00 04 00 00 00 00 00 a7` (Left Shift + A)
* `a2 01 02 ... 0e 0b`
* `a3 e9 00 8c` (volume up)
* `a4 02 a6`
* `a8 01 05 fb 00 00 a9`
* `ab a6 ff 01 51`
* `a6 31 d7`
* `a7 4e f5` (78 %)

### 2.4 ACK and retry (H)

`0x4420` saves each data frame (A1..AB) to `0x20001417` with length `R[0x15]`. It sets the
retry counter `R[0x16] = 2` and the timeout `R[0x17] = 6`. The 1 ms block in `0x42A`
counts `R[0x17]` down. If no `61 0D 0A` comes back within 6 ms, it sets `R[9]` and the
frame is resent, at most 2 times. An incoming `61 0D 0A` clears `R[0x16]`, `R[9]`,
`R[0x17]`, `R[7]` and `R[0xB]` (emulated). The MCU sends its own `61 0D 0A` after every
valid module triple, so the ACK is the same in both directions.

### 2.5 Module to MCU frames: parser `0x4818` (H, emulated)

Any received frame clears `R[7]`, the link-down flag.

| Frame | Effect |
|---|---|
| `61 0D 0A` | ACK: cancels the retry |
| `5B 43 9E` | dropped silently, no ACK |
| `5B 42 9D` | clears `R[7]` and `R[0x16]`, ACKed |
| other triple | Needs `s == type + code` **and** a 3-byte frame. A wrong checksum is dropped with no ACK (emulated). A valid one is ACKed. |
| `5A xx` | Only if link mode != 0. If `xx < 8`, the host LED byte `[0x200012EC] = xx` (bit 0 Num, bit 1 Caps, bit 2 Scroll). In 2.4G, the first one after link-up also arms `R[0x13] = 15`, which sends `AB A6 FF 01` 1.5 s later. Then `R[0xF] = 1`. |
| `5C xx` | ACKed and otherwise ignored |
| `5B 21` | `R[0x1E] = 600`, then `0x440E` (`[0x154] = 0`, `R[6] = 1`, `R[0x1C] = 200`). M: "reconnecting" (R[6] drives the indicator blink). |
| `5B 22` | idle word `R[0x24] = 100` |
| `5B 23` | `R[0x1E] = 0`, `R[6] = 0`, `R[8] = 0` (M: reconnect finished / TX resumed) |
| `5B 31` | Pairing started: `R[0xF] = 0`, `R[0x19] = 0`, word `R[0x28] = 600`, then `0x43F8` (`[0x168] = 100`, `[0x154] = 0`, `R[4] = 1`, `R[5] = 0`) and `0x43B2`, which shows the **Pairing** screen (UI events `0x48`, `0x46`, emulated) |
| `5B 32` | Link up: `R[4] = 0`, `R[7] = 0`, `R[0xF] = 1`. In 2.4G it also arms the FF01 countdown. Then the idle reload `0x4380`. |
| `5B 33` | Link lost (mode != 0 only): host LED byte = 0, `R[7] = 1`, `R[0xF] = 0`, then `0x4380` |
| 34-byte `0x81` | Accepted **only in link mode 2 (2.4G)**. In BT it is dropped. After `0x5644` runs, `0x4380` follows unless the command is `0x20` or `0x0B`. |

**Bursts (H, emulated):**
* When the frame is 6, 9 or 12 bytes long, the parser looks at the first triple only and
  then shifts the buffer down by 3. It leaves frame-ready set, so it takes one triple per
  pass.
* A `61 0D 0A` is handled in any position.
* Every other triple needs the count to be exactly 3. A non-ACK triple is therefore applied
  **only if it is the last triple of the burst**; earlier ones are discarded.
* Emulated:
  * `5A 01 5B 5B 32 8D` gives link up, and the host LED byte stays unchanged.
  * `61 0D 0A 61 0D 0A 5A 01 5B` sets the host LED to 01.

### 2.6 State variables and transitions (M unless marked)

| Byte | Meaning |
|---|---|
| `R[0]` | TX ready (H) |
| `R[4]` | Pairing in progress. Set by `5B 31`, cleared by `5B 32`. M: drives the fast indicator blink. |
| `R[5]` | Set by the mode keys (`0x4B28`) and cleared by `5B 31`. M: "connecting after a mode change". |
| `R[6]` | Reconnecting (`5B 21` / `5B 23`) |
| `R[7]` | Link down (H): set by `5B 33`, cleared by any RX |
| `R[8]` | TX suspended (H, gate in `0x4448`) |
| `R[0xF]` | Link established and the first LED report seen |
| `0x200000EB` | Link flag used by the UI success test (H). Written by the link-up path. |

Sequence for a mode key, Fn+R to 2.4G (H, read in `0x2CD8`, UI part emulated):
1. `[0xEB] = 0`, hold counter `[0x2000006E] = 30`, link mode = 2, settings saved, `0xD0A`.
2. `A6 30` is queued. It is repeated `[0xF5] = 2` times, every 0.5 s.
3. `[0xE0] = 0`, then `0x4B28`, which sets `R[0x1A] = 250`, `R[0x14] = 0` and `R[5] = 1`.
4. Host LED byte = 0. If the home screen is shown, link icon event `0x0A` is queued.
5. `0x49F8` opens the "Linking" screen (state 8 sub 3).
6. The module answers `5B 32`, which sets the link flag and leads to Success. If no answer
   comes within 9 s, the Fail screen is shown.

### 2.7 Mode switching keys and `A6` command codes (H for codes, M for meanings)

| Key (Fn layer code) | Action |
|---|---|
| Fn+Q / Fn+W / Fn+E (`0xEA` / `0xEB` / `0xEC`) | BT, slot mask 1 / 2 / 4. Sends `A6 31` / `A6 32` / `A6 33`. |
| Fn+R (`0xF6`) | 2.4G, `A6 30` |
| USB entry in the chooser (`0x4A82`) | `A6 11` |
| same key held 3 s in BT (Q/W/E) or 2.4G (R) | `A6 51` pair request, through the 30 x 100 ms hold counter `[0x2000006E]` |
| code `0xDF` held 3 s | factory test (UI state 13, timer 0x2EE) |
| code `0xD2` | factory reset (blink routine `0xE50A`) |

The `A6` code builder is `0x4A9E`. It maps slot masks 1/2/4/8/0x10 to `0x31..0x35` and
uses `0x31` as the default.

| Code | Meaning |
|---|---|
| `0x11` | USB |
| `0x30` | 2.4G |
| `0x31..0x35` | BT slot 1..5 (only 3 slots have keys) |
| `0x51` | Pair. Also sent by state 8 when the Fn+Enter press timer expires. |
| `0x55` | BT mode when the idle countdown `0x20000100` reaches 5. M: "about to sleep". |
| `0x52` | Factory-reset blink, step 3 (`0xE53A`). M: "clear pairings". |
| `0x53` | Built at `0x4AE6`, which has no caller (dead) |
| `0x00` | Reconnect / wake while link down (2.3, prio 1) |

Other wireless main-loop items (`0x194`, M):
* In 2.4G with the link flag set, `AB A6 FE 02` is sent when the idle countdown reaches 2,
  and `AB A6 FF 01` on wake.
* A 2 ms block counts `[0x2000010C]` down and re-sends the link command for the current
  mode when it expires. The writer of `[0x2000010C]` was not found.

Indicator LEDs (the Q/W/E/R blink for pairing and reconnect) were **not traced** in this
round. Only the flags they most likely read (`R[4]`, `R[6]`, `R[0x1C]`, `[0x168]`) are
known. Confidence L for which LED blinks at what rate.

## 3. USB HID descriptors and reports (H, parsed from image `0x14398..`)

### 3.1 Device and configuration

* Device descriptor: `12 01 00 02`, class 0, EP0 max packet 64, VID `0x36B5`,
  PID `0x2BA7`, bcdDevice `0x0103`, strings "SONiX" / "ND75".
* Configuration: 4 interfaces, attributes `0xA0` (bus powered, remote wakeup), 100 mA.

| IF | Class / sub / proto | Report descriptor | Endpoints |
|---|---|---|---|
| 0 | 3 / 1 / 1 (boot keyboard) | 0x41 bytes, no report IDs: 8 modifier bits (E0..E7), 1 reserved byte, 5 LED outputs + 3 pad, **6-byte key array, usage 0..0xFF, logical max 255** | EP 0x81 IN, 64, interval 1 |
| 1 | 3 / 1 / **2 (boot mouse declared)** | 0x9E bytes, report IDs (below) | EP 0x82 IN, 64 |
| 2 | 3 / 0 / 0 | page `0xFF68` usage `0x61`: input 64 B (usage 0x62), output **4096 B** (usage 0x63) | EP 0x84 IN, EP 0x03 OUT |
| 3 | 3 / 0 / 0 | page `0xFF13` usage 1: 64-byte input / output / feature | EP 0x86 IN |

IF1 report IDs:

| ID | Collection | Layout after the ID byte |
|---|---|---|
| 3 | Consumer (0x0C/0x01) | one 16-bit usage, 0..0x33C |
| 2 | System control (0x01/0x80) | bits for usages 0x81..0x83, then 5 pad bits |
| 1 | Keyboard (0x01/0x06) | **bitmap of usages 0x00..0x77, 120 bits = 15 bytes; no modifier field** |
| 6 | Mouse (0x01/0x02, pointer 0x01/0x01 nested) | 5 buttons (only usages 1..3 declared) + 3 pad, X, Y, wheel signed 8-bit |
| 5 | Vendor page 0xFFFF | 3 bytes |

### 3.2 Who sends what (USB loop `0x2E4`, H)

| Flag | Endpoint | Bytes | Content |
|---|---|---|---|
| `[0x58]` | EP1 | 8 | boot report `0x20000099` (mods, 0, k1..k6) |
| `[0x5C]` | EP2 | 16 | `01` + 15-byte bitmap from `0x20001380` |
| `[0x5A]` | EP2 | 3 | ID 3 consumer (`0x20000074`) |
| `[0x5B]` | EP2 | 2 | ID 2 system (`0x20000070`) |
| `[0x59]` | EP2 | 5 | ID 6 mouse (`0x2000008C`); dx, dy and wheel are cleared afterwards |
| `[0x5D]` | EP2 | 4 | ID 5 vendor (`0x20000080`, [0]=5); only when none of the above is pending |
| `[0x31]` | EP4 | 64 | vendor reply `0x20001298` |

The first two rows are independent. Of the next four, only one is sent per pass, in the
order shown.

### 3.3 Report builder `0x2176` (H, read)

* The key code is `[0x46]`, the press flag `[0x49]`, the boot key count `[0x47]`.
* `E0..E7` set or clear a bit in the **boot** modifier byte only. The NKRO report never
  carries modifiers.
* `B0..CF` become consumer usages through the table at `0x14884`. `A8..AA` become system
  usages.
* Any other code goes into **the first 5 free slots** of the boot array, bytes 2..6.
  Byte 7 is always 0, and rollover (`01`) is never reported.
* The 6th and later keys go into the NKRO bitmap (byte `1 + code/8`, bit `code & 7`), but
  only if `code < 0x78`. A release clears the boot slot if the key is there, otherwise the
  bitmap bit.
* The boot path has no `< 0x78` check. A code from 0x78 to 0xA7 that no earlier stage
  catches (for example a key remapped to 0x7F..0x81, keyboard-page Mute / Vol+ / Vol-)
  lands in a boot slot as a raw usage (M).
* The type-2 shortcuts `0x3284` (`0x92..0x9A`, `0xAF`) write modifier bits straight into
  the boot byte.

### 3.4 Verdict on `desktop/nd75-protocol/src/input.rs`

What matches (H):
* `parse_boot`: 8 bytes, `[mods, 0, k1..k6]`. The firmware always leaves byte 1 at 0.
* `parse_report` with 16 bytes and `b[0] == 1` gives the NKRO bitmap. Usage `u` is at
  byte `u/8`, bit `u%8` after the ID, which matches `parse_bitmap`. Usages 0..3 are
  ignored, and the firmware never sets them.
* Modifiers only exist in the IF0 boot report, and the first 5 keys go there too. Because
  the watcher keeps one `Held` set per handle and takes the union, it sees modifiers plus
  every key. That is the correct way to read this firmware.
* The other IF1 reports (ID 2 = 2 bytes, ID 3 = 3, ID 5 = 4, ID 6 = 5) fall through to
  `None`.

Mismatches and risks:
1. **The whole boot report is dropped when any slot is above 0x77** (`input.rs:27`). The
   descriptor allows 0..0xFF, and the firmware can put codes 0x78..0xA7 in a slot (3.3,
   M). When that happens, the held modifiers and the other up-to-4 boot keys disappear
   from the tester for as long as that key is held. Suggested fix: skip such codes, or
   keep them, instead of rejecting the report. Confidence M that it can happen in
   practice; it needs a keymap entry with such a code. To settle it: assign a key to
   usage 0x80 and look at the IF0 report.
2. **Linux (hidapi 2.6.7, linux-native backend)**: enumeration lists one entry per
   collection, nested ones included, all with the same hidraw path. The filter
   `usage_page == 1 && usage != 2` therefore opens IF0 once and IF1 **three times**: for
   (1,0x80) system, (1,6) keyboard, and the nested pointer (1,1). Every fd gets every IF1
   report, so the union is still correct. This is harmless but wastes two handles and 20 ms
   of polling per loop (each `read_timeout` is 10 ms) (H for the enumeration, read in the
   crate source).
3. The `9 if b[0] == 0` branch never fires for this device. IF0 has no report IDs, and
   hidapi already strips the zero ID on Windows. It is harmless (M).
4. **Out of firmware scope, but it decides whether the tester works at all:**
   * On Windows the OS opens keyboard collections exclusively, so a read on IF0 or IF1
     fails. `run()` returns `None` on the first `Err`, which stops the watcher for every
     handle (M; general Windows HID behaviour, not tested here).
   * On macOS, reading keyboard collections needs Input Monitoring permission.
5. In 2.4G mode the keys come from the dongle, which has its own VID/PID. The watcher only
   matches the keyboard's PID, so it sees nothing over the radio. Even with the dongle
   matched, usages 0x70..0x77 never arrive, because the `A2` radio frame carries only 14
   bitmap bytes (2.3).

## 4. Screen, clock and time-set path

### 4.1 RTC chip and read path (H)

* The RTC is an I2C PCF8563-type chip at address `0xA2` / `0xA3`, read 7 bytes from
  register 2. `0x7CDC` reads it into `0x20002630`.
* For each field that changed, it converts BCD to binary into `0x200001C4..CA`: year +0,
  month +1, day +3, hours +4, minutes +5, seconds +6. It clamps the value, and, **only in
  UI state 1 (home)**, queues the draw event: `0x4E` s, `0x4D` min, `0x4C` h, `0x4B` day,
  `0x4A` month, `0x49` year.
* It runs on the 100 ms path, and once inside `DrawStatus`.

**Firmware bug (H):**
* The day field is never clamped. After storing the day, the code reloads the **hours**
  byte and clamps it to `0x1F` (`0x7D94..0x7D9C`).
* The other clamps are 59 / 59 / 23 / 12 / 99. So MAP_2's "31" for the day clamp is wrong.
* With a sane RTC this has no visible effect.

### 4.2 Clock drawing (H, emulated: `02_clock_roll_*.png`)

* Hours, minutes and seconds are big digits drawn with `DrawChar 0x12EAE`. The arguments
  are `(x, y, ch, fg, [sp] bg, [sp+4] size, [sp+8] transparent, [sp+0xC] half)`.
* Each tick runs a 4-step flip roll:
  * the event re-queues itself, with step counters at `[0x200001B0+0xB..0xD]`;
  * the new digit's top half is drawn at y=35;
  * then the half=1 variant is drawn at y=51.
* The colons are events `0x69` / `0x6A`, drawn at (83,35) / (35,35).
* The date is `2000+yy/mm/dd` at y=83.

### 4.3 Time set (H for the format, M for the radio buffer offset)

There are two entry points, and both copy six binary bytes and call `0x7ECA`:
* **USB**: `0x39DC` runs when bit 0 of `[0x2000003C]` is set. It requires
  `[0x20001302] == 0x5A`, then takes year, month, day, hour, minute and second from
  `0x20001303..08`. Those are payload bytes `[2] = 0x5A, [3..8]` of the host packet, so the
  packet lands at `0x200012EC + 0x14`. This matches `config.rs::time_sync_payload`
  (year-2000, month, day, hour, minute, second).
* **Radio** (`0x0C` command in the 2.4G config tunnel): `0x5904` requires
  `[buf+5] == 0x5A`, then takes `[buf+6..0x0B]`. The same payload is offset by 3 inside the
  34-byte frame. This matches `device.rs`, which only forwards payloads with `[2] = 0x5A`
  to `CMD_CLOCK`.

`0x7ECA` and `0x7E6E` convert to BCD (value/10 in the high nibble, value%10 in the low
nibble) into `0x200001CB..`. They fill the I2C buffer as `[0]` s, `[1]` min, `[2]` h,
`[3]` day, `[5]` month, `[6]` year and write 7 bytes to register 2 with `0x13DD4`.

Findings:
* **The weekday byte `[4]` is not written.** The value the app sends in `[10]` is ignored,
  and the RTC keeps the weekday from its last read. Nothing displays the weekday (H).
* There is no range check. A value of 100 or more gives a non-BCD nibble. Invalid dates
  (for example day 0 or month 13) reach the chip as they are (H).
* The century bit of the month register is never set or read (H).
* A second read routine, `0x7EF8` (read address `0xA3`, masks, then `0x7E08`), has no
  caller (dead). It reads year from `[7]`, past the 7 bytes it fetches.

### 4.4 Sleep and wake of the panel (H, read)

* `0x7C66` waits 50 ms, sends ST7789 `0x10` (SLPIN) and switches the backlight off
  (P0.16 cleared).
* Wake, `0x7C90`, sends `0x11` (SLPOUT) and switches the backlight on, unless
  `[0x200001E3]` is set.
* The panel RAM keeps its image, so nothing is redrawn on wake.

## 5. Open questions

| Question | Conf. now | What would settle it |
|---|---|---|
| Exact meaning of `A6 00`, `A6 55`, `A6 52` and the `5B 21/22/23` events | M | The radio-module firmware, or a UART capture between MCU and module (passive logic analyser on TX/RX, receive only) |
| Writers of `[0x200000AE]` (A5 frame) and of the link-command countdown `[0x2000010C]` | L / M | A full data-flow pass over the image, which `wfind`-style scanning did not find. It may be computed addresses. |
| Indicator LED patterns for pairing / reconnect / low battery | L | Trace the LED code that reads `R[4]`, `R[6]`, `R[0x1C]` and `[0x168]` (the 0x611C scan ISR) |
| Does factory reset (`0xD2` → `0xE50A` → `0x1DC0`) leave the keyboard in USB mode? `0x1DC0` rebuilds the settings pages from the ROM defaults at `0x7000` (link byte 0), and the sequence ends with `A6 11`. | M | Emulate `0xE50A` to the end with flash-write capture and read the RAM link mode afterwards |
| Can a boot slot really get a code from 0x78 to 0xA7 (input.rs item 1)? | M | Trace every caller of `0x2176` for code filtering, or check a remap on hardware |
| Whether the 34-byte radio clock frame offset is exactly +3 | M | Locate the 0x81 dispatcher's buffer base for command `0x0C` |
| Real look of every placeholder bitmap | n/a | Read the external SPI flash. Its contents are not in the updater. |

## 6. Suggested edits to other docs (not applied here)

1. `FIRMWARE_MAP_2.md` draw-event table, `0x0F` (and the other "fill dark `0x00F0`"
   rows): `FillRect 0x7B4A(colour, x0, y0, x1, y1)`. The fill is **black (0x0000)**;
   `0x00F0` is a coordinate, not a colour.
2. `FIRMWARE_MAP_2.md`: events `0x51..0x56` are the **linking animation frames** (BT
   0x51..53, 2.4G 0x54..56, 300 ms each), not a brightness bar.
3. `FIRMWARE_MAP_2.md` 6.4: the day clamp does not exist (bug, see 4.1). The write path is
   `0x7ECA` and does not write the weekday.
4. `FIRMWARE_COMPLETENESS.md` 4.10: `61 0D 0A` is the **ACK in both directions**, not a
   "sync". In 6, 9 and 12-byte bursts, only ACKs and the last triple are applied.
5. `FIRMWARE_COMPLETENESS.md` / MAP_2: `5B 31` starts **pairing** and shows the Pairing
   screen. It is not a reconnect.
6. `FIRMWARE_NOTES.md`: the boot report carries the **first 5** keys, not 6. Byte 7 is
   always 0. The NKRO bitmap over the radio (`A2`) carries 14 bytes, so usages 0x70..0x77
   are lost in 2.4G and BT.
7. `FIRMWARE_COMPLETENESS.md`: 34-byte `0x81` config frames are only accepted in 2.4G
   mode. In BT they are dropped by the MCU parser, which explains why config over BT does
   not work.
8. Notes that say factory reset "keeps the connection mode": this looks wrong (section 5,
   M). Mark it as unconfirmed.
9. `tools/fw/README.md`: add `ui_emu.py` (screens to PNG) and `link_trace.py` (UART frame
   check) with the usage lines from section 0.
