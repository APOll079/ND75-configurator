# ND75 radio image upload (`7F` / `8x`) and round 16 leftovers

Scope: Chilkey ND75 ISO firmware V1.03 (updater file offset `0x1BAA4C`, 262,144
bytes, word sum `0x25FD`) and the Windows driver 1.0.0.0 (`DeviceDriver.exe`,
`mui.dll`, extracted with `innoextract`). Static analysis plus the Unicorn
emulator only. Nothing was run on Windows, nothing was sent to any hardware.

Confidence tags as in the other docs: H = read from code and checked in the
emulator; M-H = one step inferred; M = inferred from code flow; L = guess.

**Do not send any of this to a keyboard.** `7F` stops the LEDs and the key-scan
timer, and every `8x` frame erases and writes external flash. A wrong index
can overwrite the factory screen assets (section 7). This file is a
description, not a recipe.

## 1. Summary

* The upload is a plain stream of 28-byte pieces of **the same byte image the
  USB `0x72` path writes**: a 256-byte header, then RGB565 frames of 64,800
  bytes. Piece `i` goes to external flash `0x740000 + 28*i` (H).
* The index formula in FIRMWARE_COMPLETENESS 4.11 is right. For `8x` the
  "len" and "chunk" bytes are not a length and a chunk number: together with
  the low nibble of the command they *are* the 20-bit index,
  `(cmd & 0x0F) << 16 | chunk << 8 | len`. The driver builds it the same way.
  There is no length field; every frame carries 28 bytes (H).
* The firmware never checks order, gaps, duplicates or whether `7F` came
  first. It completes when a frame with index `total - 1` arrives, whatever
  else was received (H, emulated).
* The reply is the usual radio reply: `cmd len chunk`, 28 zero bytes, sum.
  There is no error reply, no "done" reply and no NAK (H).
* No dongle firmware is in the updater or the driver, so whether the dongle
  passes `7F`/`8x` through is not settled (section 9).

## 2. The frame on each hop

| Hop | Bytes | Source | Conf |
|---|---|---|---|
| PC to dongle | HID output report id 0, then 32 bytes: `cmd len chunk d0..d27 s`, `s` = sum of the 31 bytes before it | driver `0x44F4D0` (FIRMWARE_NOTES round 9) | H |
| Module to MCU (UART2, 115,385 baud) | 34 bytes: `81`, the 32 bytes above, `t` = sum of the 33 bytes before it | parser `0x4818`, handler `0x5644` | H for the MCU side, M that the 32 bytes in the middle are the host bytes unchanged |
| MCU to module | 34 bytes: `91`, 32 reply bytes, `u` = `0x91` + sum of the 32 | sender `0x47E0` | H |
| Dongle to PC | 32 reply bytes, no report id | round 9b capture of `02` | H for `02`, M for `7F`/`8x` |

Details (H):

* A frame ends when the line has been quiet for 2 SysTicks (0.5 to 1 ms):
  the UART ISR `0x13ACC` appends each byte at `0x200025EC + [0x2000025B]` and
  reloads a gap counter (`[0x2000025F]` = 2); `0x13BBA`, called from
  `0x920` on the SysTick path, raises "frame ready" `[0x2000025E]` when it runs out.
* Only a frame of exactly 34 bytes in link mode 2 (2.4G) reaches `0x5644`
  (`0x4966`, `0x49D2`). Any other length, and every frame in USB or BT mode,
  is dropped silently.
* `0x5644` checks `[0] == 0x81` and `[33] ==` sum of bytes 0..32. On failure
  nothing is written and **no reply is sent** (emulated).
* The host's own sum (byte 31 of the 32) is copied but never checked: a frame
  with a wrong host sum and a right module sum is written (emulated).
* The receive index has no bound. Two frames that arrive back to back before
  the main loop parses the first one join into one 68-byte "frame", which is
  dropped, and the bytes run on past the 34-byte buffer into the transmit
  buffer at `0x2000260E` and beyond (H for the missing check, M for when it
  can happen: only if the sender does not wait for the reply).

