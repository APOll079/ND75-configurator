# Cross-check: third-party AK980 PRO notes against the ND75 firmware and driver

Source checked: a reverse-engineering document for a **different product**, the
AJAZZ AK980 PRO, from another project:
<https://github.com/Aiacos/ajazz-control-center/blob/develop/docs/protocols/keyboard/ak980pro_vendor.md>
(called "the AK doc" below). It describes that product's `DeviceDriver.exe`,
which comes from the same OEM driver family as the ND75 ISO Driver 1.0.0.0. A
second file from the same project (`microdia_dongle.md`, a stub about a
`0c45:7016` receiver) has nothing to test against the ND75 and is only
mentioned in section 5.

The AK doc was treated as a set of claims to test, nothing more. Its function
names, byte orders and confidence marks were not trusted. Only short fragments
are quoted.

Our material, all static or emulated, nothing run on Windows, nothing sent to a
device:

* ND75 ISO firmware V1.03 (updater file offset `0x1BAA4C`, 262,144 bytes, word
  sum `0x25FD`), in the Unicorn harness `tools/fw/`.
* `DeviceDriver.exe` from `ND75_ISO_Driver-1.0.0.0.exe` (Inno call filter
  undone; VA = file base `0x400000`), its `layouts/rgb-keyboard.xml`,
  `config.xml` and `language/1033.lan`.
* Earlier ND75 rounds: `FIRMWARE_NOTES.md` (rounds 7 to 12),
  `FIRMWARE_RADIO_IMAGE.md`, `FIRMWARE_UI_WIRELESS.md`,
  `FIRMWARE_COMPLETENESS.md`, and what the owner confirmed on hardware.

Verdicts: **CONFIRMED** (the ND75 driver or firmware does the same thing),
**CONTRADICTED** (the ND75 code does something different, or the claim's
meaning is wrong for the ND75), **NOT-PRESENT-ON-ND75**, **UNVERIFIABLE** (no
ND75 code or data can test it). Confidence tags as in the other docs: H = read
from code or emulated, M = one step inferred, L = guess.

A CONFIRMED byte layout says nothing about the AK980 itself. A CONTRADICTED
verdict means "not so on the ND75". The AK980 build may differ in places, but
section 2 shows that the two drivers share code down to object offsets, so a
disagreement is more likely a misreading in the AK doc than a real difference.

**Do not send anything from this file to a keyboard.** In particular, never
send the AK doc's chunk byte order (section 4). On an ND75 it turns image
chunks into keymap, settings and reset commands.

## 1. Summary

* **The two drivers share one codebase.** Every AK doc function maps onto an
  ND75 function with the same frame bytes, usually at an address `0x100` to
  `0x200` away. The connection-mode field is at object `+0x784` in both, and
  the language file has the same strings (Bluetooth note id 62, latency texts
  600-624, "Time Syns" id 827).
* **The AK doc's transport model is mostly right.** It gets the 65-byte
  feature reports with report id 0 (the 0x04 is the first data byte), the
  33-byte output reports and the 4097-byte screen reports right. It misses the
  key point: in this driver family **every 33-byte output report goes to the
  2.4G dongle**, and every 65-byte feature report goes over USB. Seen that way,
  most of its "new opcodes" are the radio twins of known USB commands.
* **Many meanings are wrong for the ND75.** It treats lighting state as "key
  mode select" and music bars as "lighting params". Per-key colours become
  "macro assignment", the USB macro write becomes the "wireless macro" path,
  link events become "profile switch", and the radio info read becomes "save".
  Its "wired/wireless" packet-size switch is really the `rgb_keyboard` flag.
* **The image chunk byte order in the AK doc is wrong for the ND75 and
  dangerous.** The ND75 driver (`0x4238C7..0x42390F`) writes
  `0x80 | i >> 16, i & FF, i >> 8`, and the firmware needs the `8x` byte first.
  In the AK doc's order (`i & FF, 0x80 | i >> 16, i >> 8`) the low index byte
  becomes the command. In the emulator, chunk 3 rewrote the base keymap page.
  Chunks 5, 7, 9 and 20 hit the lighting, settings, macro and per-key pages,
  chunk 31 zeroed both keymaps, and chunk 15 started the factory reset
  (section 4).
* **Dongle question (does `0C45:FEFE` forward `7F`/`8x`?): not settled, and the
  AK doc adds no evidence.** It does say the AK980 PRO's 2.4G variant is
  `0C45:FEFE` on `MI_03`, the owner's dongle and interface. But it never
  recognises the 33-byte path as the dongle path and reports no 2.4G test. A
  different product's driver would be weak evidence about the ND75's dongle
  even if it did (section 5). Two cheap ideas for a later, owner-run test are
  in section 6. They are emulator-checked but not run on hardware.

## 2. Address map: AK doc functions and their ND75 twins (H)

Built with `tools/fw/drv_frames.py`, which lists the constant bytes stored
into each frame before every call to a send wrapper. Wire offsets count the
report id as byte 0. Values in brackets are computed at run time.

