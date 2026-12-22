# ND75 ISO firmware (SN32F290, V1.03) – static RE findings

Source: `ND75_PCB_Firmware_ISO-HFD80CP100-1.14_V1.01_20240814_0x611B.exe`
(Sonix ISP updater; the firmware is an unencrypted Intel HEX inside an
embedded ZIP, resource RCDATA 4011). The firmware itself is not in this repo.
Read only: nothing here was run on a keyboard.

Static analysis only (capstone + hand tracing). Nothing was run on or sent to a device.
Address notation: `0xNNNN` = code address in fw.bin. RAM = SN32 SRAM `0x2000xxxx`.
Confidence: H = traced end to end, M = traced but one link inferred, L = plausible reading only.

Later work and corrections: `docs/FIRMWARE_MAP.md` (function-level map of V1.03;
section 18 lists what it corrects here) and the rounds from 10 onwards at the
end of this file. Where an older paragraph below disagrees with those, the
newer text wins; the clearest cases are marked "Superseded".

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
* **Bluetooth config does not work with the current Windows driver** (owner's report, 2026-12-20, not traced in the driver). Only the 2.4G dongle path is known to carry configuration.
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
  and Z; the app colours it; confirmed on hardware). Slot 110 (LED 75) probably belongs to `#`, not 67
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
  **Superseded (rounds 11 to 12 and `FIRMWARE_MAP.md` section 18):** the clock is
  48 MHz and one count is 100 ms, so presets 1/2/3 are 1, 5 and 30 minutes
  (confirmed on hardware: the idle report came 59.8 s after a key press with
  preset 1). The "6 s / 30 s / 3 min" readings here and below are wrong.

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
  **Superseded:** see the note above; one count is 100 ms, not 10 ms.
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
| [2] | Block Alt+Tab (bit 5). Confirmed on hardware. |
| [3] | Block Alt+F4 (bit 6). Confirmed on hardware, same test. |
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

## Command engine, transactions and the keymap bypass (round 4, subagent static RE; full notes in its scratch file)

* RAM byte `0x200000b5` bit 6 (set by `04 19`, cleared by `04 18`) has one reader: the key handler at `0x3248`. While set it skips the flash keymap lookup (`0x24de`), so every key uses its ROM default (factory layout, both layers, all entry types). It does not drop or delay keys. It is also zeroed by the next GET that reads an ACK, by a NACKed begin, and by the END ACK. Normal lifetime is one USB round trip. Only `write_macros` sends `04 19`. H for the code, M that nothing else sets it.
* Commit: a write's begin erases the target page, then every data packet is programmed on arrival (`base + 64*n`). END writes nothing and ignores `[8]`; it only replies with ACK and a byte sum.
* In the data phase any packet is stored as page data, including an early `04 02` or a new `04 xx`. A page cut short that way lacks its validity word, so that layer falls back to the ROM defaults (factory keys) until it is written again. There is no rollback.
* The state-machine timeout (about 2 s, M) resets to idle without touching flash. The app waits it out (4.5 s) before the next begin after a failure that came after the ACK, then retries the page.
* Reads end in a state that needs END; the next begin is NACKed until END or the timeout.
* A write right after opcode `0x20` can be silently skipped (live-LED flag). The app never sends `0x20`.

## Fn layer, wireless, battery, screen, macros (round 4, subagent static RE; notes in its scratch file c_misc.md)

* Key path: Fn swap `0x2fea`, mode/BT keys `0x2cd8`, LED/screen keys `0x2798`, then the flash keymap `0x24de`. The built-ins come from a ROM table at `0x1477c` (variants `0x147c0`, `0x14804`, `0x1483a` by OS mode `0x2000004c`), so flash entries on those positions are dead. Built-ins: Fn+Q/W/E BT slots 1-3, Fn+R 2.4G, Fn+T "USB cable" screen only, Fn+Esc lighting reset (long press), Fn+LGui Win lock (OS mode 0/2), Fn+PgUp effect, Fn+PgDn colour, Fn+Up/Down brightness, Fn+Left/Right speed, Fn+,/./; second light state (unknown), Fn+-/=/Enter on-screen menu navigation.
* Post-keymap codes (H on code flow, never tried on hardware): a type-2 entry with usage 0x92-0x99 gives Alt+Tab, Alt+Esc, Win+E, Win+Tab, Win+Q, Ctrl+Up; 0xAF is the Fn latch; 0xB0-0xCF are consumer usages via the ROM table at `0x14880` (incl. brightness up/down 0xCE/0xCF, calculator, mail); 0xA8-0xAA system keys.
* Entry types: 1 mouse, 2 keyboard, 3 consumer, 4 system, 5 vendor, 6 macro, 7 unknown, 8+ swallowed.
* Mode state: `0xde` 0 USB, 1 BT, 2 2.4G (M); `0xdf` BT slot; OS mode `0x4c` (0-3) is set from the on-screen menu and stored in flash page 0x8000, which has no HID access.
* Battery % comes from an external fuel-gauge chip over bit-banged I2C (0xC6/0xC7, CW2015-style: reg 4 = SOC %), read about every 300 ticks. The screen draws it locally and sends it to the radio module (UART frame 0xA7). The host can read only the 0xF6 bucket 0-5. No percentage, charging flag, connection mode or OS mode goes to the host on any path.
* Screen: only 0x72 image upload (256-byte header, 64,800 bytes per frame), 0x28 clock, and 0x38 (never send). No brightness, on/off or page opcode. Menu text is bitmaps in external flash; the "Volume" menu item is undetermined (no buzzer driver or volume-key sender found; menu handlers 0x11d2e/0x11e24/0x11e98/0x11f04 not traced).
* Macros: about 333 events total (3072 bytes minus the 400-byte table, 8 bytes each), no 60-step limit, one running at a time. Delay field is 28 bits (app uses 8). Event types 0x30 keyboard, 0x10 mouse buttons, 0x20 wheel. Run modes 0 once, 1 `count` times, 2 repeat until pressed again, 3 repeat while held, 4 step per click (M/L).
* Polling rate and NKRO are fixed.

## Lighting and settings (round 4, subagent static RE; notes in its scratch file b_lighting.md)