## 3. `7F`: begin (handler `0x5A08`, H, emulated)

Received payload `p` = bytes 1..32 of the UART frame (`p[0]` = cmd).

| Field | Use |
|---|---|
| `p[1]` len, `p[2]` chunk | ignored (the driver sends `03`, `00`) |
| `p[3]` (data 0) | ignored. The driver puts its LCD list selection + 1 there (`GetCurSel() + 1`, `[obj+0x52C1C]`), the same byte it puts in `[2]` of USB `04 72` |
| `p[4..6]` (data 1..3) | total chunk count, 24-bit little-endian, to `[0x200000D4]` |

Then: index `[0x200000D0]` := 0, address `[0x200000CC]` := `0x740000`, IRQ19
(LED slice and key-scan timer) disabled through NVIC ICER, PWM pins back to
GPIO (`0x13764`), PWM timer clocks off (`0x13782`), matrix and LED ports off
(`0x60C0`, `0x386C`, `0x39B0`), menu cursor `[0x200001DB]` := 9, UI state
`[0x200001D9]` := `0x0E`.

* State `0x0E` is outside the 14-entry UI switch (`0x107D0`), so the screen
  ignores every input until the upload ends.
* While the state is `0x0E` the main loop scans the matrix by polling
  (`0x486` calls `0x61E4`), so keys keep working; the LEDs are dark (M-H).
* Nothing is erased by `7F`. Sending it again just resets the count and the
  index.

## 4. `8x`: one chunk (handler `0x5ACC`, H, emulated)

1. `0x4380`: reload the idle (sleep) countdown.
2. SPI1 (`0x40058000`, the external flash) `CTRL0 |= 0xC0`: FRESET, which
   clears the SPI state machine and FIFOs (manual 13.7.1).
3. `idx = (p[0] & 0x0F) << 16 | p[2] << 8 | p[1]`, stored in `[0x200000D0]`.
4. `addr = 0x740000 + 28 * idx`, stored in `[0x200000CC]`.
5. `0x6F06(addr, p + 3, 28)`: seven 4-byte writes. Before each word, if
   `addr & 0xFFF == 0`, a 4 KB sector erase (`06`, then `20 a2 a1 a0`) and a
   busy poll. Each word is its own page program (`06`, then `02 a2 a1 a0 b0 b1
   b2 b3`) plus a busy poll. The 24-bit address is `addr & 0xFFFFFF`.
6. SPI0 (`0x4001C000`, the panel) FRESET.
7. If `idx == 1`: clear the panel black (`0x7B4A`, 135x240) and draw
   "LOADING" at (25,95) and "%" at (73,121), 24 px font, white.
8. If `total != 0`: draw `idx * 100 / total` as two digits at (49,121).
9. If `total == idx + 1`: save state (`0xDEEE`, internal flash page
   `0x8000`), `[0x200000B0]` := 3, then user pictures (`0x10730`: UI state 12,
   header from `0x740000`, first frame from `0x740100`) when the cursor is 9,
   which `7F` always sets; otherwise UI state 1 and `DrawStatus`. Finally
   `0x1368E` turns the timers and LEDs back on.