| AK doc | ND75 driver | Wrapper (ND75) | Frame(s), wire offsets | Mode gate (ND75) |
|---|---|---|---|---|
| `FUN_0044eed0` "65 B workhorse, no readback" | `0x44EDB0` | SetFeature `0x451320`, optional GetFeature `0x4513C0` | report id 0, caller's 64 bytes from offset 1; with the third argument set, reads back and needs reply `[4]` (= caller `[3]`) `== 1` | USB |
| `FUN_0044f0c0` | `0x44EFA0` | same, Sleep(5) around, one resend on `FF` | as above | USB |
| `FUN_0044f2d0` 4097 B | `0x44F1B0` | WriteFile + read | `0x72` image chunks | USB |
| `FUN_0044f3a0` streaming reader, 360 ms | `0x44F280` (timeout `0x168` at `0x44F441`) | | `F5` read-back | USB |
| `FUN_0044f5f0` 33 B | `0x44F4D0` | WriteFile `0x451100`, read `0x4511E0` | `00 cmd len chunk d0..d27 sum`; sum of bytes 0..31 into **byte 32** (`0x44F540..0x44F54B`) | 2.4G only |
| `FUN_0044f790` "0x02 save" | `0x44F670` | | `00 02 00 00 .. sum`; reply must echo `02 00 00` | 2.4G (enumeration, `0x44FC73`) |
| `FUN_00451300` reader strips a leading 0 | `0x4511E0` (`0x4512C3`) | | | |
| `FUN_00414020` "sleep timer" | `0x4141A0` | `0x44EDB0` | `04 18`; `04 17 [8]=01`; data `00 01 ..` (settings page) `AA 55` at 62/63; `04 02` | USB (`+0x784 == 0`, `0x4344EB`) |
| `FUN_00414290` "settings batch 07 10" | `0x414410` | `0x44F4D0` | `07 10 00 00 01 [flags] [fn] [sleep] . [debounce] .. AA 55` at 18/19 | 2.4G (`0x43450A`) |
| `FUN_004183a0` "alt remap 11/27" | `0x418550` | `0x44EDB0` | `04 18`; `04 [11/27] [8]=09`; 9 packets; `04 02`; `04 F0` | USB (`0x43484E`) |
| `FUN_00418c40` "remap chunk 10/12" | `0x418DF0` | `0x44F4D0` | `[10/12] [1C, last 10] chunk 0..0x14`, Sleep(2), `AA 55` at page end | 2.4G (`0x434878`) |
| `FUN_00417ff0` key encoder | `0x4181A0` | | 4-byte entries (section 3.7) | |
| `FUN_00422920` "TFT alt" | `0x422AC0` | `0x44EDB0` + `0x44F1B0` | `04 18`, `04 72 ..`, 4097-byte chunks, `04 02` | USB (`0x434555`) |
| `FUN_004231c0` "TFT primary" | `0x423360` | `0x44F4D0` | `7F 03 00 [sel] [n0 n1 n2]`; chunks `[80\|i>>16] [i] [i>>8] d0..d27` | 2.4G (`0x434567`) |
| `FUN_004238e0` time sync | `0x423A80` | `0x44EDB0` | `04 18`; `04 28 [8]=01`; data `00 [sel+1] 5A YY MM DD hh mm ss` `AA 55` at 62/63; `04 02` | USB (`0x434813`) |
| `FUN_00423a10` "LCD-aware time sync 0C 10" | `0x423BB0` | `0x44F4D0` | `0C 10 00 00 [sel+1] 5A YY MM DD hh mm ss 00 dow .. AA 55` at 18/19 | 2.4G (`0x43482B`) |
| `FUN_00427db0` "per-key upload 20 04" | `0x427F60` | `0x44EFA0` | `04 20 [8]=8 or 3`, bulk, `04 02` | USB live stream |
| `FUN_004329a0` | `0x4328C0` | `0x44EFA0` | same | USB (`0x433465`) |
| `FUN_00432be0` "lighting params 0B 1C" | `0x432B00` | `0x44F4D0` | `0B 1C 00 [lit] [rest] . [15 levels]` | 2.4G (`0x433484`) |
| `FUN_0042ae80` "F5 read-back" | `0x42ADB0` | `0x44F280`, `0x44EDB0` | `04 F5 [8]=9 or 3`; then `04 02` | returns at once unless `+0x784 == 0` (`0x42ADE0`) |
| `FUN_0042b0a0` "RGB mode commit" | `0x42AFD0` | `0x44EDB0` | `04 18`; `04 13 [8]=01`; data `AA 55` at 14/15; `04 02`; `04 F0` | USB (`0x43446B`) |
| `FUN_0042b240` "05 10 key-data alt" | `0x42B170` | `0x44F4D0` | `05 10 00 [state 16 bytes] AA 55` at 18/19 | 2.4G (`0x43448A`) |
| `FUN_0042d690` "wireless macro 19/15" | `0x42D5D0` | `0x44EDB0` | `04 19`; `04 15 [8]=n`; packets; `04 02` | **USB** (`0x434443`, `+0x784 == 0`) |
| `FUN_0042dc10` "macro data 09 1C" | `0x42DB50` | `0x44F4D0` | `09 1C chunk`, 28 bytes each, last one shorter, `AA 55` after the data, buffer `0xE00` | **2.4G** (`0x43444F`) |
| `FUN_004340c0` "LCD-mode commit" | `0x433FD0` | `0x44EDB0` | `04 18`; `04 13`; data; `04 02`; `04 F0` (the USB half of `0x434900`) | USB |
| `FUN_004349f0` "05 01 key mode select" | `0x434900` | `0x44F4D0` | `05 01 00 [state 28 bytes]`, `AA 55` at 18/19 | 2.4G |
| `FUN_00435250` "profile-switch poll" | `0x435160` | `0x4511E0` | reads one 0x41-byte input report every 200 ms | any |
| `FUN_004358c0` battery | `0x4357D0` | `0x44F4D0` | `20 01 00`; every `0x3A98` = 15,000 ms; only `+0x784 == 2` (`0x4357E3`) | 2.4G |
| `FUN_0044b910` "macro-slot commit" | `0x44B7F0` | `0x44EDB0` | `04 18`; `04 13`; data `80 00 ..` (per-key mode); `04 02`; `04 F0` | USB |
| `FUN_0044ba20` "macro record buffer 23" | `0x44B900` | `0x44EDB0` | `04 18`; `04 23`; per-key page; `04 02`; `04 F0`; then `0x44B7F0` | USB (`0x43509C`) |
| `FUN_0044be90` "macro-to-key assign" | `0x44BD70` | `0x44F4D0` | `05 10 00 80 ..` (per-key mode), then `14 [1C/10] chunk` x 21 (or x 7) | 2.4G (`0x4350AA`) |
| (not in the AK doc) | `0x434EE0`, `0x434230` | `0x44F4D0` | `0F` and `1F` (radio resets; never send) | 2.4G |

