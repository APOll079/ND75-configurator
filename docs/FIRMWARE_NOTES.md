# ND75 ISO firmware (SN32F290, V1.01) – static RE findings

Source: `ND75_PCB_Firmware_ISO-HFD80CP100-1.14_V1.01_20240814_0x611B.exe`
(Sonix ISP updater; the firmware is an unencrypted Intel HEX inside an
embedded ZIP, resource RCDATA 4011). The firmware itself is not in this repo.
Read only: nothing here was run on a keyboard.

Static analysis only (capstone + hand tracing). Nothing was run on or sent to a device.
Address notation: `0xNNNN` = code address in fw.bin. RAM = SN32 SRAM `0x2000xxxx`.
Confidence: H = traced end to end, M = traced but one link inferred, L = plausible reading only.

## 0. How the HID command engine works (needed to read the rest)

* Feature report buffer = 64 bytes at RAM `0x20001300` (struct `0x200012ec`, `+0x14` = byte 0).
  `0x200012ec+0` is the host LED output byte (Num/Caps/Scroll bits).
* **State 0** (`0x3fd6`): a SET_REPORT with byte0 == 0x04 calls the *begin handler* `0x3e8a(opcode, count)`.
  Return 1 => reply byte `[3]=0x01` (ACK), else `[3]=0xFF` (NACK). Unknown opcodes (incl. 0x01, 0xF4) => NACK.
  **For writes the begin handler erases the flash page immediately** (0x11→0x9400, 0x27→0xAC00, 0x13→0x9800, 0x23→0x9C00, 0x17→0x9000). An aborted write leaves an erased (0xFF) page.
* The **GET_REPORT after the opcode packet** returns the ACK and triggers the 2nd dispatcher (`0x4040`), which sets a state
  (`0x200000b0`: 1 = read flash, 2 = write flash, 3 = wait for END, 4 = discard one packet, 5 = screen/ext-flash upload, 6 = config) and a packet counter.
  Consequence: a data packet sent *before* the ACK has been read is parsed as a (non-0x04) command and dropped.