* RGB state byte0 = mode + 1 (1..19 select modes 0..18; 0 or 0x80 = per-key; 20 "off" is rejected). Order matches the app's `LIGHTING_MODE_NAMES`. Brightness `[9]`: 0 dark, 1..5 = 0x30/60/90/c0/ff, 6-7 full. Speed index 0..5 scales the frame period 0.64 ... 0.19 (6-7 = 0.10). Colour and rainbow bytes are ignored by Colorful and Spectrum. Direction `[11]` (1 or 2) matters for Scrolling (up/down), Rolling, Rotating, Flowing, Tilt (left/right) and also Colorful, Outward, Shuttle (firmware only, not offered). Mode 19 (off) clears every LED; Fn+PgUp reaches it.
* Forced indicator LEDs override per-key colours: Caps key white while on, Left Win white while the Win lock is on, Fn blue blink while latched, Q/W/E/R/T blink for BT1/2/3, 2.4G and USB pairing.
* Settings page: `[0]` bits 5/6 act like `[2]`/`[3]` (keep 0), `[1]` and `[7]` unused, `[9..61]` unused. Sleep `[6]`: 0 off, 1 = 600 counts, 2 (or >= 4) = 3000, 3 = 18000; about 1 / 5 / 30 minutes at 48 MHz (M, 24 MHz would double). The idle countdown only runs in the wireless main loop, so the sleep row does nothing over USB (M-H). Debounce `[8]`: preset 1..5 = 2, 3, 7, 10, 14 scan passes (H); about 4 to 28 ms (pass time L-M).
* The earlier note "settings `[9]` is brightness" was wrong: it is RGB-state byte `[9]`.
* ISO `#` key: LED 75, listed at slot 110 (three tables agree, M-H). Slot 67 is LED 55, the ANSI `\` position. The app now uses 110 (was 67). Untested on hardware.
* Dormant, probably unreachable: an on-keyboard per-key editor with 10 profile slots at flash 0x8080-0x8500. No per-layer lighting, no sleep dimming.

## On-screen menu (round 4, subagent static RE; notes in its scratch file d_volume.md)

* Navigation: Fn+= next (event 8/0xA), Fn+- previous (9/0xB), Fn+Enter select (0xC/0xD). Menu cursor byte `0x200001db`, items 0..9. Menu text and icons are bitmaps in external flash (not in the image).
* Item 7 **Volume** (state 10, `0x11d2e`) is a host volume remote, not a level: Fn+= sends consumer Volume Up (0xE9), Fn+- Volume Down (0xEA) as report `03 lo hi` on EP2 (UART frame 0xA3 when wireless). No stored value, no audio pin. The green bar is part of the background bitmap and never moves. No HID report can set it. (H)
* Other items: 1 connection view (display only), 2 OS mode (flash 0x8000), 3 effect 0..19 (resets brightness/speed), 4 colour (refused for effects 5, 7, 19), 5 brightness 0..5, 6 speed 0..5, 8 toggles a bitmap set (language or theme, M), 9 user picture/GIF mode (external flash 0x740100). Items 2-6 and 8 are stored in flash page 0x8000, which has no HID access.
* Possible quirk: the OS-mode cursor may wrap at 2, making modes 2 and 3 unreachable from the menu (M).

## Macro player and post-keymap codes (round 5, subagent static RE; both built into the app, untested on hardware)

* Macro header: 16-bit little endian `events * 2` (the app wrote one byte, which wraps at 128 events). Event: `[0, 0, value, type, delay lo, delay hi, delay b3, 0x50]`; the delay is 28 bits (low nibble of byte 7 is its top), unit is one player call (nominally 1 ms; the official tool's "10 ms ticks" is unproven). Type `b3 & 0x70`: 0x30 key (0xB0 down / 0x30 up), 0x10 mouse buttons (0x90 down / 0x10 up, value = button mask ORed into the report), 0x20 wheel (value into the wheel byte; **not sent until a later mouse event sets the pending flag**, so the app follows each wheel event with an empty `0x90` mouse press that also carries the wait). Anything else is a pure wait. Capacity about 325 events per write, no step limit in the firmware (the official recorder stops at 60; the app now allows 250). Count 0 or 1 means once for every mode but "Play multiple times".
* Wheel direction: the app uses the keymap's values (0xFF up, 1 down); the agent read it the other way round (M).
* Bad macro index in a key entry (`idx` unchecked) or an erased offset can hard-fault the keyboard (M); an event count longer than the stored data runs into whatever follows (an erased 0xFF event waits days).
* Type-2 keymap usages the firmware turns into actions (`0x3284`): 0x92 Alt+Tab, 0x96 Alt+Esc, 0x93 and 0x97 Win+E, 0x94 Win+Tab, 0x95 Win+Q, 0x99 Ctrl+Up, 0x9A Win+Space (timed macro, M), 0xA8/A9/AA system power down / sleep / wake (dangerous, not offered), 0xAF Fn latch (not offered). The entry's modifier byte is ORed in (use 0 for consumer codes). OS mode is ignored, so Win+E is LGui even in Mac mode. Releasing one clears its modifier bit even if the physical key is held.
* The app offers none of these codes ("Hold with" modifiers cover the same shortcuts). Consumer usages by code (`0xB0..0xCF`, ROM table `0x14880`) are the same as type-3 consumer entries; the app uses type 3 directly, plus Brightness up/down (0x6F/0x70) which are valid there.

## Flash map, boot, USB, radio (round 6, subagent static RE; full tables in its scratch file h_rest.md)

* The firmware's flash driver refuses any write or erase below 0x8000 (H): no HID or UART command can touch the code or the 0x7000/0x7400 default images. Pages are 1 KB.
* Boot checks that byte 0x8000 is 0xA5. If not, the routine at 0x1dc0 runs a user-data factory reset; the Fn+Esc long press runs the same routine. It zero-fills the base keymap (0x9400) and Fn keymap (0xAC00), rewrites the settings page (all zero except [6]=2, [8]=2) and rebuilds 0x8000/0x8400 from the ROM defaults at 0x7000/0x7400. It leaves RGB state 0x9800, per-key colours 0x9C00 and macros 0xA000 alone. (H for the routine; the earlier note calling Fn+Esc a lighting reset was incomplete.)
* Opcode 0xF0 erases and rewrites page 0x8000 (M-H). The official tool sends it after 0x05; the app doesn't.
* Flash map: 0x8000 runtime state (effect, brightness, speed, link mode, BT slot, OS mode, menu cursor, Win-lock mask; no HID read, only 0xF0 writes it); 0x8080-0x8500 ten per-LED palette slots (dormant editor); 0x8800 dormant key-sequence store (4 x 64 B); 0x8F80 device info (0x05); 0x9000 settings (0x16/0x17); 0x9400 base keymap (0x10/0x11); 0x9800 RGB state (0x12/0x13); 0x9C00 per-key RGB (0x22/0x23); 0xA000-0xABFF macros (0x14/0x15); 0xAC00 Fn keymap (0x26/0x27). External SPI flash holds screen assets (0x38) and the user image at 0x740000 (0x72). A 4-byte value at 0x1FFF0C00 comes from the radio-pairing code.
* USB: VID 36B5 PID 2BA7, 4 interfaces. IF0 boot keyboard (1-byte LED output); IF1 report IDs 1 NKRO (usages 0x00-0x77), 2 system, 3 consumer (up to 0x33C), 5 vendor, 6 mouse; IF2 FF68 screen channel; IF3 FF13 command channel (64 B in/out/feature). SET_REPORT is accepted on IF0 and IF3; a feature report goes to the command engine on either, and an output report sets the host lock-LED byte (Num/Caps/Scroll icons on the screen; Caps also lights its key white). Keymap usages >= 0x78 (Undo, Cut, Copy, Paste, Find, International/Hangul keys) are skipped and do nothing (M).
* Bootloader: only the magic `AA 42 89 5A FF 71 62 CC` (feature report on IF0/IF3) jumps to ROM 0x1FFF0301; opcode 0x38 writes external flash and is not a bootloader entry. The update HEX is valid and identical to fw.bin over the code range; no signature, CRC or length header was found, and the updater only checks VID/PID, REV < 0x0109 and CodeSecurity (M that a modified image would pass). Documented only; nothing is run or flashed.
* Official tool opcodes: 0x02, 0x05 then 0xF0, 0x10-0x13, 0x15 (with 0x19), 0x18, 0x26/0x27, 0x28 (clock only), 0x72. The app uses all but 0xF0 and adds 0x14, 0x16/0x17, 0x22/0x23, 0xF6. No official feature is missing from the app. Catalog gaps: Eject, Fast Forward, Rewind (consumer 0xB8, 0xB3, 0xB4).
* Radio UART: module to MCU `0x81` frames (34 bytes: 0x81, 32 payload, byte-sum) can read device info, write keymap words, RGB state, settings, macros, clock, zero both keymaps (0x1F), upload images; no authentication beyond the sum. BT name is the ROM constant "ND75". Whether config works while in BT/2.4G mode is unknown.
* Inert opcodes (ACK only): 0xAB, 0xE0, 0xF1, 0xF2, 0xF3; 0xF4 and 0xF7 NACK; 0xF5 reads live LED state (RAM).

## Hidden features and the full Fn chord table (round 6, subagent static RE; notes in its scratch file g_unknown.md)

* **Fn+Esc held about 1.5 s is a full user-data factory reset** (M-H; tick length unproven): 5-blink animation, then restores page 0x8000 and 0x8400 from the ROM defaults, zeroes both keymap pages (0x9400, 0xAC00), resets the settings page 0x9000 (Fn latch and the Alt blocks too). Keeps connection mode and BT slot; leaves RGB state, per-key colours and macros alone. Boot runs the same routine when byte 0x8000 is not 0xA5. The radio module's frame commands 0x0F and 0x1F do the same reset / zero the keymaps (not on USB).
* Fn+, / Fn+. / Fn+; step a "second light": a 10-LED WS2812-style chain on P0.2 (preset, colour, brightness 0-5; saved in page 0x8000 bytes 6-9). Nothing visible on this board; no code sends animated frames to the chain (M-H). Fn+X forces that chain black (RAM only). Both invisible.
* Fn+Del toggles the TFT backlight (P0.16, ST77xx sleep in/out; RAM only). Visible.
* The on-keyboard per-key editor (10 profile slots, 126-byte palettes at 0x8080-0x8500) cannot be entered on a stock board: its codes (D0, DC-DE) are produced by no key table. E8/E9 (keystroke record/play) likewise. D0, D8, E9, DC-DE, E8, F7, AE, EF are unreachable.
* Fn long-press on matrix column 13 row 2 (usage 0x31, the ANSI `\` position) opens a colour test; probably no switch there on ISO.
* No double-taps, no key-hold-at-power-on logic. Bootloader entry is host-driven only.
* OS-mode menu: only modes 0 (Windows) and 1 (macOS) are selectable; modes 2 and 3 are unreachable (and belong to another board's layout).

| Fn + key | Code | Action |
|---|---|---|
| Esc | D2 | hold ~1.5 s: factory reset |
| LGui | D1 | Win-lock toggle (Windows mode only) |
| F1 / F2 | C9 / C7 | media select / calculator (Mac mode: plain F1/F2; without Fn F1/F2 are brightness -/+) |
| F3 / F4 | 94 / 93 | Win+Tab / Win+E (Mac mode: plain F3/F4; without Fn F3 = Ctrl+Up, F4 = Cmd+Space) |
| F5 / F6 | D5 / D4 | backlight brightness - / + |
| F7 / F8 / F9 | B1 / B3 / B0 | previous / play-pause / next |
| F10 / F11 / F12 | B5 / BA / B9 | mute / volume down / volume up |
| PgUp / PgDn | D3 / DA | next effect / next colour |
| Up / Down | D4 / D5 | brightness + / - |
| Right / Left | D6 / D7 | speed + / - |
| Q / W / E | EA / EB / EC | BT slot 1 / 2 / 3 (hold ~1.5 s to pair) |
| R | F6 | 2.4G (hold to pair) |
| T | F5 | "USB cable" prompt only |
| - / = / Enter | 02 / 01 / 03 | screen menu previous / next / select |
| , / . / ; | F0 / F1 / F2 | second light (invisible) |
| Del | DB | screen backlight on/off |
| X | 9F | second-light kill switch (invisible) |

## Round 7: V1.03 firmware and Chilkey's Windows driver (static, nothing run)

Files: `ND75_ISO_Driver-1.0.0.0.exe` (Inno Setup, Delphi installer around an MFC
`DeviceDriver.exe`), updater for V1.03 (2025-06-11). Notes are in the
scratchpad, summarised here.

**Firmware V1.03** (the image whose word sum 0x25FD matches the filename; the
hex inside the updater's zip is another board's build, USB 0C45:8801, and
doesn't match): code identical to V1.01, same dispatchers, **no new opcodes**.
Changes: bcdDevice 0x0103 (opcode 05 page reports `03 01`); the matrix-to-slot
table (0x1462c) moves the ISO `<` from slot 108 to **111** and `#` from 107 to
**110**; one more Fn pair (`#` -> 0xDF, the factory colour test). Updating
probably resets user pages: back up first. The device layer reads the version
(opcode 05, `[9]<<8|[8]` >= 0x0103) and swaps those entries so the app and saved
configs always use the V1.01 numbering (108/107).

**Windows driver (USB 36B5:2BA7)**
- Same protocol as ours: `04 <op>` feature reports, 35 ms between commands,
  only the ACK byte is checked.
- Uses opcodes we avoided: `0x20` as its normal real-time/music lighting
  stream (`04 20`, `[8]`=8, then 8 packets about 2 ms apart, then `04 02`, no
  `04 18` first, 100 ms per-packet watchdog), `0x23` (per-key static map) and
  `0xF5` (reads LED colours back). Not yet checked against V1.01 behaviour.
- Sends `04 F0` after keymap, RGB-state and per-key commits (not after
  settings, macros, clock or screen). We send none and our writes work.
- Layout XML: every key has `key_index == light_index`; `<` (0x64) = 111 and `#`
  = 110, so the driver would write keymap slots 111/110, which is why its
  tool can't remap them on V1.01. Brightness and speed range 0 to 5.
- Settings page: byte 1 = 1, 2 to 4 checkboxes, 5 fn mode, 6 sleep (No sleep,
  1, 5, 30 min: one count is about 100 ms), 8 debounce (levels 1 to 5, about
  2 to 18 ms).
- Screen: 4097-byte output reports acked by input reports, 300 ms timeout.
- No Win/Mac, 0x38, 0xF6 or bootloader command anywhere: still no OS-mode
  command.
- **2.4G dongle (05AC:024F, MI_03)** speaks a different 32-byte protocol
  (WriteFile/ReadFile, command byte + additive checksum). The driver sends
  keymap, settings, clock, lighting and macros through it and polls battery
  percent every 15 s (cmd 0x20). Command semantics mostly undecoded.
- Key kinds 5 (open program/site/send text, needs the PC driver) and 7 are
  not in our spec.

### Round 7b: live stream, updater, driver deep dive (static)

**Live `0x20` stream (safe if done like the driver; untested on hardware).**
Frame: `04 20` with `[8]` = packet count, GET the ACK (required: that read runs
the second stage that sets the live flag), N packets of 16 `[slot,R,G,B]` (R,G,B
raw, no brightness scaling, slots 0 to 143, entry 0 of each packet a zero pad),
`04 02`, GET. RAM only; the normal effect returns about 5 s after the last
begin. The driver pauses 5 ms after the begin, 2 ms between packets, aborts a
frame after 100 ms total, sends no `04 18` and no `04 F0`. Hazards: no config
write within about 6 s of a live frame (the page is erased at begin, then the ISR
eats the data); frames over 100 ms can drive a flash write at a stale base
(hang until replug); after an aborted frame idle 2.2 s; never send `04 F0` per
frame (it saves state to flash 0x8000); 0xF5 reads the LED values back and
extends the window by 5 s. Safe test: version read, F5 read-back, one-packet
frame (Esc red, about 5 s, reverts), one full frame, then 10 fps for 10 s.