The busy poll `0x6E18` reads status register 1 (`05`) up to 500 times with
about 250 us between reads (`0x7FD6(500)`; it also runs `0x61E4` and `0x3704`
between reads, so keys stay live). It gives up silently after the last read,
so an erase slower than roughly 125-250 ms would make the following page
programs land while the chip is still busy, and they would be ignored (M: the
delay calibration and the chip's erase time are not known).

Emulated: a 65,056-byte image (one frame) as 2,324 chunks gives external
flash `0x740000..0x74FE1F` equal to the image, 16 sector erases
(`0x740000`..`0x74F000`), one save, the user-picture state and, after 200
main-loop slices, a blit of `0x740100`. The firmware's own "LOADING 50%"
screen renders at index 1,162.

## 5. Replies (H, emulated)

* `0x5644` queues the reply before it runs the handler: reply buffer
  `0x20001479` = `p[0] p[1] p[2]`, then 28 zero bytes, then `[31]` = sum of
  bytes 0..30. The main loop sends it on the next pass, after the handler has
  returned, so for `8x` the reply means "write finished or timed out".
* Every frame with a good module sum is answered, including unknown commands
  and `8x` without a `7F`. A frame with a bad sum or the wrong header is not.
* The completion frame gets the same reply as any other. Nothing tells the
  host that the image was accepted.

## 6. Failure cases (emulated with 300 chunks = 3 sectors, unless noted)

| Case | Result in external flash | UI / LEDs |
|---|---|---|
| in order | all correct | completes (state 12), timers on |
| 147 before 146 (146 holds the `0x741000` boundary word) | 146 erases sector `0x741000` and wipes 147: 28 bytes at `0x741014` stay `FF` | completes |
| 146 sent again after 150 | sector `0x741000` erased again: 112 bytes (frames 147..150) lost | completes |
| frame 100 dropped | 28 bytes at `0x740AF0` stay `FF` | completes |
| last frame dropped | data written | **stays in state `0x0E`**: LOADING screen, LEDs off, no save |
| reverse order | completes on the first frame received (the last index); all later frames that share a sector with a later boundary are wiped | completes early, then keeps writing |
| `8x` with no `7F` (total 0 after boot) | written at `0x740000 + 28*idx` | never completes; LEDs stay on; at index 1 the LOADING screen is drawn over the normal screen |
| bad module sum, header not `81`, 33 bytes, BT mode | nothing | nothing; no reply |

Getting out of a stuck state `0x0E` (M, code read, not emulated): a later
complete upload, or a module event `5B 31` (link lost, which sets UI state 8
through `0x43B2` but does not turn the timers back on). Sleep and wake turn
the timers back on (`0x2AC`) but leave the UI state.

## 7. Address range and the size of the external flash

* Index range: 20 bits, 0..1,048,575. The address is truncated to 24 bits on
  the SPI bus. Index 327,680 gives `0x1000000`, which goes out as `000000`:
  it **erases sector 0 and writes there** (emulated: `('0x20', 0x0)`). Every
  index from 327,680 up lands in the factory asset area (`0x000000..`, see
  FIRMWARE_MAP_2 2.2). On a chip smaller than 16 MB the wrap comes earlier.
* The driver's `gif_maxframes = 141` is exactly what fits between
  `0x740000` and 16 MiB: `(0x1000000 - 0x740000 - 256) / 64,800 = 141.6`.
  So the external flash is very probably 16 MB (128 Mbit) and the user area is
  `0x740000..0xFFFFFF` (M-H).
* The firmware reads only 192 header bytes (`0x10714` reads `0xC0` bytes to
  `0x20001F75`, then fills the delay table at `0x2000210B`): byte 0 = frame count, byte `1 + n` = delay of frame `n` in
  2 ms units (values up to 15 become 25). Nothing limits the count to 141.

## 8. Driver side (`DeviceDriver.exe`, H)

`0x423360` (radio) mirrors the USB builder `0x422AC0`:

* Buffer size = `headlen (0x527C4) + frames * w * h * 2`, frames capped at
  `gif_maxframes` (`0x527C8`), filled with `FF`. Byte 0 = frame count, byte
  `1 + n` = `max(1, delay_ms / 2)` (low byte). Pixels come from
  `mui.dll` `LCDViewList::GetImageRGB565Data` (`0x1003B9E0`): GDI+ 32bpp
  ARGB to RGB565 `(R & F8) << 8 | (G & FC) << 3 | B >> 3`, **low byte first**,
  rows top to bottom. The app's `tft::rgba_to_rgb565` does the same.
* Chunk count = `ceil(size / 28)`.
* `7F 03 00 sel n0 n1 n2` (count little-endian), sent once.
* For `i` in `0..count`: `80 | i >> 16`, `i & FF`, `i >> 8 & FF`, 28 bytes of
  the buffer; then `Sleep(2)`; progress `i * 100 / count`.
* The return value of the send (`0x44F4D0`) is **ignored**: a chunk whose
  reply never comes is not sent again. There is no final frame after the loop.
* Time per chunk is at least the send, 5 ms, one read and 2 ms. One frame
  (2,324 chunks) takes about 16 s or more; 141 frames (327,000 chunks) about
  40 minutes or more (M).
* The path is hidden for the ND75 because `menu_wireless screen = 0`.

## 9. Does the dongle forward `7F` / `8x`?

Not settled. Checked again this round: no ARM vector table, `.hex`/`.bin`
image, `0C45:FEFE` or "Receiver" in the updater, `DeviceDriver.exe`,
`mui.dll` or any installer file (the two vector-table hits in the updater lie
inside the keyboard image). The dongle passed every other command the app
sends (`02 05 07 09 0B 0C 10 12 14 20`, confirmed on hardware), so a
transparent pass-through is likely (M), but a dongle that filters by command
byte cannot be ruled out. What would settle it: the dongle's firmware, or a
UART capture on the keyboard side (P1.6 RX) while the driver sends one `7F`.
That capture would itself start an upload, so it is not recommended.

## 10. Example frames (computed, and replies checked in the emulator)

One red frame (`F800` stored as `00 F8`), delay byte `0x19` (50 ms): 65,056
bytes, 2,324 chunks (`0x914`); the last chunk holds 12 bytes and 16 bytes of
`FF` padding. All bytes hex.

```
7F  host  7f 03 00 01 14 09 00 00 .. 00 a0               (24 zero bytes before a0)
    uart  81 7f 03 00 01 14 09 00 .. 00 a0 c1
    reply 7f 03 00 00 .. 00 82                           (uart: 91 .. 82 95)
#0  host  80 00 00 01 19 ff*26 80
    uart  81 80 00 00 01 19 ff*26 80 81
    reply 80 00 00 00*28 80                              (uart: 91 .. 80 91)
#9  host  80 09 00 ff ff ff ff (00 f8)*12 25             header end, first pixels
#291 host 80 23 01 (00 f8)*14 34                         reply 80 23 01 00*28 a4
#2323 host 80 13 09 (00 f8)*6 ff*16 5c                   reply 80 13 09 00*28 9c, then completion
#0x10203  81 03 02 ..                                    index above 0xFFFF
```

## 11. Other items settled this round

### 11.1 Internal fonts (H, rendered from the tables)

`0x12D8C` draws ASCII `0x20..0x7E`. Glyph width = size / 2, rows start on a
byte boundary, bit 0 = leftmost pixel, `(ch - 0x20) * stride`:

| Size | Glyph | Table | Stride | Glyphs |
|---|---|---|---|---|
| 12 | 6x12 | `0x1552A` | 12 | 95 |
| 16 | 8x16 | `0x1599E` | 16 | 95 |
| 18 | 9x18 | `0x15F8E` | 40 | only `' '..'9'` are valid; past that the bytes are a second, shifted 9x18 set, so letters at size 18 draw garbage |
| 24 | 12x24 | `0x167FE` | 48 | 95 |
| 32 | 16x32 | `0x179CE` | 64 | 95, ends `0x1918E` |

Chinese text (`0x12D0E`) uses records of a 2-byte GB2312 code plus the bitmap,
searched in order:

| Size | Table | Record | Count | Characters |
|---|---|---|---|---|
| 16 | `0x19210` | 34 | 30 | 我爱你中国模式连接成功回连失败确保请配对超时该灯效不支持调色 |
| 24 | `0x1960C` | 74 | 22 | the first 22 of the above |
| 32 | `0x19C68` | 130 | 5 | 我爱你中国 |
| 12 | `0x19210` (same literal as 16) | 26 | 5 | reads the 16 px table with the wrong stride: 12 px Chinese would be garbage (H for the code; whether any caller uses it is not checked) |

`0x1918E..0x1920F` is one more 32 px record (中), not in any searched table.
`0x19EF2..0x19F93` is not font data (looks like the C runtime's scatter-load
table, L). Reproduce: `python3 -I tools/fw/fonts.py IMG OUTDIR` writes
`font12.png` .. `font32.png`.

### 11.2 Draw-event gaps (MAP_2 Q4, H, emulated)

All 364 calls of `PushDrawEvent` (`0xF092`) pass an immediate.

* `0x0F`: no producer. Dead.
* `0x1D`, `0x1E`, `0x1F`, `0x20`, `0x65`, `0x66`: the underline under the
  selected effect name on the effect screen (`0x10310`), slots 1..6 of a 2x3
  grid: (28,99) (91,99) (28,142) (91,142) (28,185) (91,185). The effect
  pages, keyed by `S[2]` (Chinese / English background):

  | Page | Background | Modes, slot 1..6 |
  |---|---|---|
  | A | `0xBDEA4` / `0x1C7F5C` | 10, 11, 12, 13, 14, 15 |
  | B | `0xCDBC4` / `0x1D7C7C` | 16, 17, 18, 0, 1, 2 |
  | C | `0xDD8E4` / `0x1E799C` | 3, 4, 5, 6, 7, 8 |
  | D | `0xED604` / `0x1F76BC` | 9, 19 |

  **Correction:** MAP_2 calls `0x65`/`0x66` "volume screen marker".
* `0x5D` / `0x5F`: volume screen (state 10), the upper picture (50x28 at
  (41,58)) blinking after Fn+`=` (volume up, `E9`); `0x5E` / `0x60`: the lower
  picture (32x18 at (51,192)) after Fn+`-` (`EA`). Counter `[UI+0x13]` = 5,
  one step per 100 ms heartbeat, odd/even picks the picture, re-armed while
  the key is held, background redrawn at 0 (`0x11DB4..0x11E22`).
* `0x63` / `0x64`: OS-mode screen markers for options 3 and 2
  (`0x10EE0`, `0x11C30`). Option 2 draws at x = 156, off the 135-pixel panel:
  a layout for another product. Unreachable on the ND75 (cursor 0/1 only).
* `0x67` / `0x68`: menu underline, bottom row of the 2x2 grid. The menu has
  two pages (`0x172444` / `0x226E1C` for items 1-4, `0x182164` / `0x236B3C`
  for 5-8); items 1, 2 use `0x37`, `0x38` (top row) and 3, 4 use `0x67`,
  `0x68`, the same on page 2.

Reproduce: `python3 -I tools/fw/draw_events.py IMG`.

### 11.3 Per-key editor slots (MAP_2 Q7, H)

* Save (`0x2A2A`, Fn code `0xD0`, only when `S[1] == 0x12`, the second
  press, and `S[0] >= 8`): selector `[0x2000015A]` 1..7 to `0x8200`,
  `0x8280`, `0x8300`, `0x8380`, `0x8400`, `0x8480`, `0x8500` (126 bytes from
  `0x2000160E`, via `0x1EAE`). Selector 0, 8, 9 save nothing.
* Load (ModeInit `0xCB36`): selectors 1..7 as above, **8 = `0x8080`, 9 =
  `0x8100`, 0 = `0x8180`**; anything above 9 uses a stale register.
* The first press fills the buffer with `FF` and sets the editor flag
  `[0x20000153]`. Everything here stays dead on a stock board (MAP_2 7).

### 11.4 `S[1]` ids `0x1E` / `0x1F` (MAP_2 Q12, H)

* The LED switch at `0xDBC8` has 31 cases (ids 0..`0x1E`). Id `0x1E` runs
  `0xB60E`: every step all 126 LEDs take palette colour 0, 3, 5, 7 in turn
  (red, green, blue, white; palette `0x1493E`). An all-LED RGBW test. Its only
  initialiser `0xDE64` has no caller: dead.
* `0x1F` is not an `S[1]` id (it falls to the default case). The `0x1F` at
  `0xE94A` is the id byte of the second-light block `0x20000180`.
* `S[1]` writers found: ids 0, 2, 3, 5..`0x10`, `0x12`..`0x1B`, `0x1D`, `0x1E`.

### 11.5 Driver speed slider (H)

* `CustomLightMode::SetSpeed(s)` (`mui.dll` `0x10020DB0`): divider
  `+0x214` = `15 - s` for `s` = 1..15, anything else 15. The animators step
  when the tick counter reaches the divider, so 14 and 15 both step every tick.
* The driver's Custom Light speed slider (`[obj+0x4F4]`, created at
  `0x439E84`) has min 0, max 15, start 15, and its value goes straight to
  `SetSpeed` (`0x42A0A0`, `0x427E70`; the saved value defaults to 15).