* Read data comes from **raw flash, 16 words per GET** (`0x3d28`), so the data packets are byte-for-byte the flash page.
* Write data packets are programmed 64 B each straight to `base + 64*n` (`0x3c22`), erasing a 1 KB page whenever the destination is 1 KB-aligned.
* **END `04 02`** is only valid in state 3 (`0x3b28`). Reply: `[3]=1`, `[4..7]` = 32-bit LE sum of all data bytes moved in the transaction. In state 0 it NACKs (harmless).
* A state that is not finished is reset by a timeout (`0x4316`, ~2000 loop ticks).
* Magic: keymap pages carry a validity word `0x55AA0000` at page+0x23C (= the host's `AA 55` at bytes 62/63 of packet 9). If it does not match, `0x24de` falls back to the built-in default (H, `0x24f0..0x2556`).

## 1. 0x22 / 0x23 – per-key RGB map (flash 0x9C00)  [H layout, M mode selection]

* Request: `04 18`, `04 23` with `[8]=9` (write) / `04 22` `[8]=9` (read, count check `0x4168`: field must be <= 9). Then 9 data packets, `04 02`.
* **9 packets x 64 B = 576 B = 144 slots x 4 bytes.** Per slot `i` (slot = packet*16 + index, same slot numbering as the keymap pages):
  `[i*4+0] = i` (must equal the slot number, else the slot is ignored and shows black), `[+1]=R`, `[+2]=G`, `[+3]=B` (0..255).
  Erased/0x00 pages = all slots disabled.
* Evidence: loader `0xc4e6..0xc520` and `0xcba6..0xcbe2`: `for i<0x90: w = *(0x9C00 + 4*i); if (uint8)w == i { R[pos]=w>>8, G[pos]=w>>16, B[pos]=w>>24; lit[pos]=0xFF } else lit[pos]=0`, with `pos = ROM[0x1511c + i]` (144-byte slot→LED table; value 108 = no LED). RGB order confirmed by the palette at `0x1493a` (entry 0 = `ff 00 00` red) feeding the same three tables via `0xb01c`.
  Valid slots (table != 108): row0: 1..13 | row1: 3..15 | row2: 5..15 | row3: 0,1,7..15 | row4: 0..3,9..15 | row5: 0..5,11..15 | row6: 0,2..7,14,15 | row7: 4,6,7,9. (Exact table at fw `0x1511c`.)
* **Mode that uses it:** internal LED mode index 20 (`0xcb14` init, `0xc4a4` per-frame; dispatch switch `0xd9c4`, effect-id switch `0xdbcc`). Index 20 is selected from the RGB state (0x13) when **byte[0] == 0x00 or 0x80** (`0x3b8e..0x3c1c`: `[0x20000146] = 0x14`) and `[0x20000144]==0xFF`. Byte[0] = 1..19 selects modes 0..18; byte[0] = 20 (the bundle's "mode 19 = LED off") is *rejected* by `0x3b9c` (the old state stays). So the bundle's "all-zero packet = off" is actually "per-key map mode" – with an empty map it looks like off. (M: traced the data path, never saw it on hardware.)
* Brightness/speed from the RGB state apply as usual (not checked in detail). After rewriting 0x9C00 re-send the 0x13 RGB state (byte0=0) to be sure the engine re-renders (L: dirty flag not traced).
* Safety: writes flash (erases 0x9C00 page first). **Safe to try** after a read (0x22) round trip; nothing else lives in that page.

## 2. 0x16 / 0x17 – settings page (flash 0x9000, 1 packet)  [M/L]

* Read `04 16` `[8]=1` (count <= 1); write `04 17` `[8]=1`, 1 packet. Page layout = 64 bytes, `[62],[63]=AA 55`. Factory content: all zero except `[6]=2`, `[8]=2`.
* Applied **immediately after the packet is written** (`0x3c6c..0x3cc8`) and at boot (`0xb0f4`, UART path `0x57e8`):
  * `[6]` -> `0x200000ee` = **idle/sleep timeout preset** (H for the table, M for the "sleep" meaning): `0x4380`: 0 = idle countdown disabled (the countdown in `0x1d6`/`0x84a` only runs while it is non-zero), 1 -> 600 units, 2 (default; any value >=4 is forced to 2) -> 3000, 3 -> 18000 units (countdown `0x20000100`, unit not measured – if one unit is 100 ms: 1 min / 5 min / 30 min).
  * `[8]` -> `0x20000051` = **key debounce preset** (M): scan routine `0x372a`: 1 -> 2, 2 or 0 -> 3 (default), 3 -> 7, 4 -> 10, 5 -> 14 scan counts.
  * `[5]` -> `0x200000b7` (M/L): when non-zero the second keymap layer (0xAC00) is chosen by toggle flag `0x200000d8` instead of the Fn-held flag `0x20000048` (`0x24de`, also `0xb334`, `0xb5ec`). I.e. Fn-lock/alt-layer behaviour. Meaning for the user unconfirmed.
  * `[4]` bit0 -> bit0 of `0x2000004f` (L; per-connection-mode bitmask tested against `1<<[0x2000004c]` at `0xb520` and shown as indicator 3 via `0x10764`). Plausibly "Win-key lock"; unconfirmed.
  * `[0..4]` bit fields are folded into one flag byte `0x200000b1` (formula at `0x3c76..0x3c90`, compiler-flattened bitfields). Bit5 of it suppresses key 0x2B (Tab) and bit6 key 0x3D (F4) while `[0x2000004e]` is non-zero (`0x3258..0x3282`) – looks like "Alt+Tab / Alt+F4 lock" (L).
* Safe-to-try: read (0x16) = read-only. Write = flash write; the page is tiny and the factory page is known, so rewriting a modified copy of a *read-back* page is low risk. Do not poke unknown bytes.

## 3. 0x14 / 0x15 – macros  [H]

* `0x14` (read): begin count check `<= 0x30`, then **raw flash 0xA000..**, `field` packets of 64 B, same bytes 0x15 wrote. So **macros ARE readable**: `04 18, 04 14 [8]=N (N<=48), GET ack, N x GET`. (Note: the old note "no read command" is wrong for this firmware, M: handler `0x419c` / state 1 reader; I did not verify against a device.)
* `0x15` (write, `04 19` begin first): count check `<= 0x31` (49). Packets are programmed to `0xA000 + 64*n`; 1 KB pages 0xA000/0xA400/0xA800 are erased as the stream crosses them (no erase at begin).
* Format confirmed by the consumer (`0x2420..0x2440`, `0x266e..0x267c`, macro runner `0x22f6..`):
  * Key slot `[6, idx, runmode, count]` -> `macro_ptr = 0xA000 + *(uint32*)(0xA000 + 4*idx)`; table = 4-byte LE offsets from the start of the area (first macro at byte 400 ⇒ 100 entries).
  * Per macro: header word (`[steps*2 ...]`), then 8-byte events; event byte `[3]` bit7 = press(1)/release(0), bits4-6 = type (0x10/0x20/0x30 are the cases dispatched at `0x236c..0x2376`), `[2]` = usage, `[4]` = delay (10 ms units), matching the bundle.
* **Hazard:** a 49th packet (count 49) would be written at 0xAC00 = the Fn keymap and would erase that page. Never send more than 48 packets (M: from `0x3c40..0x3c4c`, dest not bounded).
* Safe-to-try: 0x14 read-only. 0x15 write overwrites all macros.

## 4. 0x28 – config  [H that only the clock is implemented; see caveat]

* Begin `0x3fce`: always ACK (no count check). 2nd dispatcher `0x415c -> 0x42bc`: state 6 with the counter = packet field `[8]` (the app sends 1).
* State 6 handler `0x39dc..0x3a32` processes the next SET packet **only if `byte[2] == 0x5A`**. Nothing else in the HID path reads `[3]`, `[4]`, `[5]`.
  Therefore packets with `[3]=0x10 (sleep) / 0x20 (Win/Mac) / 0x30 (Win lock)` are ACKed and then **ignored by this firmware version** (H for HID path; I also searched every `cmp #0x10/#0x20/#0x30` – the only hits are in the macro runner). If the app seems to "work" for these, it is not via this code. The UART twin of the handler (`0x5904`) is also clock-only. Real sleep/debounce/lock-ish settings live in 0x16/0x17 (section 2).
* **Time sync** (exactly what the firmware does, `0x39f4..0x3a1e` -> `0x7eca` -> `0x7e6e`):
  data packet `[2]=0x5A` (`[0]`,`[1]` ignored; the bundle sends 00 01), `[3]`=year **2-digit decimal** (0..99, i.e. year-2000), `[4]`=month 1..12, `[5]`=day, `[6]`=hour 0..23, `[7]`=minute, `[8]`=second. **Plain binary, NOT BCD, no checksum**; firmware converts to BCD itself (div by 10, `0x7e6e`). `[10]` weekday is NOT read at all (the RTC weekday register is never written). Values are clamped (y<=99, m<=12, d<=31, H<=23, M/S<=59) only on the read-back path.
  Then it bit-bangs I2C to an RTC at address **0xA2/0xA3 (PCF8563/HYM8563 compatible)**, 7 bytes from register 2 (sec,min,hour,day,wd,month,year; `0x13dd4`), sets `0x200001d9=1` and redraws (`0x10148`).
  So the app's packet layout matches the firmware. Hypotheses for "never updates", in order of likelihood (all L, none provable statically): (a) the board/ISO PCB has no RTC fitted or it is on a different address, (b) the screen only shows the clock in some UI modes, (c) the data packet must come *after* the GET of the `04 28` ACK and must not be overwritten by the next SET before the main loop consumed it (the handler reads the live buffer): give it >=20-50 ms before `04 02`, and read the reply of the data packet like the bundle does.
* Not found anywhere in the firmware: brightness, screen sleep, language, built-in screen mode, polling rate, NKRO toggle commands. Polling interval is fixed by the descriptors (`bInterval=1` on all interrupt EPs at `0x14390..`), NKRO is a fixed report (Report ID 1, 120-bit bitmap) in the descriptor. The screen UI strings in the image are only "Mode, Link, USB Cable!, Success!, Fail!!!, 2.4G, Linking, Pairing, LOADING %, Colour NG!!!" (no language table).

## 5. 0x05 and 0xF0  [H]

* `04 05 [8]=2` -> ACK, then 2 data packets = **raw flash 0x8F80 / 0x8FC0** (static, part of the firmware image). Packet 1: `[0..1]=40 30`, `[4..5]=b5 36` (VID 0x36B5), `[6..7]=a7 2b` (PID 0x2BA7), `[8]=01`, `[9]=01` (-> "V11" by the bundle formula), `[10..11]=ff ff`, rest 0. Packet 2 all zero. **No battery, no connection mode, no serial number.** (USB descriptor: bcdDevice 0x0101, strings "SONiX"/"ND75" at `0x14538`.)
* `04 F0`: **not a serial query.** Begin handler `0x3f8a` calls `0xdeee` = *save runtime state to flash page 0x8000* (magic 0xA5, mode idx, profile, speed, brightness, screen/mode vars…) and returns ACK `[3]=1` only; no data follows. Harmless (one flash page write). Do not follow it with `04 02`.

## 6. Other opcodes

| op | what it does (evidence) | class |
|---|---|---|
| 0x18 / 0x19 | begin (clears/sets bit6 of `0x200000b5`; 0x19 = macro-mode flag). `0x3f76/0x3f80` | safe |
| 0x01 | not handled -> NACK (`[3]=0xFF`) | safe |
| 0x20 | **Live per-LED colour write, RAM only (not flash).** Begin arms a ~50-tick window (`0x200000b4=0x32`), 2nd dispatcher `0x41fc` sets `0x200000b2=1`; USB ISR (`0x19d2..0x1a14`) then decodes each data packet as 16 x `[slot, A, B, C]` straight into the LED PWM tables `0x2000179c/0x200018c2/0x200019e8` (uint16 per LED, index `ROM[0x1511c+slot]`; A,B,C presumably R,G,B). Counter `[8]` = packets. **Hazards:** if the window expires (`0x642..0x656`) before the packets arrive, `0x3c22` takes the *flash write path* with a stale base address; slot bytes >= 144 index past the ROM table. L (inferred from code, unverified) | **DANGEROUS-ish / unverified – avoid** |
| 0x38 | `0x4212`: state 5 = **write to external SPI flash starting at 0x000000** (4 KB chunks received on the FF68 interface, 4 KB sector erase + 256 B page programs `0x6ed0`, "LOADING %" progress), after shutting peripherals (`0x13764,0x13782,0x60c0,0x386c,0x39b0` – the same chain used for deep sleep at `0x240`), then `0xdeee`, redraw `0x10148`, re-init `0x1368e`. Not a reset. Looks like resource/boot-image upload | **DANGEROUS** (erases screen assets in ext. flash) |
| 0x72 | same as 0x38 but destination **0x740000** (`0x4280`), then shows the image (`0x10730`, pixel data at 0x740100 ⇒ the 256-byte header the spec describes). Chunk-ack is a 64 B input report on EP4: `01 5A 02 00...` (`0x3afa`) | writes ext. flash (official feature) |
| 0xAB | begin ACK; state 4 accepts one SET packet and discards it (`0x3b12`) | safe no-op |
| 0xE0 | begin ACK only; 2nd dispatcher ignores it | safe no-op |
| 0xF0 | save state to flash 0x8000 (see 5) | writes 1 flash page |
| 0xF1, F2, F3 | begin ACK only | safe no-op |
| 0xF4 | NACK | safe |
| **0xF5** | **Live LED read-back** (RAM): `04 F5 [8]=N`, ACK, N packets x 16 entries `[slot#, A, B, C]` where entries are listed by sequence number (`0x3d4c..0x3d80`, low byte of the uint16 tables). Read-only. L for "A,B,C = RGB" | read-only |
| **0xF6** | **Battery bucket in the ACK:** ACK reply byte `[3]=1`, **`[4]` = battery level 0..5** (`0x3fc2` copies `0x200000ec`). `0x4a38` maps battery % to the bucket: >95→5, >75→4, >50→3, >25→2, >5→1, else 0. % itself is `0x200000ed` (ADC conversion `0x135ee`, every ~300 ticks), not exposed over HID. No END needed (do not send `04 02`). M (never seen the ADC source; wired/charging behaviour unknown) | read-only |
| **magic report** | **ROM bootloader entry.** Any SET_REPORT whose first 8 bytes are `AA 42 89 5A FF 71 62 CC` (LE words 0x5A8942AA, 0xCC6271FF) at `0x18bc..0x1900`: clears 256 B of USB SRAM, stops peripherals, then `0x14c` jumps to `0x1FFF0300` (SN32 ROM ISP). | **DANGEROUS – never send** |

Other flash pages seen: 0x8000 user state (magic 0xA5, written by `0xdeee`; rebuilt from 0x7000/0x7400 by `0x1dc0` if magic missing), 0x8F80 device info (static), 0x7000/0x8400/0xB000+ code/data.

## 7. Wireless  [H that a radio module exists; M for the protocol]

* The MCU talks to a **separate radio module over a UART** (regs `0x40054000`, init `0x13b7e`, divisor 0x1A ≈ 115200 8N1 at 48 MHz – M). There is no radio code in this image.
* **MCU → module frames** (`0x4448..0x4770`, tx `0x13bde`, byte-sum checksum, header 0xA1..0xAB): 0xA1 = 8-byte boot-keyboard report, 0xA2 = 14-byte NKRO bitmap, 0xA3 = consumer (2 B), 0xA4 = system (1 B), 0xA5/0xA6/0xA7 = 1-byte state values (`[0x200000dc+0x20+1]`, `[0x200000dc+0x11]`, flag), 0xA8 = mouse (5 B), 0xA9 = **device name string (`"ND75"` at 0x148C8)**, 0xAB = vendor report 5; plus `61 0D 0A` ("a\r\n") ping; reply frames `0x91 + 32 B + sum` to a module command.
* **Module → MCU** (`0x4818..0x4a30`): 3-byte frames `5A/5B/5C xx chk` (0x5A: host LED byte into `0x200012ec`; 0x5B 0x21/0x22/0x23/0x31/0x32/0x33 = link/pair/disconnect events driving the on-screen "Linking/Pairing/Mode" UI; `5B 43 9E`, `5B 42 9D`), and **33-byte `0x81` config frames** (checksum = byte sum) handled at `0x5644..0x5b9c` whose commands mirror the USB ones (cmd 2 read 0x8F80, 3 -> 0x9400, 5 -> 0x9800 RGB, 7/9/0xB/0xC/0xD/0xF/0x1F/0x10/0x12/0x14/0x20/0x7F/0x8x = other pages incl. 0xA000, 0xAC00, 0x9C00, time `5A`). So the wireless side has its own host-config path, not reachable from the USB HID interface.
* **Mode switching** (USB / BT1-3 / 2.4G) is done by key chords (`0x2de0..0x2fb6`, state `0x200000de/df`); **there is no HID opcode** that switches mode, reports the paired slot, or reports connection state. Battery: only the bucket via `04 F6` (see above).

## 8. Reports the keyboard sends by itself  [H, from descriptors at 0x143A0..0x14537 and the senders `0x37a..0x428`]

Composite device, 4 interfaces, all interrupt IN with `bInterval=1`:

| IF | EP | report | format |
|---|---|---|---|
| 0 | 0x81 | boot keyboard (no ID) | 8 B: mods, 0, 6 keys. LED out 5 bits |
| 1 | 0x82 | ID 1 NKRO keyboard | 16 B: `01` + 15 B bitmap of usages 0x00-0x77 |
| 1 | 0x82 | ID 2 system control | 2 B: `02 bits(Power,Sleep,Wake)` |
| 1 | 0x82 | ID 3 consumer | 3 B: `03 lo hi` |
| 1 | 0x82 | ID 6 mouse | 5 B: `06 buttons(5) dx dy wheel` (keymap type 0x01 mouse) |
| 1 | 0x82 | ID 5 vendor (page 0xFFFF) | 4 B `05 A6 FF 01`-style status, sent once after a counter expires (`0x1b0..0x1c4`) – meaning unknown, L |
| 2 | 0x84 IN / 0x03 OUT | FF68/61 screen channel | IN 64 B: after each 4096 B chunk the keyboard sends `01 5A 02 00...`; OUT 4096 B chunks (usage 0x63) |
| 3 | 0x86 IN | FF13/01 vendor config | declares 64 B input (usage 2), 64 B output (usage 3), 64 B feature. **The firmware never queues an input report on EP6** (the only senders of `0xa90` use EP1, EP2, EP4) |

* So there are **no `r[0]==0x14` knob reports** and no `r[0]==0x12` / `0x01` reports in this firmware – that bundle code is leftover from another (VIA-style) product. The ND75 has no knob in this image's report set (key presses of the knob would arrive as normal key/consumer reports).
* All config traffic is SET/GET_REPORT *feature* on the control pipe (feature report ID 0, 64 B), as the bundle does.

## Summary of risks (do NOT send)

1. Magic `AA 42 89 5A FF 71 62 CC ...` -> ROM bootloader.
2. `0x38` (and any unintended `0x72`) -> erases/writes external SPI flash.
3. `0x15` with > 48 packets -> erases the Fn keymap page (0xAC00).
4. `0x20` (live LED) – timing hazard that can fall into the flash-write path.
5. Any write opcode erases its page at *begin*: always send the full data (and `04 02`); keep a backup of the read-back pages 0x10/0x26/0x12/0x22/0x16/0x14 first.

## Confirmed on the owner's ISO keyboard (read-only dump, 2026-12-18)

All five reads ACKed and returned the expected packet counts.

* `0x05`: `40 30 00 00 b5 36 a7 2b 00 01 ff ff`, rest 0, as predicted (`[8]=00 [9]=01`).
* `0x12`: `01 ff ff ff 00 00 00 00 00 05 05 00 00 00 aa 55` = Static, white, no rainbow, brightness 5, speed 5. Reading the lighting state works.
* `0x14`: 48 packets, all zero (no macros stored).
* `0x16`: `00 01 00 00 00 00 02 00 02 …` with `aa 55` at 62/63. `[6]=2` and `[8]=2` match the factory defaults found in the code; `[1]=01` is set (meaning not known yet). The owner's keyboard is in Windows mode with no key locks, so `[1]` is neither of those.
* `0x22`: 9 packets, all zero (no per-key colours stored).

## Checked again by hand (main session)

* 0x28 data handler `0x39dc`: acts only when byte `[2]` (`0x200012ec+0x16`) is `0x5A`; then copies `[3..8]` into the clock. The only code that reads byte `[3]` of the feature buffer is this handler. So the app's sleep (`[3]=0x10`), Win/Mac (`0x20`) and Win lock (`0x30`) packets do nothing on this firmware. The official tool never sends them; the format came from upstream.
* RGB "Off": the app sends an all-zero state packet (byte0 = 0), which the firmware accepts as the per-key map mode (`0x3b9c`). With an empty 0x9C00 map that is dark. If per-key colours are ever written, "Off" would show them instead.

## Per-key RGB and sleep (from a subagent's static RE, not re-checked by hand)

* LED slot table at `0x1511c`: 83 slots, `[slot,R,G,B]` pages via 0x22/0x23.
  Slot 107 (the ISO `#` key in the official layout) has no LED entry; slot
  67 does and no ISO key claims it, so the app maps `#` to slot 67 as a
  guess. Slot 111 is the ISO `<` key's LED (LED 85, between Left Shift
  and Z; the app colours it). Slot 110 (LED 75) probably belongs to `#`, not 67
  (untested). Slots 95, 96, 110 are preserved, unedited, on write.
* LED brightness: output stage `0xb164` multiplies every LED by a level
  from the table at `0x151ac` (`00 30 60 90 c0 ff ff ff`), indexed
  unclamped by settings-page byte `[9]`. `[9]=0` is dark in every mode,
  per-key included — this is why the app's "Off" now writes Static, black,
  `[9]=0` instead of relying on an empty per-key map.
* Sleep: settings-page byte `[6]` (write handler `0x4380`) is a 0/1/2/3
  preset; 1/2/3 set a countdown of 600/3000/18000 "counts". One count is
  20 SysTick ticks; reload is 23999. The clock feeding SysTick was not
  established — 48 MHz gives 10 ms/count (6 s / 30 s / 3 min), 24 MHz gives
  20 ms/count (12 s / 60 s / 6 min). Because this is unconfirmed, the
  Settings UI labels the row "Off / 1 / 2 / 3", not minutes. Which
  conditions pause the countdown (e.g. USB power) wasn't checked.

## Checked again by hand, round 2 (main session)

* **Per-key `#` slot mapping, confirmed (was a guess):** dumped the ROM
  slot→LED table at `0x1511c` directly. Slot 107 (the ISO `#` key's slot in
  `nd75-data`) is not in the table (value 108 = no LED). Slot 67 is
  (LED index 55). Cross-checked against `nd75-data/src/layout.rs`: slot 67
  (page 4, pn 3) is the **ANSI-only backslash key** — in the ISO layout
  that physical position is replaced by the top of ISO Enter (slot
  page 5, pn 5), so slot 67 is never a real ISO key's own slot. Mapping
  `#` to LED index 67 for writes is therefore safe against the ISO
  layout: it can't collide with another ISO key's own colour. (H for both
  halves now; still doesn't prove 67 is the *physically correct* LED under
  the `#` key — that needs the key matrix/silkscreen or a hardware test.)
* **Sleep timer clock, narrowed down:** traced the actual SysTick init at
  `0x6f58`: base `0xE000E000`, `LOAD=23999`, `CTRL=7` (`ENABLE|TICKINT|
  CLKSOURCE`), so **CLKSOURCE=1 = the raw core clock, not divided by 8**
  (this was assumed, not checked, before). So one SysTick tick is exactly
  24000 core-clock cycles, whatever the core clock is. The UART init at
  `0x13b7e` writes divisor `0x1A` (26) for 115200 baud 8N1; the standard
  `PCLK/(16*baud)` family of formulas puts PCLK at ~48 MHz for that
  divisor, not 24 MHz. Taking core clock = PCLK = 48 MHz (M, not traced to
  an actual oscillator/PLL register): one tick = 0.5 ms, one sleep "count"
  (20 ticks) = 10 ms, so presets 1/2/3 (600/3000/18000 counts) are
  **6 s / 30 s / 3 min**. Still not H confidence (the actual clock source
  select/PLL register was not found), but this is the better-supported of
  the two readings in the previous note, not a coin flip.
* **Settings-page `[1]` (0x01 on the owner's keyboard), narrowed but not
  solved:** confirmed it does feed the same bit-packed flag byte at
  `0x200000b1` as `[4]`/`[5]` (the formula at `0x3c76..0x3c90`): plugging in
  the owner's page bytes (`00 01 00 00 00`) through that formula gives
  flag byte `0x10` (bit 4 set) — i.e. `[1]`'s only bit (bit 0) lands on
  **bit 4** of `0x200000b1`. The only two places that read `0x200000b1`
  directly (`0x3258`/Tab lock and the UART-side twin at `0x57fa`, which
  only *writes* it) test bits 5 and 6 (Alt+Tab / Alt+F4 suppression,
  already documented), not bit 4. Did not find a bit-4 reader within the
  time spent; it may be read via a register that already holds
  `0x200000b0` from much earlier in some other function, which a
  straight-line search doesn't catch. Still unknown what `[1]` does.
* **`[4]`/`[5]` bit sources for the indicator register, not advanced:**
  re-found the indicator-bit code at `0xb520` (`[r4+0x30]`, likely feeding
  the on-screen indicator 3 per the old note), but ran out of budget
  tracing which settings-page byte feeds the `r2` value it tests. No
  change from the previous L-confidence note.

## Settings page bytes [1]-[5] (round 3, subagent static RE; spot-checked only partly)

Page 0x9000 is read and written by opcodes 0x16/0x17. Confidence H for the code
path, M where marked. Full trace was in the agent's scratch notes.

Bytes [0..4] are folded into RAM byte 0x200000b1 (with 0/1 values: [0] bits 0-3,
[1] bit 4, [2] bit 5, [3] bit 6, [4] bit 7). Its only reader is the key handler at
0x3258, which tests bits 5 and 6.

| Byte | Effect |
|---|---|
| [1] | Nothing. The owner's `01` is a dead field. Writing 2 or 4 would set bit 5/6, so don't. |
| [2] | Block Alt+Tab (bit 5). |
| [3] | Block Alt+F4 (bit 6). |
| [4] bit 0 | Win-key lock: drops Left Win, Right Win and Menu. Only while OS mode (0x2000004c) is Windows. Persistence M: boot state comes from a separate flash page at 0x800e. |
| [5] | Latching Fn: keycode 0xAF toggles a latch (0x200000d8) that the keymap lookup at 0x24de uses. LED 0x73 blinks while latched (M). |

[2] and [3] are not loaded at boot (boot code reads only [5], [6], [8]), so they
last only until power-off unless the radio module re-sends settings. [0] bits 5/6
would trigger the same blocks; leave [0] at 0.

Hardware test, one byte at a time: read page with 0x16, change one byte, write with
0x17 (other 63 bytes and the AA 55 terminator unchanged), read back, restore the
same way. Back up first (Keymap, Save config).

## Fn-layer built-ins (subagent static RE; full notes were in its scratch file)

The built-ins cannot be assigned to other keys (H). The ROM scancode table at
0x146d4 gives each position a code; with Fn held, 0x2fea swaps it for the Fn byte
from a ROM table (0x1477c, 0x147c0, 0x14804, 0x1483a by layout). Handlers 0x2cd8
and 0x2798 act on those codes before the flash keymap (0x24de) is consulted, and a
flash type-2 entry writes its code after both have run. So flash entries on
built-in positions are dead, and no base-layer code equals a built-in code.

Codes by Fn position (values H, names M): EA/EB/EC = BT1/2/3 (Fn+Q/W/E), F6 = 2.4G
(Fn+R), F5 = USB (Fn+T), D2 = Reset (long press), D3 = RGB effect (PgUp), DA =
colour (PgDn), D4/D5 = brightness, D7/D6 = speed (arrows), D1 = Win lock toggle,
DF on the ISO "#" key (L). The firmware has only three BT slots; the app's BT4/BT5
labels probably are 2.4G and USB (M).

Entry types: 1 mouse, 2 keyboard, 3 consumer, 5 vendor report, 6 macro, 8+ swallowed;
type 0 or a bad validity word keeps the ROM code.