**Updater (Sonix ISP tool, flow type 9).** Bootloader VID/PID 0C45:7140, entered by
the 8-byte magic in app mode. Commands 01 version, 02 password, 03 CodeSecurity,
04 erase (whole 256 KB), 05 program (4096 packets, no addresses), 06 checksum
(16-bit word sum), 07 run, 0B id. No read command anywhere: no firmware
read-back over USB. Recovery needs a working USB stack in the image, or the BOOT
pin (location on this PCB unknown). Same chip family patch precedent: AULA F108
Pro, about 1.8 KB in free flash, call sites re-pointed to hooks.

**Driver deep dive.** The 2.4G dongle frame is the radio-module frame the
keyboard firmware already parses (cmd, len, chunk, 28 payload bytes, byte sum;
commands for keymap, RGB, per-key, settings, macros, clock, music bars, reset);
only device info (0x02) and battery percent (0x20) are readable; whether the
real dongle forwards them is unknown. Key kinds: `[5,3]` disable, `[5,2,id]`
open program / website / send text (the board only emits an input report, the PC
driver acts), `[7,a,b,c]` multi-key (inert stub on the board), kind 4 is a real
system-control report (Power, Sleep, Wake) that the driver never emits (avoid).
No layer, toggle or profile kinds. Screen: up to 141 frames, driver sends
delay_ms/2 (confirms the 2 ms tick), UI range 30 to 500 ms. Music rhythm uses
the live stream; Ambilight samples the screen. Not in the driver: game mode,
polling rate, NKRO, OS mode.

### Round 8: Windows driver unpacked (static, nothing run)

`ND75_ISO_Driver-1.0.0.0.exe` is Inno Setup 6.1 with one LZMA stream. Inno
stores x86 files with call/jump targets made absolute; undo that before
disassembling or every `call` lands mid-instruction. Contents: `DeviceDriver.exe`
(MFC, 32-bit), `MUI` UI library DLL (`CustomLightMode`, `KeyboardCtrl`,
`DrawMusicMode`, `UpdateSpectrumEffect`), the MFC and C++ runtime DLLs,
`config.xml` (USB IDs 36B5:2BA7 and 0C45:8016, dongle 05AC:024F), language
files, 120 or so PNGs. Profiles live in SQLite (`t_musiclayer_data`,
`t_customlight_data`, `t_ledlayer_data`, `t_macro_data` and so on).

**HID layer.** `hid.dll` is loaded at run time. One SetFeature wrapper (65-byte
buffer, report id 0) and one GetFeature wrapper (`DeviceIoControl` 0xB0192).
Single command (<= 0x41 bytes): `Sleep(5)`, SetFeature, `Sleep(5)`, GetFeature.
Reply byte `[3]` (our `reply[3]`): `01` ok; **`FF` busy: the same packet is sent
once more at once** and read again; anything else fails. Bulk data (> 0x41):
per 64-byte packet SetFeature then `Sleep(2)`, whole frame aborted after 100 ms.
A frame whose begin fails is dropped; the next tick starts clean. Nothing stops
the stream on a refusal. Command-with-ACK sends read the ACK with up to 10
retries and a configured delay (about 35 ms).

**Live frame writers.** Two builders of `04 20`: `[8]` = 8 (0x200 bytes) or 3
(0xC0 bytes, depends on a flag at object +0x7AC), entries `[slot,R,G,B]` with
RGB scaled by brightness (x * b >> 8). Sequence: begin, bulk, `04 02`. A
dispatcher picks the writer by mode (6 or 7) inside `timeBeginPeriod(1)`. The
frame thread ticks every 30 ms (period 0x1E). It also polls the keyboard's
input endpoint every 200 ms and reacts to `05 A6 FF 01` / `05 A6 FE 02`
reports; we never read those.

**Music.** WASAPI loopback, shared mode, flag 0x20000 (`AUDCLNT_STREAMFLAGS_LOOPBACK`),
default device or a chosen one. Settings per layer: device, foreground mode,
amplitude, background mode, background brightness. Colour modes in the UI:
Green/Yellow/Red, Rainbow, Reverse Rainbow, Gradient, Spectrum Cycle, and fixed
White, Red, Orange, Yellow, Green, Cyan, Blue, Purple, Off; plus Ambilight.

**Ambilight.** GDI `StretchBlt` of the desktop to 480x270, then reduced to
**18 x 6** cells.

**UI strings** (en/zh, one file): 8 real-time effects (Static On, Starlight,
Fluttering, Dynamic Breathing, Colorful Fountain, Rainbow Wave, Following
Currents, Peak Revolving) and 17 "custom" ones (Gravitational Wave and so on,
computed by the UI library per key). Key functions include Disable Key, Double
Click, Open Program/Website/File, Send Text, Multi-Key. Key response levels
1 to 5: wired about 2-3, 5-6, 8-9, 13-14, 17-18 ms. GIF: up to 141 frames,
30 to 500 ms per frame.

### Round 9: 2.4G dongle frame (driver, static)

Decoded from `DeviceDriver.exe` (`0x44f4d0` generic send, `0x44f670` device
info, `0x435875` battery poll). H for the frame and the two read commands.

* Transport: HID output report, report id 0, 33 bytes on the wire (id + 32).
  Reply: 32 bytes, no report id (reply[k] equals sent[k+1] in the driver).
* Frame: `[0]` command, `[1]` length, `[2]` chunk, `[3..30]` data, `[31]` sum of
  bytes 0..30 (low 8 bits).
* Timing: write; if the write fails, Sleep(10) and write once more; Sleep(5);
  then read (5 ms timeout) up to 20 times with Sleep(10) between, until reply
  bytes 0..2 equal the sent command, length, chunk.
* Device info: command `0x02`, length 0, chunk 0 (checksum 02). Reply must echo
  `02 00 00`. Reply data not decoded.
* Battery: command `0x20`, length 1, chunk 0, polled every 15 s only while the
  connection mode is 2.4G. Reply `20 .. .. pct`: byte `[3]` is the percent
  (0 is ignored, above 100 is clamped to 100).
* Other commands seen as the first bytes of driver frames (writes, not probed):
  `05` len `10` (keymap page chunks, `AA 55` validity word in the frame),
  `09` len `1c`, `14`, `7f`, and the resets `0F` and `1F` (never send).
* Mode and device selection use the object list at `0x44fe10`, matched on
  interface and a mode number 0 (USB), 1, 2 (dongle).

`examples/probe_dongle.rs` sends only `0x02` and `0x20`. Nothing else is
written to the dongle until those replies are seen on hardware.

### Round 9b: dongle confirmed on hardware (0C45:FEFE)

The owner's dongle is **0C45:FEFE "2.4G Dongle"**, not the driver's 05AC:024F.
Interfaces: 0 keyboard, 1 mouse/keyboard, 2 media/system/touch/vendor, 3 and 4
both vendor `FF60/0061`. The driver's frame works on **interface 3** (H).

* `02 00 00 ..` -> reply `02 00 00 40 30 00 00 b5 36 a7 2b 03 01 ff ff ..`
  plus sum. Same as the keyboard's USB `0x05` info page (VID 36B5, PID 2BA7),
  so the dongle forwards to the keyboard.
* `20 01 00 ..` -> reply `20 01 00 64 ..`: battery percent 100 (byte `[3]`).
* Replies arrive without a report id; both checksums verified (sum of bytes
  0..30). First reply came on read 0 and read 1: no retries needed.
* Interface 4 not tried. Nothing but these two reads has been sent.
* The udev rules now include 0C45:FEFE. Until installed, a one-off
  `setfacl -m u:$USER:rw /dev/hidrawN` works (owner uses `doas`).

### Round 9c: dongle lighting write (decoded, untested)

Driver function `0x434900` (mode 2 = dongle) sends command `0x05`, length 1,
chunk 0 with the first 28 bytes of the lighting-state packet as data (`AA 55`
at packet offsets 14, 15, i.e. frame bytes 17, 18). On USB the same function
sends `04 18`, `04 13` (+ data packet), `04 02`, `04 F0`. So dongle `0x05` is
the twin of USB `0x13`. `probe_dongle -- rgb MODE R G B BRIGHT SPEED` sends
it twice (brightness changed, then the given values). Result: the keys
changed both times (H). The reply is just the echoed frame.

### Round 9d: other dongle write frames (partly decoded, nothing sent)

Frames the driver builds before `0x44f4d0` (first bytes = command, length;
chunk is byte 2). "Twin" is by data shape and the `AA 55` word, M only:

| Dongle cmd/len | Driver function | Looks like |
|---|---|---|
| `05` / `01` | `0x434900` (mode 2) | lighting state, twin of USB `0x13` (**confirmed on the owner's 0C45:FEFE dongle**: brightness changed, then restored, both times) |
| `05` / `10` | `0x42b1c0`, `0x44bd70` | lighting state again, 16-byte form; `0x44bd70` sets `0x80` (per-key mode) in data byte 0 and brightness at data byte 9 |
| `09` / `1c` | `0x42e030` | chunked big write, 28 data bytes per chunk, chunk index in byte 2: probably the keymap |
| `14` / n | `0x44bf90` | chunked write, chunk index to 0x15 and 0x07: probably macros |
| `7f` / `03` | `0x4237d0` | screen image upload |
| `0f`, `1f` | `0x4350f0`, `0x4345e9` | resets (never send) |

The dongle has no read command for any of these (only `02` and `20`), so a
keymap or macro written through it can only be checked over USB afterwards.
Writing them was not attempted: the layout of the chunks (count, order, any
begin/end frame) is not decoded, and a bad keymap write has no read-back.

### Round 9e: the firmware's own radio-frame handler (V1.03, `0x5644`)

Disassembled from the V1.03 image (word sum 0x25FD, found in the updater exe at
file offset 0x1baa4c). Checks the sum, then `[0] == 0x81`... the handler copies
the 32-byte frame to RAM and dispatches on the command byte; every path ends
at `0x5b9c`, which recomputes the byte sum and sends the same buffer back. So a
write's reply is an **echo of what was sent**, not read-back. H.

| cmd | Does |
|---|---|
| `02` | **Read**: copies 28 bytes of flash `0x8F80` (device info) into reply `[3..30]` |
| `03`, `0D` | Writes words and a validity word (`0x55AA0000`) to a page |
| `05` | Writes 16 bytes to `0x9800` (lighting state), applies it |
| `07` | Writes `0x9000` (settings) and applies the flags |
| `09` | Writes macros at `0xA000 + chunk*0x1C` (7 words per frame) |
| `0B` | Sets LEDs from 15 data bytes (6 LEDs per level): music bars |
| `0C` | Clock, needs `[5] == 0x5A` |
| `0F`, `1F` | Resets (never send) |
| `10` | Writes base keymap `0x9400 + chunk*0x1C` |
| `12` | Writes Fn keymap `0xAC00 + chunk*0x1C` |
| `14` | Writes per-key colours `0x9C00 + chunk*0x1C` |
| `20` | **Read**: battery percent from RAM `0x200000ED` into `[3]` |
| `7F`, `8x` | Image / screen data |

So over radio the keyboard answers only `02` and `20`. There is **no** read of
the keymap, macros, settings or colours (H, from the firmware, not just the
driver). Keymap writes erase a flash page when a word lands on a 1 KB boundary,
and 37 chunks of 28 bytes overrun the 1 KB page by 12 bytes, so the driver's
chunk handling matters. Not attempted.

### Round 9f: per-key colours and music over the dongle (decoded)

* **Per-key colours:** dongle command `0x14`, 21 frames, chunk `0..20` in byte 2,
  length `0x1c` (28 data bytes), the last one `0x10`. The data is the same
  576-byte page the USB path writes (144 slots of `[slot, r, g, b]`, `AA 55` at
  offset 574). Driver `0x44bf90` (a second branch sends 7 frames of a 192-byte
  page for the other board size). Firmware: writes 7 words at
  `0x9C00 + chunk*0x1C` and erases the page when frame 0 lands. 588 bytes fit
  in the 1 KB page, so there is no overrun (unlike the 37-frame keymap).
  Each frame is echoed. Not yet run on hardware.
* **Music bars:** command `0x0B`, length `0x1c`: `[3]` colour index of lit LEDs,
  `[4]` of the rest, `[6..21]` 15 column levels 0..6. Indices (firmware
  `0x63C2`): 0 off, 1 green/yellow/red by row, 2 rainbow, 3 reverse rainbow,
  4 gradient, 5 spectrum cycle, 6 white, 7 red, 8 orange, 9 yellow, 10 blue,
  11 green. The driver sends it every 30 ms (`0x432b00`, mode 2).
  **Confirmed on the owner's 0C45:FEFE dongle: the bars work** (frames every
  66 ms from the app).