* So there is no 1..5 mapping in the driver to decode: the slider has 16
  steps. The app's choice of 3, 6, 9, 12, 15 is its own.

### 11.6 Smaller items

* **SPI names.** By the manual, `0x4001C000` is SPI0 (panel) and
  `0x40058000` is SPI1 (external flash). `tools/fw/README.md` and `emu.py`
  call them the other way round; FIRMWARE_COMPLETENESS 4.4 is right.
* **`0x5BBC`**: a second LOADING routine with four layouts (argument 0..3,
  probably panel rotations). No caller. Dead (H for no caller).
* **Pixel byte order.** The driver and the app both store RGB565 low byte
  first (8 above).

## 12. Reproduction

1. Copy the updater to a fresh directory. Take 262,144 bytes from file offset
   `0x1BAA4C` and check the 16-bit little-endian word sum is `0x25FD`.
2. `pip install unicorn`. Put `radio_emu.py` next to `emu.py` (both in
   `tools/fw`).
3. `python3 -I tools/fw/radio_emu.py IMG frames edge nobegin wrap` (about a
   minute) prints the frames, replies and flash contents of sections 3 to 7.
   `full` runs the one-frame upload of section 4 (about 10 minutes).
4. The harness boots the image for 150 slices, sets link mode 2, writes a
   34-byte frame at `0x200025EC` with count `0x22` and the ready flag, calls
   `0x4448` (parser), then sets the TX token `[0x200000DC]` and calls `0x4448`
   again to get the `0x91` frame from `0x2000260E`. It models UART LSR as
   "transmitter empty", skips the delay `0x7FD6` and the internal-flash save
   `0xDEEE`.
5. Driver: `innoextract` the installer; disassemble `DeviceDriver.exe` at VA
   `0x423360..0x423A50` (radio) and `0x422AC0..` (USB), and `mui.dll` at
   `0x1003B9E0` (pixels) and `0x10020DB0` (speed). Import thunks: `0x5560A8`
   Sleep, `0x55667C` GetImageRGB565Data, `0x556704` SetSpeed.

## 13. Still open

| Item | Why | What would settle it |
|---|---|---|
| Does the dongle forward `7F`/`8x`, and does it add the `81` header and the trailing sum | no dongle firmware anywhere | the dongle's firmware |
| Erase time versus the 500-read poll | flash part and delay calibration unknown | the flash chip's part number (from the board) and a scope on `0x7FBE` |
| External flash size | inferred from the 141-frame cap | the chip marking |
| Leaving a stuck state `0x0E` | code read only | emulate `5B 31` and a sleep/wake after a partial upload |