The dispatcher that picks the USB or radio function for each page is the
switch at `0x4342FD..0x434649`. It tests `[obj+0x784]`: 0 calls the USB
function, 2 calls the radio function. Its cases are 8 macros, 9 lighting,
0xC settings, 0x10 screen, and `0x434840` / `0x4348A0` for the keymaps.

## 3. Claim by claim

### 3.1 Transport (AK doc sections 2 and 13.1)

| Claim | ND75 | Verdict |
|---|---|---|
| Report id 0, 65-byte feature reports; 0x04 is the first data byte (their hardware-verified correction) | `0x44EDB0` zeroes 0x41 bytes and copies the caller's 64 from offset 1 (`0x44EE37`); the app sends the same and works on hardware | CONFIRMED (H) |
| Three sizes: 0x21, 0x41, 0x1001 | `0x44F4D0` (0x21), `0x44EDB0` (0x41), `0x44F1B0` (0x1001) | CONFIRMED (H) |
| "Checksum byte 8 = sum of bytes 0..7" on the 33-byte path | sum of the whole frame into **byte 32**; the firmware checks its own `0x81`-frame sum and ignores this one (`FIRMWARE_RADIO_IMAGE.md` 2) | CONTRADICTED (H) |
| 33-byte send: retry once, then poll for the reply | write; on failure Sleep(10) and write again; Sleep(5); up to 20 reads with Sleep(10) until reply bytes 0..2 match cmd/len/chunk (`0x44F57A..0x44F629`) | CONFIRMED (H) |
| `0x44eed0` "no readback" | the ND75 twin reads the reply back when its third argument is set and checks `[3] == 1` | CONTRADICTED in part (H) |
| `0xB0192` = `IOCTL_HID_GET_INPUT_REPORT` | `CTL_CODE(0x0B, 100, METHOD_OUT_DIRECT, 0)` = `0xB0192` is `IOCTL_HID_GET_FEATURE`; `GET_INPUT_REPORT` is function 104 (`0xB01A2`). Their own correction box later calls it the GET ACK read | CONTRADICTED (H, from the Windows DDK definitions) |
| Reader strips a leading `0x00` | `0x4512C3` | CONFIRMED (H) |
| The 33-byte path is a generic "short report" for settings, macros, screen, battery | in the ND75 build it has 16 callers, all in 2.4G branches; it is the dongle protocol | CONTRADICTED in meaning (H) |
| "Sending 0x07 0x10 in a 65-B FEATURE report will be ignored" | true for the ND75, but because USB only parses `04`-prefixed feature reports; the `07 10` frame is a radio command | CONFIRMED in effect, reason differs (H) |

### 3.2 USB command envelope (AK doc sections 3, 4, 13.3, 13.7)