* **Link events:** the driver polls an input report every 200 ms: `05 A6 FF 01`
  and `05 A6 FE 02` set and clear a link flag; `05 A6 08..0B` are the run-on-PC
  events. `probe_dongle -- listen` prints what the dongle sends.

### Round 10c: link events, live-lighting freeze, 2.4G tab messages (static; nothing sent)

Sources: `DeviceDriver.exe` (unfiltered, VA = file base 0x400000) and the V1.03 image. Confidence tags as before.

**`05 A6 FF 01` and `05 A6 FE 02` (decoded, names M).**

* *Driver, receiver (H).* `0x435160` runs from a timer and every 200 ms (`GetTickCount`, `0xc8`) reads one 0x41-byte input report (`0x4511e0`, 10 ms timeout) and logs it as `"mouse notify data: %02X %02X %02X %02X"`. If byte 0 is 5 and byte 1 is 0xA6: bytes 2,3 = `FF 01` set the flag at object +0x775 to 1, `FE 02` set it to 0, then `0x41f8e0` redraws. Anything else with `A6` goes to `0x419260` (the run-on-PC events `08..0B`, not decoded here). `0x41f8e0` in connection mode 1 or 2 (not USB): flag 1 shows the normal window (`main_bkg.png`, controls enabled); flag 0 shows the home window (`home_bkg.png`) with the controls disabled. So the driver treats `FF 01` as "keyboard online" and `FE 02` as "keyboard offline". A battery reply (`0x435875`, first byte 0x20) also sets the flag to 1.
* *Firmware, sender (H for the code, M for the meaning).* The report is built in the main loop at `0x194..0x2e0`: buffer `0x20000080`, bytes `[1..3]` = `A6 xx yy`, flag `0x2000005d` = send pending. `0x3b4..0x3ce` sends the buffer on USB endpoint 2 as report 5 (4 bytes); `0x469a..0x46de` sends the same bytes to the radio module as UART frame `0xAB`, which the dongle presents to the PC. Three triggers:
  1. `FF 01` about 15 ticks after the module event `5B 32` (or a host-LED frame `5A` with state 2) while the mode byte `0xDE` is 2 (2.4G); the countdown byte is `0x200000EF`, loaded with 15 at `0x48d0`/`0x4930`.
  2. `FF 01` straight after waking from the idle sleep (`0x2d8..0x2e0`), only in mode 2 and only if the link flag `0x200000EB` is set.
  3. `FE 02` when the idle countdown (`0x20000100`, the sleep setting) reaches 2, in mode 2 with the link flag set (`0x20e..0x224`), i.e. just before the keyboard goes to sleep. Link loss (`5B 31`, `5B 33`) clears the flag but sends nothing.
* *Reading:* `FF 01` = linked and awake (on connect and on wake), `FE 02` = about to sleep (the driver shows it as offline). `FE 02` is not a link-lost message. Tick length: the idle count of 600 to 18000 is one minute to 30 minutes in the notes, so a tick is about 100 ms (M, assumes 48 MHz), making 15 ticks about 1.5 s and 2 ticks about 0.2 s.
* *Not settled:* which dongle interface (3 or 4) carries the report, and whether the dongle forwards it unchanged. `probe_dongle -- listen` has never been seen to print one. Reading an interface the app also uses for command replies could steal a reply, so **no link state was added to the header**. Settle it with `probe_dongle -- listen 60` on the owner's dongle: Fn+R, wake after sleep, wait for sleep.
  **Superseded (settled on hardware, round 10d):** the report arrives on
  interface 2, and `05 a6 fe 02` / `05 a6 ff 01` were seen from the real dongle
  (about to sleep, then awake). A header indicator was tried and dropped.

**Live lighting (`0x20`) and the freeze (evidence, not proof).**

* *Firmware window (H code, M timing).* The begin's second stage (`0x58a4..0x58ac`) sets the live flag `0x200000B2` and a counter `0x200000B4` = 0x32. The counter is decremented at `0x642` once per main-loop flag `+2`, which the base tick sets every 4th SysTick. SysTick reload is 23999 (`0x6fa4`), so 4 ticks are 2 ms at 48 MHz (4 ms at 24 MHz, not settled). 50 x 2 ms = **100 ms**, which matches the driver's 100 ms packet budget. When the counter reaches 0 the flag clears (`0x654`), the lighting engine (`0xb108`, `0xb364`) draws its own effect again, and the USB ISR (`0x19d2`) no longer decodes data packets as LED data. So: (a) a frame must be on the wire within 100 ms of its begin; (b) the colours only stay if a new begin arrives within about 100 ms of the last one. The "about 5 s revert" in Round 7b is not what this counter does; where 5 s comes from was not re-derived.
* *Driver (H).* `0x44efa0`: a command up to 0x41 bytes is Sleep(5), SetFeature, Sleep(5), GetFeature, with one repeat if reply byte `[3]` is 0xFF. More than 0x41 bytes: per 64-byte packet SetFeature then Sleep(2), the 100 ms clock starts at the first packet, and when it runs out the loop stops. The caller (`0x4281e3`) sends `04 02` only if the bulk call succeeded, so an aborted frame is never closed (same as ours). The `04 02` goes through the same single-command path, so it also gets the 5 ms before the read. The driver never reads the input endpoint to keep things moving: the OS keeps polling an interrupt endpoint by itself (hidraw only buffers and drops reports), so the 200 ms poll is for events, not flow control (M-H).
* *Changes made, each for a reason in the evidence:*
  1. The worker no longer runs its dongle poll, USB presence scan or battery read while live frames are going out. The dongle poll opens the dongle on the worker thread and can wait up to 20 x (10 ms + 10 ms) = 400 ms when a dongle is plugged in but the keyboard is on USB. That stalls the stream past the 100 ms window every 15 s. They run again right after the stream stops.
  2. Frame period 80 ms to 50 ms (`FRAME_EVERY`). 80 ms plus a frame that takes longer than the gap left about 20 ms before the keyboard drops its colours. The driver ticks every 30 ms. Lower would risk a queue of old frames.
  3. The `04 02` reply is read 5 ms after it is sent, like every driver command (before, the get followed the set at once).
* *Not settled without hardware:* whether any of these was the cause of the freeze; the real time one frame takes on the owner's PC (`live_trace` has the numbers: run it with `probe_live`); the CPU clock (48 or 24 MHz), which doubles the window if it is 24 MHz; what exactly the keyboard does when data arrives after the window has lapsed (the `0x3c22` flash-write path in Round 4 is inferred from code); the "2.2 s of quiet after an aborted frame" is the firmware's state timeout (about 2000 ticks, M), not something the driver does. After a failed frame the app stops the stream and does not restart it by itself; a manual restart inside 2 s of a failure is not blocked.

**2.4G tab messages (app only).** With no saved copy, a keymap, macros, settings, lighting or profile-capture read now shows one muted sentence ("No saved copy of the macros yet. Connect once with the cable so the app can keep one.") instead of a red error; settings shows it once, not three times. The Macros tab explains up front, and disables the write button, when a macro set would reach the last 20 bytes of the 3072-byte area (the 48th packet always carries the end marker there, so a set of 48 packets can't go over 2.4G). The Screen tab says pictures need the cable and that the clock (Settings, Sync clock, radio command `0x0C`) still works. The texts live in `nd75_protocol::wireless_note`.

### Round 10a: driver features decoded (Double Click, global macro capture, factory reset, music device)

Source: `DeviceDriver.exe` from `ND75_ISO_Driver-1.0.0.0.exe` (Inno stream, E8/E9
filter undone; the MUI DLL is `mui.dll`), plus the V1.03 image for the firmware
side. Addresses are driver VAs. Static only; nothing was run or sent.
Confidence: H = read from code, M = inferred from code shape, L = guess.

**1. Double Click (H for the bytes, M-H for the list position).**
The key-to-bytes encoder is `0x4181a0` (called from the profile writer
`0x418e20`, which fills a 0x240-byte page of 4-byte entries with `55AA` at the
end). For key type 5 (mouse) the function value 1..8 maps to `[1, 1, mask]`
or `[1, 3, wheel]`:

| Value | UI string (lang id) | Bytes |
|---|---|---|
| 1 | Left Click (220) | `01 01 01` |
| 2 | Middle Click (222) | `01 01 04` |
| 3 | Right Click (223) | `01 01 02` |
| 4 | **Double Click (224)** | `01 01 03` |
| 5 | Scroll Up (225) | `01 03 01` |
| 6 | Scroll Down (226) | `01 03 FF` |
| 7 | Mouse Button 5 (227) | `01 01 08` |
| 8 | Mouse Button 4 (228) | `01 01 10` |

The combo is filled at `0x411300` with the same values 1..8 as item data in the
order of the ids above (the media list next to it uses the same scheme and
decodes to the right usages: 0xCD, 0xB7, 0xB6, 0xB5, 0xE9, 0xEA, 0xE2). So the
driver's "Double Click" is **mask 3, Left and Right held together**. The
firmware (`0x25b0`, mouse entry: `report buttons |= mask & 0x1F`) has no timing
or double logic, so nothing on the keyboard makes two clicks. It is the same
byte pattern the owner's keyboard already stores for any other mask; it is not
a real double click. The app now lists it under Mouse with a note saying so
(`nd75-data/src/catalog.rs`, label in `labels.rs`). The earlier note that the
web configurator's Double Click equals Left stays true for the web tool only.

Side finding, **not changed**: the driver sends Scroll Up as wheel `01` and
Scroll Down as `FF`; the app (from the web bundle) uses `FF` for up and `01`
for down. HID wheel is positive = up, so the driver's pairing looks like the
natural one. What would settle it: press the app's "Scroll up" key on the
keyboard in a browser. Left alone because the owner has used the bundle's
values; M that one of the two is inverted.

**2. Macro recording outside the window (H for the driver method).**
The driver's only global input hook is `SetWindowsHookExW(WH_KEYBOARD_LL = 0xD)`
(created at `0x4120a7`, `0x4122b2`, `0x42e730`, `0x4301ca`, `0x44e4ad`; hook
proc `0x44e5c0`, which forwards to the registered driver windows). There is no
mouse hook and no RawInput, so it records **keys only**; mouse steps are
inserted by hand ("Mouse Input" / Left, Middle, Right Mouse Button strings),
which is what the app's "Add mouse" does. Timing uses `timeGetTime`. The
keyboard firmware is not involved: the PC builds the macro and writes it with
the normal macro write (`04 19`, `04 15`, packets, `04 02`).
In the app (`global_keys.rs`, `macros.rs`): a checkbox "Record keys from other
windows" (off by default, per session). Windows uses the same hook on its own
thread. Linux reads `/dev/input/event*` keyboards (needs read access, normally
the `input` group; works under Wayland and X); with no access the app shows why
and records in the window as before. While global capture is on the window's
own key events are ignored (no double steps). Right-hand modifiers record as
the left ones and the Windows key is skipped, like the in-window recorder.
Unit tests cover the key tables; the evdev reader and the hook were compiled
(Windows with `cargo check --target x86_64-pc-windows-gnu`) but **not run on
hardware or a desktop** (no input devices here). What would settle it: record
a macro while another window is focused on each OS.

**3. Factory reset (decoded: no USB command exists; not implemented).**
Strings 152/153 are "Reset Keyboard" / "Factory Reset" (confirm texts 165-168).
The handlers (`0x414600`, `0x414870`) only ask for confirmation, then reset the
PC-side profile list and its SQLite rows and refresh the UI; they send nothing
themselves. The writes that follow are the driver's normal profile sync (flag
word at object `+0x7A4`; "all" is `0x7F`, set at `0x416037`). The driver's
complete list of USB command bytes (`04 xx` immediates) is 13, 15, 17, 18, 19,
20, 23, 28, 2B, 72, F0, F5 plus the keymap and settings pages; there is no
reset opcode. Over the 2.4G dongle the apply routine (`0x435040`) sends
command `0x0F` first (length 0), then the flagged writes. Per round 9e the
firmware handles `0x0F`/`0x1F` as the user-data reset (keymaps and settings
back to ROM defaults), so on radio the driver does "reset, then rewrite";
that is M, never sent. The keyboard's own reset is Fn+Esc held about 1.5 s and
the boot check on byte `0x8000`. Nothing was added to the app: the only way to
a "factory reset" over USB is to write default pages, which the app already
does per page (Reset base layer, Load config), and the radio reset must not be
sent. Not decodable beyond this: what default profile the driver rebuilds
(the DB seeds are in the installer's SQLite template, not read).

**4. Music device (M-H for the mechanism).**
The driver (`0x45be20` and `0x45c130`) creates `MMDeviceEnumerator`
(`CoCreateInstance`, CLSCTX 0x17), keeps a list of the endpoints it finds,
and the layer's `deviceindex` (SQLite column in `t_musiclayer_data`) picks one
by position. For the picked `IMMDevice` it calls `Activate(IAudioClient)`,
`GetMixFormat`, `Initialize(shared, flags)` with flags `0x20000`
(`AUDCLNT_STREAMFLAGS_LOOPBACK`) when a per-device bit says it is an output and
0 otherwise (so microphones and line-ins are selectable too), then
`GetService(IAudioCaptureClient)`. Default is the default render endpoint. The
index is not stable across device changes (a weakness the app avoids).
In the app (`audio_source.rs`, `live_music.rs`, `live_ui.rs`, `main.rs`):
an "Audio source" drop-down in Live Music and in the 2.4G Music panel lists
the sources from `pactl list sources` (output monitors and inputs), defaults to
the default output, is remembered by name, and takes effect while running
(the capture restarts). `parec --device=NAME` is tried first, then `pw-cat
--target` (the output's own node plus `stream.capture.sink=true` for monitors).
Needs `pactl` for the list; without it the drop-down shows the error and the
default output still works. Not tested against a real PipeWire here (no audio
stack in the build box); the list parser and the command lines have unit tests.
Windows has no capture in the app at all yet (parec/pw-cat only), so a WASAPI
device choice was not added.

Bluetooth: the driver's language file says keyboard settings are not supported
in Bluetooth mode (id 62), consistent with the owner's note. Nothing done.
### Round 10b: the "17 custom effects" and the driver's own lighting engine (static, nothing run)

Source: `ND75_ISO_Driver-1.0.0.0.exe` (Inno 6.1, LZMA, call filter undone),
`DeviceDriver.exe` and the UI library DLL (`CustomLightMode` and friends).

**The 17 names are not computed by the UI library (H).** The language file
lists "Stellar Epoch ... Hourglass of Time" (ids 500 to 516, plus 519
"Backlight Off") next to the plain names Static, SingleOn, SingleOff,
Glittering, Fluttering, Colourful, Breath, Spectrum, Outward, Scrolling,
Rolling, Rotating, Explode, Launch, Ripples, Flowing, Pulsating, Tilt, Shuttle,
LED Off (ids 521 to 540). In order, the 17 map one to one onto firmware modes
0 to 16 (Gravitational Wave = Outward, Wormhole Travel = Scrolling,
Electromagnetic Catapult = Rolling, Particle Acceleration = Rotating,
Spacetime Warp = Explode, Ion Propulsion = Launch, Hyper-Membrane Broadcast =
Ripples, Polarized Light Wave = Flowing, Hourglass of Time = Pulsating,
Stellar Epoch = Static). The driver fills a combo box with ids 500..517 (code
at VA 0x437235 and 0x4405EF) and sends the pick in byte 0 of the `04 13`
lighting-state packet (functions 0x44B7F0, 0x434016). The mapping by order is M-H;
the code path (a list, then the existing `04 13` state) is H. So these are
the firmware's own effects, already in the app's `LIGHTING_MODE_NAMES`; there
is nothing in the driver to decode for them. What is in the keyboard's ROM
(maths, timing) can only come from the firmware image, not from the driver.

**What the UI library does compute** (`CustomLightMode::UpdateLightEffect`,
RVA 0x23C40): ten per-key animators, advanced by a library timer
(`SetMTimer(0x10)`, so about 16 ms; M) and streamed by the driver as live
`04 20` frames (function 0x427F60: for every key, `[slot, R, G, B]` with
`channel * item_brightness >> 8`, packets of 64 bytes, `[8]` = 8; H). The mode
numbers are the firmware mode index plus 1 (H for 1, 4, 7, 9, 10, 11, 12 from
the real-time list; M for the rest):

| Mode | UI name | Function (RVA) | Decoded |
|---|---|---|---|
| 1 | Static On | UpdateConst 0x23CD0 | white at the global brightness, only when the library's colour switch (+0x250) is 0 |
| 4 | Starlight | UpdateStar 0x23D80 | per-key down-counter table (140 start values, 0x100AF841), restart at 0xFF with a random palette colour; partly (random source `rand`, 107-colour table at 0x100AF700) |
| 5 | Fluttering | UpdateRain 0x23F90 | rotating bit masks (23 columns, table 0x100AF6E8), random palette colours; partly |
| 6 | Colourful | UpdateFlower 0x240B0 | **done** |
| 7 | Dynamic Breathing | UpdateBreath 0x24260 | 128-step brightness table 0x100AF560, per-column rainbow 0x100AF5E0; partly |
| 8 | Spectrum | UpdateSpectrum 0x24440 | **done** |
| 9 | Colorful Fountain | UpdateSpring 0x24730 | rings of keys by HID code (table 0x100AF418, 9 rings), three phase counters, wheel 0x100AF628; not done |
| 10 | Rainbow Wave | UpdateVertical 0x24A70 | per-row phases, brightness table 0x100AF3A0 (96 steps); not done |
| 11 | Following Currents | UpdateRoll 0x24D70 | not read in full |
| 12 | Peak Revolving | UpdateRotate 0x250E0 | not read in full |

Not offered in the real-time list: Fluttering (id 372 is in the language
file but never added to the list), Colourful, Spectrum (they are per-key modes
of the Custom Light page). Modes 2 and 3 (SingleOn/Off) are key-press driven
and not in the library. The effects `live_fx.rs` already had for modes
1, 4, 7, 9, 10, 11, 12 are lookalikes by name, **not** these algorithms; they
were left unchanged.

**Done: Colourful and Spectrum (live_fx.rs).** Every key shows one colour.
Step `n` (the colour counter, mod 192): R = table[n], G = table[(n+64)],
B = table[(n+128)] (mod 192). "Colourful" uses the 192-entry table at
0x100AF628 (0 to 255), "Spectrum" the one at 0x100AF4A0, which tops out at
**0x3F** (so the driver's Spectrum is a quarter as bright as its Colourful; H
for the table, M that nothing multiplies it up later). Start: n = 0 (red). Colour
and key brightness: the stream scales by the item brightness 0xFF (255/256).
Timing: each timer tick adds 1 to a counter and the effect steps when it
reaches `15 - speed` (speed 1..15, divider at least 1; table at RVA 0x20ECC;
H). The 16 ms tick is M, and the mapping of the app's speeds 1..5 to library
speeds 3, 6, 9, 12, 15 is **not decoded** (the library's slider range was not
read). Colourful's three-way phase offsets (+0x40 steps) and the counters'
start values (0, 0x40, 0x80 for Spectrum) are H; per-key phase arrays in
Colourful start at 0 and all advance together, so keys never differ (H).

**Matrix and key ids (H).** Every library effect works on a 6-row matrix
(`SetKeyMap`, 8 bytes per column) built from the layout XML's `row_col`
(`row#col`); the values are the HID usage codes in the XML `code` attribute
(0x29 Esc, 0x64 for the ISO `<`, 0xAF for Fn); `key_index == light_index` is
only the LED slot used in the frame. The ND75 ISO XML has 81 keys, 17 columns
by 6 rows (row 4 starts at column 0 with Left Shift; column 13 is skipped in
rows 3 and 4). Lookups in the per-key arrays are indexed by HID code in
arrays of 140 entries spaced 0x230 apart, so the modifier codes (0xE0..0xE7)
spill into the neighbouring array: a quirk any exact port would have to copy.

**What would settle the open points:** a live capture of the driver's `04 20`
stream while Static On / Colorful Fountain runs (gives the true speed and
brightness scale and settles the 16 ms tick), and a read of the library's
speed slider range. The exact algorithms for modes 4 to 12 (apart from 6 and 8)
need the same table-by-table reading as 6 and 8; the tables are all at the
RVAs above in the UI library.

### Round 11: can stored pages be read back over 2.4G? (static, nothing sent)

Question: is there any way to get the base keymap (0x9400), Fn keymap
(0xAC00), per-key colours (0x9C00), settings (0x9000), macros (0xA000..) or
lighting state back through the dongle? Sources: the V1.03 image (updater
offset 0x1baa4c, word sum 0x25FD), `DeviceDriver.exe` (call filter undone),
the updater's embedded zip. Addresses are firmware offsets or driver VAs.

**Verdict: proven impossible with this firmware (H).** The keyboard never
puts the contents of any user page on the wire to the radio module, so
neither the dongle nor any command can return them. Proof in four parts:

1. *Only one link to the module, and every frame on it is accounted for.*
   The firmware has one UART (base 0x40054000, literal at 0x13c2c). Bytes
   leave only through 0x13bde (writes byte 0 of the TX buffer 0x2000260e,
   the ISR at 0x13b28 sends the rest). That buffer has exactly three code
   references (0x442c, 0x4464, 0x4704), all in the frame builders at
   0x4448..0x475c plus the reply sender at 0x47e0. Complete list of frames
   the keyboard sends to the module:

   | Header | Payload | Source |
   |---|---|---|
   | `A6 00 A6`, `61 0D 0A` | fixed | link handshake |
   | `A1` | 8 bytes, boot keyboard report (RAM 0x20000099) | key presses |
   | `A2` | 14 bytes, NKRO report (RAM 0x20001380) | key presses |
   | `A3` / `A4` | consumer 2 bytes / system 1 byte | media keys |
   | `A5` | 1 byte, 0 or 0x10 | state flag |
   | `A6` | 1 byte, a link command code (0x11, 0x30, 0x31..0x35, 0x52, 0x53; set at 0x4a82..0x4afe) | Fn+Q/W/E/R, pairing |
   | `A7` | 1 byte, battery percent (state +0x11, set at 0x4a38) | battery |
   | `A8` | 5 bytes, mouse report (RAM 0x2000008c) | mouse keys |
   | `A9` | the ROM constant `ND75` (0x148cc) | BT name |
   | `AB` | 3 bytes from 0x20000080: only ever `A6 FF 01` / `A6 FE 02` (written only at 0x1bc..0x2e0) | link events |
   | (resend) | copy of the last frame (0x4420 -> 0x20001417) | retry |
   | `91` | the 32-byte radio reply buffer 0x20001479 | reply to an `0x81` frame |

   None of these reads flash above 0x8F80. The `AB` and HID frames carry
   only what a key press produces.

2. *The reply buffer is separate from the received frame and is zeroed.*
   0x5672..0x568a copies the received frame into 0x20001499 and at the
   same time **zeroes** the reply buffer 0x20001479 (32 bytes); 0x568c..0x569a
   then copies only bytes 0..2 (cmd, len, chunk) into it; 0x569c sets the
   send flag 0x20000142; 0x5b9c puts the byte sum in `[31]`. The only
   other writes to the reply buffer in the whole image are
   cmd `02` (0x56f2: 28 bytes from flash **0x8F80**) and cmd `20` (0x59fc:
   RAM byte 0x200000ED, battery percent, into `[3]`). The reply buffer's
   only literal is 0x4b5c (the sender); no other base pointer reaches it
   (literals 0x200013f0..0x200014b8 checked; the closest, 0x20001459, is an
   unrelated SPI read buffer at 0x4dea). So the Round 9e line "sends the same
   buffer back" is not exact: **a write's reply is `cmd len chunk`, 28 zero
   bytes and the sum** (`[31] = cmd+len+chunk`), generated by the keyboard,
   not an echo of the data. Unknown command bytes (anything not 02, 03, 05,
   07, 09, 0B, 0C, 0D, 0F, 1F, 10, 12, 14, 20, 7F, 8x) do nothing and get the
   same zero reply (0x56f0). The `0x81` handler is only called when the link
   mode byte (0x200000dc+2) is 2 (0x49d2), i.e. not over Bluetooth.

3. *The two reads have no address.* Cmd `02` ignores len and chunk and always
   copies 0x8F80..0x8F9B. Cmd `20` always reads one RAM byte. Neither can be
   pointed elsewhere.

4. *The info page is a constant of the firmware image.* 0x8F80 has two
   references in the image (0x4258 for USB `0x05`, 0x5a5c for radio `02`),
   both reads. No radio or USB write can reach it (the lowest radio write
   base is 0x9000; chunk offsets only add). Its 28 bytes are the image
   bytes `40 30 00 00 b5 36 a7 2b 03 01 ff ff` and 16 zeros (VID 36B5, PID
   2BA7, version 1.03): the same as the owner's hardware reply in Round 9b.
   Nothing user-configurable is in it.

**Write acknowledgement (H).** There is none beyond the generated header.
The send flag is set *before* the write runs (0x569c), and the page writer
0x1eae spins forever (0x1ef0 `b .`) if the flash write fails, so a failed
write hangs the keyboard instead of producing an error reply. A matching
`cmd len chunk` reply only means "frame received with a good sum".

**Driver (H).** `0x44f4d0` copies the 0x21-byte reply back into the caller's
buffer, but of its 16 callers (0x4145bc, 0x4190c6, 0x41922b, 0x4238a1,
0x423976, 0x423c47, 0x42b237, 0x42e0ff, 0x432ca0, 0x4345fa, 0x43496c,
0x435101, 0x435875, 0x44be10, 0x44c09b, 0x44c17d) only the battery poll
0x435875 looks at it (`[0]==0x20`, `[3]` percent). 0x44f670 sends `02` only to
recognise the dongle during enumeration (0x44fc73) and discards the data.
The other raw read (0x4511e0) callers are the 200 ms link-event poll
(0x4351f6) and the 4097-byte screen write (0x44f1b0, over USB). So the
driver never reads a page through the dongle: like the app, it keeps its own
copy (the SQLite profile tables of Round 8) and only writes.

**Dongle firmware (not found after checking).** The updater holds the V1.03
image (raw, 0x1baa4c) and a zip with `SN32F290.hex` (a "SONiX USB KEYBOARD"
0C45:8801 build with screen glyphs: another keyboard, not a receiver), BMPs
and the ISP ini files (ISP PIDs 0C45:7140/7141 only). The driver's LZMA
stream has no ARM vector table, no `.hex`/`.bin` and no 0C45:FEFE; its one
"Dongle" string is the 05AC:024F entry in `config.xml`. No `45 0C FE FE`,
"Dongle" or "Receiver" in the updater either. Even a dongle that cached
frames could only hold what was written through it, because by part 1 the
keyboard never sends page contents.

**What is left (not a read).** Key presses over 2.4G produce normal HID
reports that reflect the stored keymap, so a keymap could only be "read" by
pressing every key, which is not useful. Whether the USB command channel
answers while the cable is plugged in for charging in 2.4G mode was not
checked here; that would be a USB read, not a radio one.

**How sure / what would settle it.** H for the firmware (every path read
by hand, all references to the buffers enumerated). A cheap hardware
confirmation, with commands the app already sends: the reply to any radio
write (for example the lighting write of `probe_dongle -- rgb`) should be
`05 01 00`, 28 zero bytes, then `06`. A different firmware version could
add a read command; this applies to V1.01 and V1.03 (same code). No probe
mode was added, because there is nothing new and read-only to test.

### Confirmed on the owner's hardware (2026-12-20, after round 10)

Over the 2.4G dongle (0C45:FEFE), written from the app and checked by the
owner: keymap, settings, clock sync, macros, per-key colours, lighting modes
and music bars. The app's Audio source drop-down and the Mouse scroll
direction also work. Live lighting over USB works; its random freeze is
counted as probably fixed by the round 10c changes (not proven; it was
random). Link events seen from the real dongle with `probe_dongle -- listen`:
`05 a6 fe 02` at 59.8 s and `05 a6 ff 01` at 62.1 s (about to sleep, then
awake). They arrive on **interface 2** (the keyboard-report interface, vendor
page 0xFFFF collection), not on 3 or 4. The app does not use them: a header
"Asleep" indicator was built and removed again (it is hardly ever visible,
since waking the keyboard to reach the window clears it). Bluetooth
configuration does not work with the current Windows driver.

## Round 12: idle timer and sleep (static; V1.03 image, nothing sent)

Question: over 2.4G the keyboard sleeps after its sleep setting and then the PC
cannot write to it. Can the app keep it awake while it writes, or know it must
wake it? Source: the V1.03 image (updater offset 0x1baa4c, word sum 0x25FD,
re-extracted and re-disassembled; byte-identical to the image used in earlier
rounds). Addresses are firmware offsets. Confidence tags H / M / L as before.

### Verdicts

| # | Question | Verdict | Conf. |
|---|---|---|---|
| 1 | Is there one idle counter, and what are its units and thresholds? | Yes: word `0x20000100`, one unit = 100 ms. Setting `[6]` = 0 off, 1 -> 600 (60 s), 2 -> 3000 (5 min, also the forced value for anything >= 4), 3 -> 18000 (30 min). | H for the code and the 100 ms tick; M for "48 MHz" (see below), but the owner's capture fits it exactly |
| 2 | Does a radio frame reset the counter? | **Yes, every radio command except `0x20` (battery read) and `0x0B` (music bars).** That includes the harmless read `0x02` and all the write commands. Replies/echo do not matter; a frame with a bad sum also resets it. | H |
| 3 | Do key presses reset it? | Yes: every debounced key change (press and release) calls the reload; while a key or modifier is held the countdown is paused. | H |
| 4 | Do the link events `05 A6 FF 01` / `FE 02` reset it? | No. They are outputs of the timer, not inputs. `FE 02` = counter reached 2 (0.2 s before sleep), `FF 01` = sent right after waking. (The module's own events `5B 32`, `5B 33` reload it; `5B 22` sets it to 100 = 10 s; `5B 31` pauses it, see below.) | H code, M meaning of the module events |
| 5 | Can a frame sent while the MCU is in deep sleep wake it? | By design anything that raises an enabled interrupt wakes it (the UART interrupt stays enabled), but the first frame is almost certainly lost or garbled, and whether the radio module even forwards a frame while the MCU sleeps is not in this image. Treat a frame to a sleeping keyboard as lost; only a key press is a sure wake. | M that the UART IRQ can wake it, M-L that the frame survives (verdict: lost); the hardware test below settles it |
| 6 | USB mode, plugged in: does it sleep? | In USB mode (mode byte 0) the sleep setting is not used at all. The keyboard sleeps only when the USB bus is suspended (host asleep / port suspended) and at least ~28 s after the last wake. A host that is awake and polling never sleeps it. | H for the code path, M for the meaning of the bit tested (bus suspend) |
| 7 | 2.4G with the cable also plugged in (charging)? | No code in the idle routine looks at USB power; the mode byte only changes by Fn chords. So it should still use the 2.4G timer and still sleep. Not tested. | M |

### Evidence

**Time base (H code, M clock).**

* SysTick reload is 23999 (`0x6fa4`, enabled with CSR = 7 at `0x6f58`). The ISR (`0x6f68`, vector 15 = `0x6f69`) calls `0x900`, which counts the byte `0x20000000+0` to 4 and then sets flag `+2`; the main loop (`0x42a..0x53e`) counts flag `+2` into byte `+6` and at 0x32 (50) sets flag `+5`. So flag `+5` = 4 x 50 = 200 SysTicks.
* The idle routine `0x194` (and the USB variant `0x2e4`) run once per flag `+5` and clear it. At 48 MHz one SysTick is 0.5 ms, so one idle tick is **100 ms**. The core clock after `SystemInit` (`0x14052`: PLL, then CLKCFG = PLL) is not read out of the PLL register, but 48 MHz is supported by two other facts: the UART divisor `0x1a` = 26 written at `0x13b9a` gives 48 MHz / (16 x 26) = 115 385 baud, and `0x13fa8` compares against 12/16/24/48 MHz constants.
* **Owner's capture (2026-12-20, Round 10 table):** `05 a6 fe 02` at 59.8 s and `05 a6 ff 01` at 62.1 s after the listen started. That is 600 ticks - 2 ticks = 59.8 s after the last key press (pressing Enter on the same keyboard to start `probe_dongle` is the reset), i.e. the 1-minute preset, 100 ms per tick, and `FF 01` at the next key press. This is the best confirmation of the whole timer (H for the numbers, given the owner's setting was 1).

**The counter (H).**

* Reload routine `0x4380`: reads setting `[6]` (`0x200000ee`): 0 -> counter untouched (and the countdown never runs, because `0x1d6`/`0x84a` skip when `0xee` is 0); 1 -> `0x258` = 600; 3 -> `0x4650` = 18000; anything else -> `0xBB8` = 3000 and the byte is rewritten to 2. After that, at `0x4398`: **if the link flag `0x200000eb` is 0 the counter is set to `0x64` = 100 (10 s)** regardless of the preset. (So an unlinked 2.4G keyboard sleeps 10 s after the last activity.)
* Countdown in `0x194..0x234` (modes 1 and 2): per 100 ms tick, it decrements `0x20000100` only if all of these hold: `0x200000e0` == 0, `0x200000ee` != 0, boot report byte 0 (modifiers) and byte 2 (first key slot) at `0x20000099` / `0x2000009b` are both 0. When the counter hits 5 in mode 1 (Bluetooth) it sets `0x200000e9` / `0x200000fd` = 0x55 (BT-specific, not decoded); **when it hits 2 in mode 2 with link flag `0xeb` set it queues `05 A6 FE 02`** (`0x20e..0x224`); at 0 (or when the "sleep now" flag `0x2000010e` is non-zero, set by something outside this analysis) it runs the sleep sequence at `0x234`.
* `0x200000e0` is set to 1 by `0x43f8` (called for module event `5B 31`) and cleared for `5B 32`. While it is 1 the idle countdown is paused. Meaning of `5B 31` is not known (searching / re-pairing?); L.
* Other writes to the counter: only `0x4380` and module event `5B 22` (`0x4906`: counter = 100). Only two literal references to `0x20000100` exist (`0x1c6`, `0x836`).

**Who calls the reload `0x4380` (H):**

| Call site | What it is |
|---|---|
| `0x3190` | start of the key-event handler `0x318e`, called from the debounced matrix scan (`0x36e6`) for **every changed key**, press and release |
| `0x49f2` | after the radio-frame handler `0x5644` returned (see below) |
| `0x586a`, `0x5acc` | inside `0x5644` for two of the write commands (redundant with `0x49f2`) |
| `0x3cc8` | after a USB settings page write |
| `0x493a`, `0x494c` | module events `5B 32` (link up) and `5B 33` (link lost): `0x4380` runs after the link flag is set / cleared, so a link loss turns the counter to 100 |
| `0x2bc`, `0x8f2` | the wake path (after `wfi`) |
| `0xb104`, `0xb75a` | boot / re-init |
| `0x1192e`, `0x11a7c`, `0x11a9c`, `0x11bc2` | the on-screen menu (screen activity) |

**Radio frames (H).** The 34-byte module frame (`0x81`, command, len, chunk, 28 data, sum) is dispatched in the receive state machine at `0x4966..0x49f6` when the state byte `0x2000025b` is `0x22`:

* `0x49d2`: only if the mode byte `0x200000de` is 2 (2.4G) does it call `0x5644`; in any other mode the frame is dropped.
* `0x49e6..0x49f2`: after the handler returns it loads the command byte of the received frame (`0x20001499`) and **returns without reloading only if it is `0x20` or `0x0B`**; every other value, including `0x02`, unknown commands and frames the handler rejected for a bad sum, falls through to `bl 0x4380`. So `0x02` (28 bytes of the info page, no side effect) is a free keep-alive; the battery read the Windows driver polls does **not** keep the keyboard awake, and neither does the 30 ms music stream (`0x0B`).
* The reload happens after the handler, so a long write cannot be cut off by its own timer unless the gap between two frames exceeds the whole timeout (at least 60 s, or 10 s while unlinked).

**Sleep entry (`0x234..0x29e`, duplicated at `0x87a..0x8da`) (M, peripheral names inferred from addresses only).**
SysTick off (`CSR = 0`), NVIC IRQ19 disabled (`0x98c`), peripheral clock bits 5-8 and 10 of `0x4005e000` cleared (`0x13782`), matrix/LED ports reconfigured (`0x60c0`, `0x386c`, `0x39b0`, `0x7c66`), USB off and the core switched back to the 12 MHz internal oscillator with the PLL disabled (`0x1096`), GPIO edge interrupts armed on three ports (`0xdba`: IRQ31, IRQ30 and IRQ28, pin masks `0xC0400`, `0x8C006`, bit 19) and `[0x40032040] = 2` (probably the PMU sleep request, L), then `wfi`. The UART clock bit (bit 18 of `0x4005e000`) is not cleared and the UART interrupt (IRQ8, enabled once at `0x13bb6`, never disabled in the image; only IRQ19, 25, 6 and the three GPIO IRQs are ever touched) stays enabled. No UART frame is sent to the radio module on the way into sleep except the `AB` link report (`FE 02`); there is no "module sleep" frame in the Round 11 table, so the module stays powered and linked (M-H).

**Wake path (`0x29e..0x2e0`).** There is no check of what woke the CPU: after `wfi` it clears `0x40032040`, restores clocks (`0xeec`), ports (`0x393c`), SysTick (`0x6f58`), runs `0x4380`, and sets `0x2000010a` = 0x118 (a post-wake timer, purpose not traced). In mode 2 with link flag `0xeb` set it then queues `05 A6 FF 01` (`0x2d0..0x2e0`). So any enabled interrupt, key (GPIO) or UART, does a full wake.

**Why the first frame is lost (M-L; superseded by Round 15: the core runs at about 8 kHz for 15-20 ms after waking).** In sleep the core runs from the 12 MHz oscillator, but the UART divisor stays at 26, so a 115 200 baud byte is sampled at about 28.8 kbaud: the first characters of a frame arrive as garbage or framing errors (the UART IER `0x317` has the receive-line-status interrupt on, so that may still raise IRQ8 and wake the CPU), and the PLL needs time to lock again (`0x14052` busy-waits for it) while the rest of the 34 bytes arrive. The receive state machine then holds a partial frame until its own time-out. A second frame some hundreds of milliseconds later should land on a fully awake MCU. None of this can be proven without hardware; what the radio module does with a frame while it knows the MCU is asleep is outside this image.

**USB mode (H code).** The main loop (`0x7f0..0x802`) calls `0x194` when `0x200000de` != 0 and `0x2e4` when it is 0. `0x2e4` never reads the sleep setting: it counts `0x20000108` down from 280 (28 s, reloaded by wake) or 100 (`0x116ce`), and sleeps only if `0x200012e8` bit 1 is set (set at `0x1326` by the USB interrupt handler `0xf06` on the third status bit, i.e. very likely bus suspend) or `0x200000ac` is non-zero (not resolved, L) while that counter is 0. A host that keeps the bus awake keeps the keyboard awake; a Linux/Hyprland host does not suspend an HID device by default (autosuspend off for HID), so in practice USB mode never sleeps.

### Plan for the app

1. **Keep-alive while a session runs.** While any 2.4G write session, live-lighting or music stream is active, send one `0x02` info read every 15 s (and one at the start of the session). It is one 32-byte frame, has no side effect, and by `0x49e6` resets the idle counter at every preset (the shortest is 60 s). Do not use the `0x20` battery read for this and do not count the `0x0B` stream: neither resets the counter, so music mode without keep-alive stops after 1/5/30 minutes. Stop sending it when the session ends so the keyboard can still sleep.
2. **Detect "asleep" instead of guessing.** The app already can read interface 2 (`probe_dongle -- listen`); `05 a6 fe 02` = going to sleep, `05 a6 ff 01` = awake. Use them only as a hint (they are only sent when the link flag is set and only in 2.4G). Do not use them to block writes: a missed event must not lock the UI.
3. **Probe before a session.** Send `0x02` first. If the echo-style reply (`02 ...` with `36 b5 a7 2b`) comes back within about 300 ms the keyboard is awake and linked: go on. If not, retry 2 or 3 times at about 0.5 s; if there is still no reply show one sentence ("The keyboard seems to be asleep. Press any key and try again.") and wait for `FF 01` or a successful `02`, then continue. Do not report an error from the first frame alone, since it is expected to be lost on a sleeping keyboard.
4. **No synthetic wake.** There is no radio command that wakes it for sure; a key press is the only certain wake. Do not try to wake it by sending writes.
5. **Settings UI.** Setting `[6]` presets are now known to be 60 s / 5 min / 30 min (the capture matches the 1 min preset), so the labels can say minutes. Document that "Off" (0) means the 2.4G keyboard never idle-sleeps (it only dims/sleeps by other means) and note that an unlinked keyboard sleeps after 10 s regardless of the setting.
6. **USB:** nothing to do, there is no idle timer there.

### Read-only hardware test (nothing is written except what the tool already sends)

Uses `desktop/nd75-protocol/examples/probe_dongle.rs` unchanged. `send IFACE` sends exactly two read frames, `0x02` then `0x20`; `listen SECONDS` only reads (interface 2 for the link events, run it as a user that may open `/dev/hidraw` of the dongle). Keyboard on 2.4G, sleep preset 1 (1 min) so a run is short. Open two terminals; use for `send` an interface that `listen` is not using (`listen` printed which interfaces it opened) so replies are not stolen.

* **T1, baseline (already done by the owner):** press a key, start `listen 150` right away, touch nothing. Expect `fe 02` at about 59.8 s. Repeat once and note the time; this confirms 100 ms per tick and the preset.
* **T2, does a read keep it awake?** Press a key, start `listen 150`. In the second terminal run `send IFACE` at 20 s, 40 s, 60 s, 80 s, 100 s (each run sends `02` and `20`). Prediction: no `fe 02` for the whole 150 s; the first `fe 02` appears about 60 s after the last `send`. If `fe 02` still appears at about 60 s from the start, the radio frame does not reset the counter and the static result is wrong.
* **T3, wake or lost?** Press a key, start `listen 150`, wait for `fe 02`, then do not touch the keyboard for 10 s. Run `send IFACE` once and note (a) whether `send` prints a reply, (b) whether `ff 01` appears on `listen`, (c) the time. Run `send IFACE` again 1 s later. Readings: no reply to the first and no `ff 01` = lost, the module does not wake the MCU (and a key press afterwards still gives `ff 01`); `ff 01` but no reply to the first, reply to the second = wakes but the first frame is lost (the plan above handles it); reply to the first = it is processed (then step 3 of the plan is only a safety net). Finish by pressing a key and noting `ff 01`.
* **T4, which command keeps it awake?** Needs a tiny change that is not made here: a probe mode that sends only `0x02`, or only `0x20`, (a command filter on `send`). Then repeat T2 with only `0x20` (prediction: `fe 02` at about 60 s after the last `send`, i.e. the battery read does not help) and with only `0x02` (prediction: stays awake). T2 with the unchanged tool already proves the combination; T4 only separates the two.
* **T5, cable plugged in while on 2.4G:** with the USB cable attached and the keyboard still on 2.4G, run `listen 150` after a key press and see whether `fe 02` still comes at about 60 s. Prediction: yes (M).

### Not settled

* The pin mapping of the three GPIO wake ports (is the radio module's UART RX or a module-wake line one of them?). It would need the board netlist; the image only shows pin masks.
* What the module does with an air frame while the MCU is asleep (module firmware is not in the image or the updater).
* The exact meaning of module event `5B 31`/`5B 22`, the flags `0x200000ac`, `0x2000010e` and `0x2000010a`, and `[0x40032040]`.
* Whether the PLL really gives 48 MHz (supported by the baud divisor and the owner's 59.8 s timing, not read out of a register).
* Bluetooth: the counter hits 5 sets `0x200000e9`/`0x200000fd`; the BT sleep behaviour was not traced.

## Round 13: driver real-time effects (static; UI library `mui.dll`, nothing run or sent)

Source: the seven update functions of `CustomLightMode::UpdateLightEffect`
(RVA 0x23C40), disassembled from the call-filter-undone library. Ported in
`desktop/nd75-app/src/live_fx.rs`; the old lookalikes are gone. Tables were
read from `.rdata` (file offset = VA - 0x10000000 - 0xAA000 + 0xA8A00); the
port was checked against an independent script that walks the same counters.

**Common frame (H).** One update runs all ten animators; each does nothing
unless the colour flag (+0x250) is set, which the constructor sets to 1 and
nothing ever clears. The update fires every `+0x214` timer ticks (the existing
`driver_steps`: divider `15 - speed`, 16 ms tick; the driver's slider is 0..15 and
goes in unchanged, so the app's 1..5 is its own scale). Every effect keeps its own counters, which free-run
from `SetKeyMap` (it calls the init functions 0x23ED0, 0x24570, 0x24940,
0x24C30, 0x24F90, 0x241C0), so the phase when a user picks an effect is
arbitrary; the app starts every effect at the init state. Keys are the
library's key list in layout-XML order (key +0x4 = HID code, +0x40 = mode,
+0x4C = enabled). The matrix is `[col * 8 + row]` = HID code from the XML
`row_col`, 17 columns (`col_count`) by 6 rows; ISO `<` is row 4 column 1 and
Left Shift column 0. The frame writer (0x427F60) sends `channel * brightness
>> 8` with brightness = key +0x48 (0..255); the global brightness slider is
not applied by these seven (they overwrite +0x48 from their own table). So
the effects ignore the app's colour picker (`uses_colour` is now only true
for Static On), and the app's brightness 1..5 is applied on top of the
driver's result. All colour wheels are the 192-entry table at 0x100AF628
with R = t[n], G = t[n+64], B = t[n+128]. Moving effects use the 96-entry
triangle at 0x100AF3A0 (0x18 up to 0xFF and back).

| App name | Library | Decoded | Colour per key | Brightness per key |
|---|---|---|---|---|
| Colorful Fountain | mode 9, UpdateSpring 0x24730 | H | ring r (9 rings of 12 HID codes around H, table 0x100AF418): wheel n = 16r + 0x40 + steps | triangle[(8r + steps) % 96] |
| Rainbow Wave | mode 10, UpdateVertical 0x24A70 | H | row: n = 0x40 + 0x20 row - steps | triangle[(T[row] - steps) % 96], T = 0, 16, 32, 48, 64, 72 |
| Following Currents | mode 11, UpdateRoll 0x24D70 | H | column c: n = base[c] + 0x40 - steps, base 0, 9, 18, ... 148 (0x100AF348) | triangle[(phase[c] - steps) % 96], phase 0, 4, 9, 13, ... (0x100AF330) |
| Peak Revolving | mode 12, UpdateRotate 0x250E0 | H | group g (45 groups of 3 HID codes, 0x100AF278): n = base[g] + 0x40 + steps | triangle[(phase[g] + steps) % 96] |
| Dynamic Breathing | mode 7, UpdateBreath 0x24260 | H | column colour from 0x100AF5E0 (stored G, R, B; a rainbow from teal through green and yellow to red and blue, 17 entries) | one 128-step swell (0x100AF560), same for all keys |
| Starlight | mode 4, UpdateStar 0x23D80 | H structure, M random | palette colour (107, 0x100AF108), new one each cycle | per-key down-counter 255..0 (start values 0x100AF841, every second byte, in XML key order), brightness = counter, 256 updates per cycle |
| Fluttering | mode 5, UpdateRain 0x23F90 | H structure, M random | each key takes a new random palette colour when a moving bit passes it | 0xFF (the init loop 0x23ED0 fills a per-key 0xFF array nothing reads; key +0x48 is 0xFF from SetKeyInfo, M) |

Notes and limits:
* **Random effects (Starlight, Fluttering).** The library picks
  `palette[fold((rand() + n) & 0x7F)]` (`n` a counter 1..100; 107 to 127 fold
  back by 106). The library calls `srand(0xE8)` before every `rand()`, so the
  number is always 796 and both effects are exact in the app (see
  `DRIVER_DECODE.md`; the "M random" in the table above is settled). Fluttering: one bit
  per column (mask table 0x100AF6E8) shifts left each update and resets to 1
  after bit 6, so it has 7 positions per column (row 0 to 5 and one off the
  board); the key under it is recoloured. The app starts both effects late
  enough that every key already has a colour.
* **Keys not in the driver tables** (H): Colorful Fountain's rings are for a
  104-key board, so the ISO `<` (0x64) and `#` (0x32) are in no ring and stay
  dark, as in the driver. Codes 0xE4 and 0xE6 are in two rings; the later one
  wins (both loops overwrite). All other 79 keys are covered; Peak Revolving
  covers all 81.
* **ANSI** (M): only the ISO layout XML is in the installer. The ANSI `\` key
  (LED 67) is mapped to HID 0x31, row 2, column 14; everything else about ANSI
  is the ISO data.
* **State after n updates** is taken as init +/- n (the driver updates before
  it shows, so the true value is off by one; invisible).
* **Mode names** (M): Colorful Fountain = 9 (Outward), Rainbow Wave = 10
  (Scrolling), Following Currents = 11 (Rolling), Peak Revolving = 12
  (Rotating), Starlight = 4 (Glittering), Fluttering = 5, Dynamic Breathing
  = 7, from the order of the language-file ids. The library functions are
  also what the Custom Light page runs per key, so whether the driver's
  real-time page runs them unchanged is unconfirmed until a capture of its
  `04 20` stream.
* Other mode details found: the library's Static On branch (UpdateConst) only
  runs when the colour flag is 0, which never happens, so the real-time Static
  On colour comes from the UI, not the library.

## Round 14: exact effect preview

* `desktop/nd75-protocol/src/fwlight/` is a Rust port of the keyboard's own lighting engine
  (reference model and emulator notes in `FIRMWARE_LED_EXACT.md`). Its tests replay all 74 golden
  vectors in `led_vectors.json` tick for tick. The tables are generated from that file by
  `tools/gen_fwlight_tables.py`.
* The Lighting tab preview (`nd75-app/src/fw_preview.rs`) runs it at 2000 ticks per second and
  shows each key's compare value (max 253) as colour plus strength. Clicking a key in the
  reactive modes (Single on/off, Explode, Launch, Ripples) acts as a key press for 0.4 s.
* Not exact: the random colours (a free generator is used), indicator LEDs, and the exact screen
  brightness (an assumption: strength = value / 253 over the key). Untested on the owner's screen.
* The vector harness sets a colour index after the state packet and re-runs the mode init; the
  app always sends colour index 0xFF, so the index paths are only reachable on the keyboard itself.

## Round 15: corrections from the SN32F290 manual

Details and page numbers: `SN32F290_MANUAL_CHECK.md`. Coverage numbers and what is still open:
`FIRMWARE_COMPLETENESS.md`. These override older lines in this file and in the maps.

* `0x40042000` is the pin-mux block (PFPA), not a timer. All five timers run at 0.5 us per tick;
  the scan timer counts 256 ticks (128 us), about 150 us with interrupt cost, so the matrix
  refreshes at roughly 300-340 Hz (M, from an emulator cycle model; a scope would settle it).
* PWM duty is value/256, linear, no gamma in hardware. 253 is 98.8 % on.
* Sleep: before WFI the core runs from the ~32 kHz internal low-speed oscillator divided by 4
  (IHRC and PLL off), not from 12 MHz. Deep sleep wakes only on GPIO, RTC, LCD, CT16B5 and
  reset; the UART cannot wake it. The first radio frame is lost because the core runs at about
  8 kHz for 15-20 ms after waking, not because of a baud mismatch. USB suspend uses plain Sleep
  mode, which any interrupt wakes. The keep-alive design stands.
* IRQ0 is the 5 V noise detector (not a wake pin); IRQ6 is the SPI0 DMA interrupt (not the UART);
  `0x40062000` is the flash wait-state register; `0x4005C048` is the USB EP1 buffer offset;
  the nRF24-style pins are P3.5/P3.6 (also the SWD pins), not P4.
* Radio UART: 48 MHz / (16 x 26) = 115 385 baud (+0.16 %), on P1.6/P1.7.
* Chip is very likely the SN32F299 in the 80-pin package (pins P0.18, P0.19, P1.19, P3.19 are
  used and exist only there).
* Slide-show timer unit is 2 ms. Screen states never time out by themselves (emulated 300 s).
* Fn-swap tables are at `0x1477C`, `0x147C2`, `0x14808`, `0x1483E` (70 bytes each).
* Driver opcode `0x2B` was a false positive. The ND75 has no picture pack in the updater or the
  driver: the pictures live only on the keyboard's external flash chip.
* Owner's call: Single off (firmware mode 2) is left out of the Lighting tab's effect list because it
  is too faint to be useful. A keyboard already set to it keeps it shown. To bring it back, change
  `HIDDEN_MODE` in `lighting.rs`.