| Claim | ND75 | Verdict |
|---|---|---|
| `0x18` begins a write | firmware begin handler (`FIRMWARE_NOTES` 0) | CONFIRMED (H) |
| `0x02` "CMD_SAVE, persist RTC to NV-RAM" | `04 02` is END: it closes the transaction, and the reply carries a 32-bit sum of the data moved. Data is programmed as each packet arrives; END persists nothing. The clock is written to the RTC by the data packet itself (`0x39DC`) | CONTRADICTED (H) |
| `0xF0` "CMD_FINISH closes the envelope; add it after every commit" | the driver does send `04 F0` after lighting, keymap and per-key commits. In the firmware it saves the runtime state page `0x8000` (`0x3F8A` -> `0xDEEE`); it is not an envelope close, and ND75 writes work on hardware without it. Owner's rule: never send | CONFIRMED that the driver sends it; CONTRADICTED in meaning and in "required" (H) |
| `0x13` mode commit 18 / 13 / data / 02 / F0 | `0x42AFD0` exactly | CONFIRMED (H) |
| Mode data: `mode_id` 0..0x13 raw, `55 AA` (3.4) or `AA 55` (13.7) at 14/15, brightness and speed 0..5, direction Left 0 / Down 1 / Up 2 / Right 3 | ND75: byte 0 = **list position + 1** (0 and 0x80 = per-key), `AA 55` at 14/15, brightness and speed 1..5 (`brightness_max=5`), direction Scrolling Up 2 / Down 3, the others Left 0 / Right 1 (official configurator values, `rgb.rs`) | CONTRADICTED for the mode byte and two direction values; CONFIRMED for `AA 55` and the range (H for the app, hardware-confirmed) |
| 20 effect names and their order | same list and order as the ND75 configurator | CONFIRMED (H) |
| `0x17` "sleep timer", value at byte 9, `0x01@8` "mode flag" | `04 17` writes the settings page (begin erases `0x9000`); `[8] = 1` is the packet count; the page follows in the next packet (`0x4141A0`) | CONFIRMED for the bytes; CONTRADICTED in meaning (H) |
| `0x11` / `0x27` "alternate remap, maybe a user-2 slot or the dongle's storage" | the normal USB base / Fn keymap writes (`0x418550`, 9 packets, `[8] = 9`) | CONTRADICTED in meaning (H) |
| `0x72` bulk screen begin, 4 KB chunks | `0x422AC0` | CONFIRMED (H) |
| `0x23` "macro record buffer" | per-key static colour page (firmware: begin erases `0x9C00`); the driver then switches lighting to per-key mode (`0x44B7F0`, data byte 0 = `0x80`) | CONTRADICTED (H) |
| `0x19` / `0x15` "wireless macro upload" | the **USB** macro write: SetFeature path, only when `+0x784 == 0` (`0x434443`) | CONTRADICTED (H) |
| `0x01` version, `0x05` single-key remap, `0x08`, `0x0A`, `0x0C` layer, `0x0D`, `0x0E` (attributed to other projects) | USB `04 01` NACKs; on USB `0x05` is the info read; the ND75 driver sends none of `08 0A 0C 0D 0E` over USB | NOT-PRESENT-ON-ND75 as USB commands (H) |

### 3.3 Radio (33-byte) commands (AK doc sections 3, 13.2, 13.8, 13.10)

The firmware's radio dispatcher is `0x56A2..0x56F0`. It knows `02 03 05 07
09 0B 0C 0D 0F 1F 10 12 14 20 7F` and `8x` (`cmd >> 4 == 8`). Any other byte
gets the generated reply `cmd len chunk`, 28 zeros and the sum, and does
nothing else (emulated, section 6).

| Claim | ND75 | Verdict |
|---|---|---|
| `07 10` settings batch, wire 5 = 1, 6..8 three disable flags, 9 fn, 10 sleep, 12 delay, `AA 55` at 18/19 | `0x414410` builds exactly that. It is the settings page (byte 1 = 1, 2..4 checkboxes, 5 Fn mode, 6 sleep, 8 debounce) shifted by 4 (report id, cmd, len, chunk). Firmware radio `07` writes `0x9000` | CONFIRMED (H). The "byte 8 is also the checksum slot" part is CONTRADICTED (the sum is at 32) |
| `0B 1C` "lighting params (mode, speed, brightness)" | music bars: lit colour, rest colour, 15 column levels (`0x63C2`); works on the owner's dongle | CONTRADICTED (H, hardware) |
| `05 01` "key mode select" | lighting state, radio twin of USB `0x13`; changed brightness on the owner's dongle | CONTRADICTED (H, hardware) |
| `05 10` "key remap / key-data alt" | lighting state again, 16-byte form (`0x42B170`); `0x44BD70` sends it with data byte 0 = `0x80` to select per-key mode | CONTRADICTED (H) |
| `14` chunks "macro-to-key assignment, wired 7 / wireless 21" | per-key colours: the 576-byte `[slot,R,G,B]` page in 21 frames, firmware writes `0x9C00 + 28*chunk`. 21 vs 7 frames is chosen by the `rgb_keyboard` flag (`0x44BF0F`), and the function is radio-only | CONTRADICTED (H) |
| `10` / `12` keymap chunks, 21 x 28 bytes, last 16, Sleep(2), `55AA` | `0x418DF0`; firmware `10` -> `0x9400`, `12` -> `0xAC00`; works on the owner's dongle | CONFIRMED (H, hardware). "16-byte remap entry per key" (3.12) is CONTRADICTED (4 bytes, 144 slots) |
| `09 1C` macro data, 3,584-byte (`0xE00`) buffer, chunk index in byte 3, 2 ms | `0x42DB50`: same. Called the wired path in 13.11, but it is the 2.4G path. The firmware writes `0xA000 + 28*chunk`, so chunks 109 and up reach the Fn keymap page `0xAC00` (the app stops at 109) | CONFIRMED bytes, CONTRADICTED "wired" (H) |
| `0C 10` "LCD-aware time sync, should be used for keyboards with a time display" | `0x423BB0` builds the same bytes (`sel+1` at 5, `5A` at 6, `year % 2000` .. second at 7..12, weekday at 14). It is the **2.4G** clock, picked when `+0x784 == 2`; firmware `0x5904` needs `5A` at frame byte 5 and ignores `sel` and the weekday. Their failed hardware test fits this. On the ND75's USB interface a report whose first data byte is not `04` is dropped by the header check `0x3FD6` (H for feature reports, M that an output report takes the same path) | CONFIRMED bytes, CONTRADICTED meaning (H) |
| `20 01` battery, reply `[3]` = percent, 15 s, only in 2.4G mode, charging always 0 | `0x4357D0`; firmware `0x59FC` copies RAM `0x200000ED`; owner's dongle answered `64` (100 %) | CONFIRMED (H, hardware) |
| `0x02` "save, ACK match on `resp[0] == 0x02`" | device-info read (flash `0x8F80`), used to recognise the dongle; the owner's dongle returned the VID/PID/version page | CONTRADICTED (H, hardware) |
| `7F 03` header, `8x` chunks | section 4 | CONFIRMED in part |
| Radio `0F` / `1F` | not in the AK doc. ND75: `0F` starts the reset blink and then the factory reset `0x1DC0`; `1F` zeroes both keymaps (`0x1EF4`). The driver sends `0F` before a full profile rewrite (`0x435040`) | NOT IN THE AK DOC (H). Never send |

### 3.4 Per-key RGB, live lighting and read-back (AK doc 3.7, 3.8, 13.11)

| Claim | ND75 | Verdict |
|---|---|---|
| `20 04` per-key upload, `[9]` = 3 wired / 8 2.4 GHz, 0xC0 / 0x200 bytes | `0x427F60` / `0x4328C0` send `04 20` with packet count 8 or 3 **by the `rgb_keyboard` flag** (`[obj+0x7AC]`, set at `0x41DC8D` from the XML key `rgb_keyboard`, string at `0x56DD28`). Both go over USB SetFeature. It is the live stream (RAM only), not a saved page. Over 2.4G the driver sends music bars `0B` instead (`0x433479`), and the wireless menu has no `custom_light` entry | CONTRADICTED (H) |
| "0x200 bytes over 2.4G" | the firmware has no radio live-LED command; radio `0x20` is the battery read | CONTRADICTED (H) |
| `F5 03/09` read-back, wired monochrome / wireless full RGB | `0x42ADB0`: count 9 or 3 and 4-byte or 1-byte entries, again by `rgb_keyboard`; it returns at once unless the link mode is USB. Firmware: USB `F5` reads the live LED tables; radio `F5` is an unknown command | CONTRADICTED in meaning, CONFIRMED in bytes (H) |
| Wired per-key = 3 x 64, wireless = 8 x 64 | 3 or 8 packets of 64, by board type | CONFIRMED sizes, CONTRADICTED cause (H) |

### 3.5 Macros (AK doc 3.10, 3.11, 13.9)

| Claim | ND75 | Verdict |
|---|---|---|
| 4-byte events: key `[lo,0,hi,B0/30]`, mouse `.. 90/10`, delay `[lo,hi,?,50]` | the ND75 event is 8 bytes `[0,0,usage,B0/30, delay,0,0,50]` = a key word plus a delay word, the same thing seen as two 4-byte words. Byte 3: bit 7 press/release, bits 4-6 type (firmware `0x236C`) | CONFIRMED with that reading (H firmware, M for the AK framing) |
| Mouse events name mask 4 "Right" and mask 2 "Middle" | HID button bit 1 = right, bit 2 = middle; the ND75 driver lists value 2 (mask 4) as Middle Click (lang 222) | CONTRADICTED (H) |

### 3.6 Link events (AK doc 3.9)

| Claim | ND75 | Verdict |
|---|---|---|
| 200 ms poll; `resp[0] == 0x05` "echo of the remap opcode", `A6 FF 01` "profile bit on, wired UI", `A6 FE 02` "wireless UI" | `0x435160`, 200 ms, logs "mouse notify data". `05` is **report id 5** (vendor page `0xFFFF`), seen on the dongle's **interface 2**. The firmware sends `A6 FF 01` after link-up and on wake, and `A6 FE 02` when the idle count reaches 2, just before sleep (`0x194..0x2E0`). The owner's dongle showed `fe 02` at 59.8 s and `ff 01` at 62.1 s. The driver uses the flag at `+0x775` to enable or disable its window. The ND75 has no profiles | CONFIRMED bytes and poll; CONTRADICTED meaning (H, hardware) |

### 3.7 Key encoding (AK doc 13.6)

The AK doc's table matches the ND75 encoder `0x4181A0` byte for byte (types 1,
2, 3, 5, 6, 7, 8..0xB, 0xC, 0xD). The meanings differ:

| AK doc says | ND75 driver and firmware | Verdict |
|---|---|---|
| type 1 `[05 03]` "default / pass-through" | Disable Key; type 4 is Default and writes nothing (`FIRMWARE_COMPLETENESS` key-encoder table) | CONTRADICTED (H) |
| type 3 `[06 idx mod flags]` "profile switch" | macro: `[06 index run-mode count]` (index is the position in the macro list, `0x418304`) | CONTRADICTED (H) |
| type 0xD `[07 a b c]` "macro launcher" | multi-key (inert on the board) | CONTRADICTED (H) |
| mouse `0x401` RightClick, `0x201` MiddleClick, `0x301` "4th" | bytes `01 01 04` = mask 4 (Middle), `01 01 02` = Right, `01 01 03` = the driver's "Double Click" (both buttons held) | CONTRADICTED labels, CONFIRMED bytes (H) |
| multimedia `0xB7` next, `0xB5` stop | HID consumer `0xB5` Scan Next, `0xB6` Scan Previous, `0xB7` Stop | CONTRADICTED labels (H, HID usage tables) |
| type 7 "system keys, 2-byte values" | kind-2 key entries `[02 mod usage]`: Win+D, Win+E, Win+L, Ctrl+W, Alt+Tab, Ctrl+C, Ctrl+V, Ctrl+X (`0x418446..0x4184B3`) | CONFIRMED bytes; the AK doc does not decode them (H) |

### 3.8 Screen data, profiles, UI (AK doc 1, 5, 7, 8)

| Claim | ND75 | Verdict |
|---|---|---|
| `gif_headlength=256`, 2 ms delay units | same (`rgb-keyboard.xml`; header byte `1 + n` = `max(1, delay_ms / 2)`) | CONFIRMED (H) |
| 240 x 135, max 140 frames | ND75: 135 x 240 portrait, 141 frames. 140 frames of 64,800 bytes also fit between `0x740000` and 16 MiB, so the AK980 may use the same external-flash layout (L) | different product values; UNVERIFIABLE for the AK980 |
| "No explicit completion ACK" | each chunk waits for the dongle's echo (up to 20 reads), but the result is ignored, and nothing marks the end (`FIRMWARE_RADIO_IMAGE` 8) | CONFIRMED in effect (H) |
| `t_profile_data.app` means auto-switch by foreground app ("killer feature") | the same schema is in the ND75 driver (string at file `0x167163`), but it imports none of `GetForegroundWindow`, `SetWinEventHook`, `GetWindowThreadProcessId`, `CreateToolhelp32Snapshot`; nothing watches the foreground app | NOT-PRESENT-ON-ND75 (H for the imports, M that no dynamic lookup exists: the names are not in the file at all) |
| Config read from `config.xml`; device matrix 0C45:8009 wired, 0C45:FEFE 2.4G MI_03, 05AC:024F "XS75T wired" | ND75 `config.xml`: 36B5:2BA7 and 0C45:8016 USB, **05AC:024F as the "2.4G TYPE-A" dongle** (mode 2, MI_03). The screen and light settings live in `layouts/rgb-keyboard.xml`. The owner's dongle is 0C45:FEFE on interface 3 | 0C45:FEFE MI_03 CONFIRMED by the owner's hardware; "05AC:024F = XS75T wired" CONTRADICTED by the ND75 config (H) |
| Bluetooth: "keyboard settings are not supported in Bluetooth mode" (id 62) | same string; the firmware drops `0x81` frames unless the link mode is 2 (`0x49D2`) | CONFIRMED (H) |
| Firmware update by a downloaded external tool | ND75: `firmware version=100 file="" url=""`, update page inert; the updater is a separate Sonix ISP tool | CONFIRMED in shape (H). Not analysed further (owner's rule) |
| CRC32 "encryption layer" over SQLite file IO | not checked | UNVERIFIABLE (not looked at) |

## 4. Image chunk index byte order

ND75 driver `0x423360` (H, `0x4238C7..0x42390F`, buffer `[ebp-0x54]` =
wire 0):

```
wire 1 = 0x80 | i >> 16      (0x80 when i <= 0xFFFF)
wire 2 = i & 0xFF            (bl)
wire 3 = (i >> 8) & 0xFF
wire 4..31 = 28 bytes, Sleep(2) after each frame
```

Header: `mov word [ebp-0x53], 0x037F` gives wire 1 = `7F`, 2 = `03`; wire 3
= `00`; wire 4 = `[obj+0x52C1C]` (sel); wire 5..7 = count, 24-bit little
endian.

Firmware (H): the dispatcher takes command byte = wire 1 and sends it to the
`8x` handler only when `cmd >> 4 == 8` (`0x56EA`). The index is `(cmd & 0x0F)
<< 16 | wire3 << 8 | wire2`, so it has 20 bits, not the 24 bits the AK doc
gives (13.11). A command byte `0x90` or above is ignored.

The AK doc writes the chunk as `i & 0xFF`, then `0x80 | (i >> 16)`, then
`(i >> 8)` (section 5.2, and the footnote under its opcode table). It also
writes the header with the sel byte at 3 and a 32-bit count at 4..7, one
byte early. The likely cause is a 16-bit store read with the bytes swapped. In
our build the header is a word store, while the chunk bytes are separate byte
stores. Verdict: **CONTRADICTED** for the ND75 (H). For the AK980 it is
UNVERIFIABLE, but the shared code makes the ND75 order much more likely.

What the ND75 firmware does with the AK doc's order (emulated with
`tools/fw/ak980_order.py`, after a correct `7F`; internal-flash erase and
program are logged and skipped):

| Chunk `i` | Becomes command | Effect in the emulator |
|---|---|---|
| 0, 1, 4, 6, 8, 0x0A, 0x0E, 0x11, 0x13, 0x15..0x1E, 0x21..0x2F | unknown | reply only |
| 2 | `02` | info read, no write |
| 3 | `03` | erase and rewrite page `0x9400` (base keymap) |
| 5 | `05` | erase and rewrite `0x9800` (lighting state) |
| 7 | `07` | erase and rewrite `0x9000` (settings) |
| 9 | `09` | erase `0xA000`, 7 words (macros) |
| 0x0B | `0B` | music bars (RAM) |
| 0x0C | `0C` | clock, refused (no `5A`) |
| 0x0D | `0D` | erase and rewrite `0xAC00` (Fn keymap) |
| 0x0F | `0F` | reset blink (`S[1] = 0x1D`). Running the main loop afterwards gives **FactoryReset `0x1DC0`**: erases `0x8000`, `0x8400`, `0x9400`, `0xAC00`, `0x9000` (8,000 slices, with or without `7F` first) |
| 0x10, 0x12 | `10`, `12` | erase `0x9400` / `0xAC00`, 7 words |
| 0x14 | `14` | erase `0x9C00` (per-key colours), 7 words |
| 0x1F | `1F` | **ZeroKeymaps `0x1EF4`**: both keymap pages zeroed |
| 0x20 | `20` | battery read |

Nothing reached external flash, and the `LOADING` screen never appeared. A
driver built from the AK doc would wipe most of the user's configuration
within the first 32 chunks, then fail without any error, because every frame
still gets a reply. The app's own builder (`nd75-protocol/src/radio_image.rs`)
uses the ND75 order and is covered by tests against these frames.

## 5. The dongle question: does `0C45:FEFE` forward `7F` / `8x`?

What the AK doc says: the AK980 PRO's 2.4 GHz variant is `0C45:FEFE` on
`MI_03`, the same ID and interface as the owner's dongle. It lists `7F` /
`80|n` among the 33-byte output reports and marks them as not implemented in
its project. It does not say these frames go to the dongle, and it reports no
2.4G test of any kind. Its only hardware verification is the wired time sync.
It never mentions a `menu_wireless` setting. So it claims nothing about
whether the dongle forwards image frames.

What we can add from the cross-check:

* In this driver family the image upload over 2.4G is a real, finished code
  path. The ND75 dispatcher calls `0x423360` when `+0x784 == 2`. It is only
  hidden by the ND75's `menu_wireless screen="0"`. If the AK980's
  `rgb-keyboard.xml` has `screen="1"` under `menu_wireless`, the vendor ships
  `7F`/`8x` to a `0C45:FEFE` dongle in a released product. We do not have that
  file. The AK doc's `config.xml` excerpt does not show the `menu_wireless`
  line.
* Even then it is **weak evidence** for the ND75's dongle. `0C45` is SONiX's
  generic vendor ID, and `FEFE` looks like a shared receiver PID. The ND75's
  own driver expects a different dongle ID (`05AC:024F`). Two products can
  ship different receiver firmware under one VID:PID. A vendor setting also
  shows intent, not behaviour.
* The facts that stand: the owner's dongle forwards `02 05 07 09 0B 0C 10 12
  14 20` (hardware), with the frame unchanged as far as the replies show. No
  dongle firmware exists in any file we have (`FIRMWARE_RADIO_IMAGE.md` 9).
  Whether it forwards an arbitrary command byte has never been tested.

Verdict: **UNVERIFIABLE from the AK doc**. It neither supports nor weakens the
current M estimate ("transparent pass-through likely"). Section 6 has two
cheap ways to narrow it down.

The second third-party file (`microdia_dongle.md`) is about `0c45:7016`, a
receiver with two boot-keyboard interfaces and no vendor interface. It calls
`0c45:8009` "the ak980pro 2.4G dongle", while the AK doc calls `0C45:8009` the
wired keyboard. The two files disagree with each other, and neither touches
`0C45:FEFE` behaviour. No value for the ND75.

## 6. Ideas worth testing later (not run on hardware; owner's decision)

1. **Static, no hardware: get the AK980 PRO driver installer** from the vendor
   and read its `layouts/*.xml` `menu_wireless screen` value. Then compare its
   twin of `0x423360` with the ND75 one (byte order, sel byte). This settles
   the AK980 side of section 4 and gives the weak vendor-intent signal of
   section 5. It never runs the installer: unpack it with `innoextract`, as for
   the ND75.
2. **Does the dongle forward command bytes it has no reason to know?** Send
   one radio frame with an unknown command byte, for example `7E` or `90`
   (`7E 00 00`, 28 zeros, sum `7E`). The neighbours of `7F` and `8x` are the
   most telling. Emulated (`ak980_order.py IMG unknown`): the keyboard
   answers `7E 00 00`, 28 zeros and the sum, and does nothing else. Nothing
   is written, the UI and LED state do not change, and only the idle timer is
   reloaded. A reply means the dongle passes bytes outside the driver's
   command set, which makes a filter on exactly `7F`/`8x` unlikely, though not
   impossible. No reply suggests a filter, or a sleeping keyboard (send a `02`
   first). `probe_dongle` would need a new mode for this. Nothing was added.
3. **A no-change `8x` frame** gives a direct test of `8x` forwarding: index 2
   (`80 02 00`), 28 bytes of `FF`, sent after a boot with no `7F`. Emulated:
   seven page programs of `FF` at `0x740038..0x740053`, **no byte of external
   flash changed** (the model has NOR AND semantics; a preloaded picture
   stayed intact), no LOADING screen (that needs index 1), no completion
   (total is 0), reply `80 02 00`. The traps: index 1 draws LOADING; an index
   whose 28 bytes contain a 4 KB boundary erases a whole sector (index 146
   wipes `0x741000..`, shown by the same command); and if a radio `7F` was
   received since power-on, an index of `total - 1` completes an upload. This
   is still a write-path frame to a flash chip of unknown type. It does not
   test `7F`. **Only with the owner's explicit go-ahead.**
4. App-side ideas the cross-check suggests, none needed for the ND75: the
   AK doc's list of 2.4G commands has no reset, but the driver's full radio
   rewrite starts with `0F`. That is one more reason never to copy driver
   sequences over the dongle unfiltered. The app does not do that.

## 7. What the ND75 material has that the AK doc lacks

* The firmware side of every radio command: the dispatcher, the flash page
  each command writes, and the generated reply (`cmd len chunk`, zeros, sum),
  which is not an echo of the data.
* The `0x81` / `0x91` UART framing between the radio module and the MCU. Only
  34-byte frames in link mode 2 are accepted; the host sum is ignored and the
  module sum is checked.
* Radio resets `0F` (factory reset) and `1F` (zero keymaps), and the driver's
  "reset, then rewrite" sequence (`0x435040`).
* Idle timer facts: every radio command except `20` and `0B` reloads it, so
  `02` is a free keep-alive, while the 15 s battery poll does not keep the
  board awake.
* Image upload failure modes: no order check, sector erase on 4 KB boundaries,
  completion on index `total - 1`, a stuck `0x0E` state if the last frame is
  lost, and the 16 MB address wrap into the factory assets.
* USB-only commands: `0x14` macro read-back, `0x16`/`0x17` settings page,
  `0x22`/`0x23` per-key page, `0xF6` battery bucket, `0xF5` live read-back,
  and the hazards (`0x38`, the bootloader magic, `0x20` window timing).
* The `rgb_keyboard` flag and its effect on `0x20`, `F5` and the `0x14` frame
  count.
* The decoded Windows-shortcut entries (Win+D ... Ctrl+X) and the Double Click
  mask.

## 8. Reproduction

1. Firmware: take 262,144 bytes from file offset `0x1BAA4C` of a copy of the
   updater in a fresh directory, and check the 16-bit word sum is `0x25FD`.
   Never run the updater.
2. Driver: `innoextract` a copy of `ND75_ISO_Driver-1.0.0.0.exe` in a fresh
   directory and undo the Inno call filter. `app/DeviceDriver.exe` SHA-1 is
   `485f9070468e83ec19e33108abfe23543905688b` after that step.
3. `pip install capstone unicorn`, then, from `tools/fw`:
   * `python3 -I drv_frames.py DeviceDriver.exe` prints the frame table of
     section 2 (63 call sites, about 5 s). Extra arguments pick other
     wrappers, for example `0x44f280 0x44f1b0`.
   * `python3 -I ak980_order.py IMG 48 8000` runs the ND75 order (4 chunks),
     the AK doc order (48 chunks) and the chunk-15 reset follow-up (section 4,
     about 15 s).
   * `python3 -I ak980_order.py IMG unknown` runs the unknown-command and `FF`
     chunk probes of section 6 (about 3 s).
4. Spot checks by hand, for example with the scratch disassembler
   (`pedis.py`-style capstone loop): `0x4238C7..0x42390F` (chunk bytes),
   `0x44F540` (sum position), `0x42AE08..0x42AE2E` and `0x427FA3..0x427FC0`
   (`rgb_keyboard` 3/8/9), `0x41DC67..0x41DC8D` (flag from the XML),
   `0x4342FD..0x434649` (USB/radio dispatcher), `0x423BB0..0x423C47` (radio
   clock), and firmware `0x56A2..0x56F0` (radio dispatcher).

## 9. Still open

| Item | Why | What would settle it |
|---|---|---|
| Does the `0C45:FEFE` dongle forward `7F`/`8x` | no dongle firmware; never tested | section 6 items 2 and 3 on the owner's board (owner's call), or the dongle's firmware |
| The AK980's real chunk byte order and `menu_wireless screen` | we do not have its driver | section 6 item 1 |
| Whether the AK980 uses the same `0x740000` user area | only the frame cap (140) fits it | its firmware |
| What `[obj+0x52C1C]` (the `sel` byte in `7F` and in both clock frames) selects in the driver UI | the firmware ignores it, so it does not matter for the ND75 | the driver's LCD list control, if anyone needs it |
