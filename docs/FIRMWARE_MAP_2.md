# ND75 ISO firmware V1.03: function map, part 2 (static analysis)

Follow-up to `docs/FIRMWARE_MAP.md` section 19 ("Open questions and undecoded
parts"). Same image (V1.03, SN32F290, Cortex-M0, 262144 bytes, word sum 0x25FD).
Method: disassembly with Capstone (recursive descent, switch-table decoding), plus the
Unicorn harness in a sandbox for *pure* routines only (the screen event pump and the UI
state machine were run with every hardware-touching helper stubbed, so what is reported
below as "emulated" is the code's own decision logic, not real hardware behaviour).
Nothing was flashed, run on a keyboard or sent anywhere. The updater exe was never run.
LED-mode maths is deliberately not touched here (another agent does that).

Confidence: H = read end to end or emulated, M = read with one link inferred, L =
plausible only, U = undecoded. Names are mine; the firmware has no symbols. Addresses
are image offsets (`0x...` code, `0x2000....` RAM, `0x4...` peripheral).

## Contents

1. Corrections and headline findings
2. The screen: event pump `0xF0AA` (not `0xF15C`), draw primitives, every draw event
3. The UI state machine `0x10794`: input events, states, menu tree, stored settings
4. Boot sequence, boot reveal `0xDA5E`, and the orphan LED states `0xBA28` / `0xB768`
5. Timers, PWM, LED matrix scan, SysTick
6. Battery, charge detection, I2C, RTC
7. Dormant per-key editor and the profile slots: can it be reached?
8. RAM flags `0x20000062` / `0x20000066` and bit 0 of `0x2000003C`
9. Function naming (the previously unnamed functions)
10. Open questions and still undecoded

---

## 1. Corrections and headline findings

* **`0xF15C` is not a function.** It is the middle of the screen event pump `0xF0AA`
  (the old function splitter started a "function" inside a switch table and the
  trampoline block). The real pump is `0xF0AA..0x10147` (about 4 KB). (H)
* **The "event pump" is a draw-command executor.** It pops one screen event (a number
  0..0x6C) per main-loop pass and paints it: a bitmap from the external SPI flash, a
  rectangle fill, or text. All screen content is therefore a sequence of numbered draw
  commands pushed by the UI state machine (and by a few other callers). (H, emulated)
* **The panel is portrait, 135 wide x 240 high** (draw calls use x<=134, y<=239; the
  full-screen draw is `w=135, h=240`, 64,800 bytes per RGB565 frame). (H)
* **The firmware has two UI languages.** Menu item 8 is a **language toggle
  (Chinese / English)**, stored at `0x200001DA`. 0 selects the Chinese strings
  (GB2312 text in the image at `0xFEBC`, `0xFEC4`, `0xFEE4`, `0xFEF8`, `0xFF20`,
  `0xFF30`, `0xFF38`, `0xFF44`, `0x10290`, `0x102E4`), nonzero selects the English ones.
  The factory default page (ROM `0x7000`) has 0, so a fresh keyboard is Chinese. The old
  note "bitmap set or theme (M)" for item 8 is now settled. (H for the text routines,
  M for the language-to-bitmap-set link)
* **Menu item 1 is a working connection switcher**, not a display-only view: it picks
  USB / 2.4G / BT1 / BT2 / BT3 and performs the link change (section 3.4). (H, emulated)
* **Key kind 7 is not inert.** The reader of `0x20000062` / `0x20000066` was found
  (`0x2440`, called from the scan post-processor `0x3704`): kind 7 is a **three-key tap
  sequence** (section 8.1). The earlier "no consumer" conclusion missed it because
  the reader addresses the bytes through base `0x20000060`.
* **Bit 0 of `0x2000003C` = "a 64-byte SET_REPORT command packet has arrived"**, set by
  the USB EP0 OUT data-stage handler at `0x19C4..0x19C8` inside `0x194C` (section 8.2).
* **The factory colour-test screen state (UI state 13 / 0xD) is reachable**: it is
  armed by a ~3 s hold of the Fn-layer key whose ROM code is `0xDF` (HID usage `0x31`
  in table `0x1477C`, `0x32` in the variant at `0x147C0`, i.e. the key right of the
  apostrophe / the ISO `#` key). `0x42A` counts the hold down in 100 ms units
  (`[0x2000006E]`, loaded with 0x1E = 30 by `0x2CD8`). This also explains the
  four-colour WS2812 test caller `0x6C16`. (H code path; which physical key is `0xDF` is
  M, it depends on the OS-mode table variant). Any mode key press leaves it.
* **There is a second, dead radio driver in the image**: a bit-banged SPI driver for an
  nRF24L01-class 2.4 GHz transceiver (`0x4B98..0x5606`, section 9.6). Its only entry
  `0x804` has no caller, so it is dead code. The live radio path is the UART module.
* **Battery gauge is a CW20xx-class fuel gauge**, SOC from registers 4/5, scaled as
  `SOC*100/96` (the standard "96% = full" convention), polled **every 30 s** while no
  key is held (section 6). (H for the arithmetic, M for the exact part number)
* **Per-key editor and its 10 slots cannot be entered on a stock board.** Its entry
  codes (`0xD0`, `0xDC-0xDE`) appear in none of the four ROM Fn/key tables and nothing in
  the code writes them; the flash keymap is consulted after the code stage that tests
  them (section 7). (H)

---

## 2. The screen: event pump `0xF0AA`

### 2.1 Queue and gating (H)

* Producer: `0xF092` (`PushDrawEvent(r0=event)`): 100-entry byte ring at `0x20002075`,
  head `[0x200001B8]`, tail `[0x200001B9]`, wraps at 100. There is no overflow check.
* Consumer: `0xF0AA`, called once per main-loop pass. It returns immediately (draws
  nothing) when any of these holds: UI state `[0x200001D9] == 0xD` (factory test /
  upload blank), command state `[0x200000B0] == 5` (screen / external-flash upload in
  progress), `[0x20000258] == 0` (the previous SPI/DMA image transfer is still running;
  `0x7BB0` clears it and the transfer-complete ISR sets it again), or the ring is empty.
  So **one draw command per loop pass, and only when the display DMA is idle.**
* The popped event goes to `[0x200001B7]`, and a switch (`0xF0FE`, table `0xF102`,
  66 entries + default) selects the handler. Events `0x0E..0x6B` go through a trampoline
  block at `0xF24C` (one `b` per event) so the table can stay one byte per entry.
* Common handler arguments available to every case: link mode `[0x200000DE]`
  (0 USB, 1 BT, 2 2.4G), BT slot `[0x200000DF]` (bit mask 1 / 2 / 4 for BT1/2/3),
  OS mode `[0x2000004C]`, UI state `[0x200001D9]`, language `[0x200001DA]`, and the
  current screen's background base address `[0x200001C0]` (an external-flash address).

### 2.2 Draw primitives (what the handlers call)

| Addr | Name | What | Conf |
|---|---|---|---|
| `0x7BB0` | `BlitExt(x,y,w,h,[sp]=extAddr)` | opens a window on the panel (`0x7AB8`), streams `w*h*2` bytes of RGB565 from external SPI flash `extAddr` to the panel by SPI-DMA (`0x6D6C`), clears `[0x20000258]` (who sets it back, presumably the transfer-complete ISR, was not traced) | H / M |
| `0x7B4A` | `FillRect(x,y,w,h,[sp]=colour)` | solid fill (bit-banged SPI byte writer `0x7822`) | M |
| `0x7AB8` | `PanelWindow(x0,y0,x1,y1)` | sets the column/row window, writes RAM-write command | M |
| `0x1301A` | `DrawAscii(x,y,str,fg,[sp]=bg,[sp+4]=size)` | ASCII text through the font engine `0x12D8C` | H |
| `0x12D0E` | `DrawGb(x,y,str,...)` | GB2312 (Chinese) text, 4 glyph blitters `0x12924/0x12A1C/0x12B20/0x12C16` | M |
| `0x1305E` | `DrawNumber(x,y,value,digits,...)` | unsigned decimal, fixed digit count (uses `0x140A4` divide) | H |
| `0x12EAE` | `DrawChar(x,y,ch,...)` | single glyph, used for the big clock digits | M |

External-flash map as seen from the draw code (addresses in the 24-bit external flash;
the bitmaps themselves are not in this image): `0x000000` 30x3 underline bar (180 bytes),
`0x0000B4` 17x2 bar, `0x0000F8` 11x2 bar, `0x003F48` brightness-bar strip,
`0x120874`/`0x13B6C4`/`0x10D044`/`0x2170FC`/`0x191E84`/`0x24685C`/`0x226E1C`/`0x2073DC`/
`0x275FBC` full-screen backgrounds (by screen and language), `0x1C15E4..0x1C64FE`
menu header strips, `0x28xxxx` 22x22 / 23x23 status icons, `0x290000` factory picture
header (192 bytes) + frames from `0x290100`, `0x740000` user picture header +
frames from `0x740100` (frame stride 0xFD20 = 64,800 bytes). (H for the addresses, the
meaning of each background is M: inferred from the screen that selects it.)

### 2.3 Every draw event (emulated; coordinates are x,y,w,h)

All "conditional" notes were obtained by running the real code with the listed RAM
states. `L=[0x200001DA]` language (0 Chinese, 1 English).

| Event | Draws | Selected by | Conf |
|---|---|---|---|
| `0x00` | full background `0x275FBC` (135x240) | home screen first paint | H |
| `0x01` / `0x02` | 22x22 icon at (106,209): Num-lock on / off (`0x28A91A` / `0x28A552`) | `[0x20000174]` bit 0 | H |
| `0x03` / `0x04` | 22x22 at (81,209): Caps-lock on / off | bit 1 | H |
| `0x05` / `0x06` | 22x22 at (55,209): Win-lock on / off | bit 3 (mode indicator) | H |
| `0x07` | 22x22 at (5,209): OS icon, 4 bitmaps by `[0x2000004C]` (0 Win, 1 Mac, 2, 3) | OS mode | H |
| `0x08`,`0x0C`,`0x0D` | no-op | | H |
| `0x09` / `0x0A` / `0x0B` | 23x23 at (30,209): link-mode icon: USB / 2.4G / BT (BT picks icon by slot 1 / 2 / other) | `[0x200000DE]`,`[0x200000DF]` | H |
| `0x0E` | 40x21 at (70,132): "charging" battery icon (`0x289EC2`) | charging flag | H |
| `0x0F` | fill rect (0,70,132,110) colour `0x99` (clears the lower area) | | M |
| `0x10..0x15` | 40x21 at (70,132): battery level 0..5 (`0x28636C, 0x2869FC, 0x28708C, 0x28771C, 0x287DAC, 0x28843C`) | battery bucket | H |
| `0x1D..0x20` | 17x2 bars at (28,99)(91,99)(28,142)(91,142) from ext `0xB4` | menu cursor underline pieces | M |
| `0x22..0x2A` | 11x2 bar (ext `0xF8`) at a 3x3 grid: x = 21/62/104, y = 93/156/219 | colour screen swatch marker 0..8 | H |
| `0x37..0x3D`, `0x57` | 30x3 underline bar (ext 0) at fixed menu positions: (23,124) (85,124) (23,96) (82,96) (23,152) (82,152) (23,209) (82,209) | menu / connection-chooser cursor, event 0x37 etc. | M |
| `0x3E`, `0x3F` | 30x3 bar at (28,147), (77,147) | OS-mode choice marker (2 options) | M |
| `0x40` | fill dark `0x00F0` then text "USB" at (10,70), "Mode" (EN) or the Chinese word at (65,70), second line "Link USB Cable!" (EN, y=120) or "please connect" (CN) | USB cable screen (Fn+T), by `L` | H |
| `0x41` | "USB" + "Success!" (EN) / "connected" (CN) at y=150 | USB link established | H |
| `0x42` | text "BT1/BT2/BT3" or "2.4G" at (52 or 49,142) then "Linking" (EN) / "reconnecting" (CN) at y=173..180 | reconnect in progress | H |
| `0x43` / `0x44` | same header, then "Fail!!!" (EN) / "pairing timeout" / "reconnect failed" (CN) | pairing timeout / reconnect failed | H |
| `0x45` / `0x47` | header + "Success!" / "connected" / "pairing success" | link established / pairing done | H |
| `0x46` | header + "Pairing" / "pairing" | pairing in progress | H |
| `0x48` | blit the current background `[0x200001C0]` as a 135x240 frame | every screen change (first command queued) | H |
| `0x49` / `0x4A` / `0x4B` | year `2000+yy` (x=25,y=83), month (69,83), day (96,83), separated by "/" | RTC year `[0x200001C4]`, month `[0x200001C5]`, day `[0x200001C7]` | M |
| `0x4C` / `0x4D` / `0x4E` | hours / minutes / seconds as big digits with a 4-step roll animation (each re-queues itself, counters `[0x200001B0+0xB..0xD]`) | clock tick | M |
| `0x4F` | fill rect then battery percent number (x=35,y=131) and "%" (x=53); 3-digit variant when 100 | `[0x200000ED]` | H |
| `0x51..0x56` | 135x56 band at (0,83): six pictures (`0x11CD64, 0x130594, 0x1340A4, 0x137BB4, 0x14B3E4, 0x14EEF4`) | brightness level 0..5 bar | M |
| `0x58` | "USB" + "Fail!!!" / "connection failed" at y=150 | USB link failure | H |
| `0x59` / `0x5A` | 135x25 header strip at (0,0): L=0 `0x1C15E4`/`0x1C3042`, L=1 `0x1C4AA0`/`0x1C64FE` | menu header variants | M |
| `0x5B` / `0x5C` | 30x3 bar at (28,146) / (76,146) | language choice marker (2 options) | M |
| `0x5D` / `0x5F` | 50x28 picture at (41,58) (`0x28CD46` / `0x28D836`) | on / off style toggle picture | M |
| `0x5E` / `0x60` | 32x18 at (51,192) (`0x28C446` / `0x28C8C6`) | small toggle picture | M |
| `0x62` | text at y=148: "Colour NG!!!" (EN) / "this effect does not support colour" (CN) | colour refused | H |
| `0x63` / `0x64` | 30x3 bar at (65,122) / (156,122) | volume screen marker | M |
| `0x65` / `0x66` | 17x2 bar at (28,185) / (91,185) | volume screen marker | M |
| `0x67` / `0x68` | 30x3 bar at (23,210) / (85,210) | menu cursor, bottom row | M |
| `0x69` / `0x6A` | ":" at (83,35) / (35,35) | clock colons | H |
| `0x6B` | 135x180 band at (0,60) from `[0x200001C0] + 0x3F48` | brightness / speed bar page | M |
| `0x16..0x1C`,`0x21`,`0x2B..0x36`,`0x50`,`0x61`,`0x6C` | no-op (default branch) | reserved | H |

Events `0x49..0x4F`, `0x69`, `0x6A` draw only when `[0x200001D9]==1` (home screen) or are
queued by `DrawStatus`; the date/time digits use the `0x7CDC` RTC image (section 6).

### 2.4 Home-screen redraw: `0x10148` `DrawStatus` (H)

Reads the RTC (`0x7CDC`), resets the pump ring, then queues in order: `0` (background),
`1/2` Num, `3/4` Caps, `5/6` Win-lock, `7` OS icon, `9/0xA/0xB` link icon, battery
icon (`0xE` when charging and not full, else `0x10..0x15` by bucket), the six clock
events `0x49 0x4A 0x4B 0x4C 0x6A 0x4D 0x69 0x4E` and finally `0x4F` (percent).

---

## 3. The UI state machine `0x10794`

### 3.1 Input queue and producers (H)

`0x10764` (`PushUiInput(r0)`) writes a byte into a 50-entry ring at `0x200020D9`
(head `[0x200001D5]`, tail `[0x200001D6]` -> struct base `UI = 0x200001D4`), ignoring input
when the screen-active flag `[UI+0xF]` is set and the state is 0. `0x10794` pops one
input per call into `[UI+3]` and dispatches on the state byte `[UI+5]` (`0x200001D9`),
14 states through an inline halfword table at `0x107DE`.

| Input | Producer | Meaning |
|---|---|---|
| `0` | `0x12044` (slide-show timer, `[UI+0x1E]` counts up to `[UI+0x1C]`) | frame timer elapsed (next picture) |
| `1` / `2` / `3` | `0xB468` indicator tick | Num / Caps / Win-lock bit changed |
| `4` | no producer found (the OS-mode change in `0x42A`, `0x6D0..0x6D8`, queues draw events 7 and 6 directly instead) | state-1 handler exists (redraws the OS icon) but is never triggered by input |
| `7` | no producer found | state-1 handler would redraw the link icon |
| `5` | `0x4A38` (battery bucket changed) and `0x10794` itself | battery refresh |
| `6` | `0x2018` (charger pin debounce) | charge state changed |
| `8` / `0xA` | Fn+`=` press / release (`0x2798`, key code `0x01`) | next / value up |
| `9` / `0xB` | Fn+`-` press / release (code `0x02`) | previous / value down |
| `0xC` / `0xD` | Fn+Enter press / release (code `0x03`), also `0x2CD8` on a BT key | select / back |
| `0xA` | `0x2092` timer expiry | state timeout (state-dependent) |
| `0xE` | `0x42A` every 100 ms while the state is not 0 | heartbeat used for timeouts |

(`0xA` has two producers; both are listed because the dispatch cannot tell them apart.)

### 3.2 States (all emulated with RAM-zero start plus targeted variants)

| State | Name | What the state does | Leaves by | Conf |
|---|---|---|---|---|
| 0 | boot / idle animation | plays the factory picture set from ext `0x290100` (count in header byte 0 `[0x2000210B]`, frame index `[0x200001B6]`); input 0 draws the next frame (`0x48`). When the last frame is shown it arms the timer and, if the saved cursor `[0x200001DB]==9`, enters the user-picture state (`0x10730`), otherwise zeroes the battery poll counter, reads the battery once, sets state 1 and calls `DrawStatus` | timer | H |
| 1 | home / status | repaints Num (1), Caps (2), Win-lock (3), OS (4), battery (5: queues `0x10..0x15`/`0xE` then `0x4F`), link icon (7); input 8 enters the menu (state 2, cursor 1), input 9 jumps to user pictures (state 12) | 8 / 9 | H |
| 2 | menu | cursor `[UI+7]` 1..8 (0 = back to home, 9 = pictures). 8 = next, 9 = previous (cursor 1 + 9 returns home, 8 + 8 enters pictures), `0xC` selects (table below). Redraws with `0x48` + underline event | select | H |
| 3 | effect | `[UI+9]` effect index 0..19 (wraps; 19 is "off"). Input 8 / 9 steps it, calls the draw updaters `0x1061C`/`0x10310` (effect picture), resets brightness/speed to ROM `0x7004`/`0x7005`, runs `0xB000`, `0xD998`, `0xD9AC`, then saves (`0xDEEE`) | `0xC` -> menu | H |
| 4 | colour | `[UI+8]` colour 0..8 (nine swatches, events `0x22..0x2A`); colours are refused for effects that ignore colour (event `0x62`); stored in `S[0]` (`0x20000144`), then `ModeInit` + save | `0xC` | H |
| 5 | brightness | level 0..5 (`0x20000155`), `0xB000` converts it to PWM scale; six backgrounds at offsets `0, 0xFE44, 0x1FB64, 0x2F884, 0x3F5A4, 0x4F2C4` from the page base; draws bar `0x6B`; flashes the all-LED white warning `0xE04A(7)` at the ends; save | `0xC` | H |
| 6 | speed | level 0..5 (`0x20000157`), same pattern, backgrounds `0x5EFE4 ...`; save | `0xC` | H |
| 7 | (unused) | falls through to exit; no code | - | H |
| 8 | connection chooser | `[UI+0xC]` selector 0..5: 0 = USB, 1 = 2.4G, 2 = BT1, 3 = BT2, 4 = BT3, 5 = back. `0xC` on 0..4 sets link mode `[0xDE]` (0 USB / 1 BT / 2 2.4G) and slot `[0xDF]` (BT1=1, BT2=2, BT3=4), saves, releases keys (`0x20C6`), sends the link command (`0x4A82` USB, `0x4A90` 2.4G, `0x4A9E` BT) and queues the "Linking/Pairing" screen (`0x42`/`0x46`) | `0xC` | H |
| 9 | OS mode | `[UI+0xD]` 0/1 only (two options, markers `0x3E`/`0x3F`, `0x63`); `0xC` stores it to `[0x2000004C]` and saves. Modes 2 and 3 are unreachable here (confirms the earlier "cursor wraps at 2" note) | `0xC` | H |
| 10 | volume remote | Fn+`=` / Fn+`-` press send consumer usage `0xE9` / `0xEA` through `0x20000074` and `[0x2000005A]=1`, input 8/9 only; markers `0x63/0x64/0x65/0x66`; nothing stored | `0xC` | H |
| 11 | language | input 8 / 9 toggles `[0x200001DA]` (0 CN, 1 EN), saves; markers `0x5B`/`0x5C` | `0xC` | H |
| 12 | user pictures | slide-show of ext `0x740100` frames (header `0x740000`, loaded by `0x10714` into `0x2000210B`), `[0x200001B6]` frame index, `[UI+0xE]` count; input 9 returns toward the menu (cursor 8); input 8 leaves to home | 8 / 9 | H |
| 13 (`0xD`) | factory colour test | pump disabled; fills the panel red/green/blue/white with `FillRect(0xF800 ...)`, sets all LED PWM duty to 0x7F per colour (`0x149BC` slot list), drives the 10-LED chain through `0x6C16(0..3)`; `[UI+4]` selects the phase 0..3 | any mode key press (`0x2CD8`) | H |

### 3.3 Menu tree (state 2, `0xC` on cursor n)

| Cursor | Opens | Changes | Stored in page `0x8000` byte | Conf |
|---|---|---|---|---|
| 1 | state 8 (connection chooser) | link mode, BT slot, and sends the radio link command | `[0xA]`, `[0xB]` | H |
| 2 | state 9 (OS mode) | `0x2000004C` | `[0xC]` | H |
| 3 | state 3 (effect 0..19) | `S[2]` mode index and `S[1]` effect id, brightness/speed to ROM defaults | `[1]` (and 4, 5) | H |
| 4 | state 4 (colour 0..8) | `S[0]` | `[2]` | H |
| 5 | state 5 (brightness 0..5) | `0x20000155` | `[4]` | H |
| 6 | state 6 (speed 0..5) | `0x20000157` | `[5]` | H |
| 7 | state 10 (volume remote) | nothing stored | - | H |
| 8 | state 11 (language) | `0x200001DA` | `[0xF]` | H |
| 9 | state 12 (user pictures) | menu cursor remembered as 9 | `[0xD]` | H |

Every state's exit calls `0xDEEE` (SaveState), so one flash page write (1 KB erase +
program) happens per setting change.

### 3.4 What `0xDEEE` stores (page `0x8000`, 0x14 bytes, H)

| Byte | RAM source | Meaning |
|---|---|---|
| 0 | const `0xA5` | validity magic (a missing `0xA5` triggers factory reset `0x1DC0` at boot reveal end) |
| 1 | `0x20000146` (`S[2]`) | effect / mode index 0..19 |
| 2 | `0x20000144` (`S[0]`) | colour index |
| 3 | `0x2000015A` (`S[0x16]`) | per-key profile slot selector (see section 7) |
| 4 | `0x20000155` (`S[0x11]`) | brightness level 0..5 |
| 5 | `0x20000157` (`S[0x13]`) | speed level 0..5 |
| 6..9 | `0x20000188/189/18C/18A` | second-light preset, colour, brightness, speed |
| 0xA | `0x200000DE` | link mode 0/1/2 |
| 0xB | `0x200000DF` | BT slot mask |
| 0xC | `0x2000004C` | OS mode |
| 0xD | `0x200001DB` | menu cursor (9 = boot into user pictures) |
| 0xE | `0x2000004F` | per-OS-mode Win-lock mask |
| 0xF | `0x200001DA` | language |
| 0x10 | `0x2000004D` | undecoded flag byte (loaded back, no reader found by this pass) |

Defaults come from ROM page `0x7000`: `A5 0A 08 01 05 03 00 08 05 03 00 01 00 00 00 00 00`
(effect 10, colour 8, profile 1, brightness 5, speed 3, USB, BT1, Windows, language 0).
Loader `0xB086` first seeds brightness (`ROM[0x7004]`) and speed (`ROM[0x7005]`) from the
**ROM** page, and loads link mode, BT slot, OS mode, cursor, Win-lock mask, language and
the byte at `[0x2000004D]` from flash page `0x8000`. The end of the boot reveal
(`0xDB30..0xDB68`) then reloads mode index, colour, profile slot, brightness and speed
(`S[2]`, `S[0]`, `S[0x16]`, `S[0x11]`, `S[0x13]`) from the same flash page, so the saved
lighting is what the user sees after the reveal. (H)

---

## 4. Boot sequence

`main = 0x778`, order (H): `0x14052` clock (48 MHz), `0x13FA8` clock constant, `0xA58`
timer at `0x40042000` (period 0xF5BF, see 5), `0x8D0C` GPIO, `0x6F58` SysTick,
`0x1368E` timer and PWM block enable, `0xC5E` USB/NVIC/endpoint-buffer setup (calls
`0x1A36`, `0x1D9C`, clock again, six `0xC4C` endpoint buffer configs 0x40..0x180),
`0x7FA4(0x64)` delay, `0xB086` load state from page `0x8000`/ROM `0x7000`, `0x6334`
rainbow hue-plane tables (writes `0x20001D56..`, not UI), `0xE3D6` second-light load,
`0x1FEE` initial key-report defaults, `0x6D14` -> `0x8EA0` external-flash SPI1
(`0x40058000`) init, `0x13B7E` UART init (115200), `0x8E54` watchdog, `0xF054` first
screen draw (loads `0x290000` header, draws `0x290100` frame 0, state := 0), `0x13500`
battery/fuel-gauge init. The main loop then runs forever (section 4 of the main map).

**Boot reveal `0xDA5E` (H, read end to end).** This is LED effect id `S[1] = 0` (the
power-on value of the RAM block), selected by the `0xDBC8` switch in `LedFrame`
`0xDB9C`. Phase 0 (`S[7]=0`): one step per LED frame lights two LEDs per step to full
intensity (`0xFF` into plane `0x20001C88`), using the pair list at `0x149A4` (2 bytes per
step, step count = ROM byte `0x7FFE` = 12, so 24 LEDs, symmetric from the centre
outward). Phase 1 (`S[7]=1`): 18 column sweeps, each lights a 12-byte row list from
table `0x14A0F` (width byte at `0x14A7C`, count byte `0x14A7B`). After 18 sweeps (`S[5]>=0x12`)
the routine clears all planes (`0xB03A`), checks the magic at `0x8000` (factory reset
`0x1DC0` if not `0xA5`), copies the saved mode / colour / brightness / speed into
`S`, runs `0xB000`, `0xD9AC` (ModeInit) and re-applies the RGB-state page via `0x3B8E`
when `S[0] == 0xFF`; finally sets the "LED ready" flag `[0x200000E8] = 1`. So the keyboard
shows the reveal animation first and only then adopts the saved lighting.

**`0xBA28` and `0xB768` (H for what they compute, H for "never reached").**
`0xBA28` is the effect for `S[1] = 0x19` and `0xB768` for `S[1] = 0x1B`. Their only
initialisers are `0xDDA0` (sets `S[1]=0x19`, loads `0x14C46/0x14CA7/0x14B6D` tables)
and `0xDD5C` (sets `S[1]=0x1B`, clears the per-LED countdown array `0x2000170A`).
**Neither initialiser has a caller or a function-pointer reference anywhere in the
image** (also `0xDCDA`, `0xDD12`, `0xDE64`), so these are orphan LED states left over from
an earlier firmware: `0xB768` "Reveal" is a per-LED decay (`counter--` through the
`0x14DA2` curve, sentinel `ROM[0x14E22]-1`), `0xBA28` is a column pulse driven by `0x14CA7`.
Dead code; no key or command can start them.

Other `S[1]` ids that *are* reachable: `0x1A` (`0xC9C4` ShuttleRainbow init, from `0xCA90`),
`0x1C` (`0xC956` OffInit), `0x1D` (`0xDE12` ResetBlink, from the Fn+Esc hold and radio
command `0x1F`), `0x1E`/`0x1F` (other starters at `0xDE64`, `0xE94A`: orphans).

---

## 5. Timers, PWM, LED matrix scan, SysTick

### 5.1 What each timer does (functional roles H, register bit meanings U)

| Timer / peripheral | Base | Role | Evidence |
|---|---|---|---|
| SysTick | core | 0.5 ms system tick -> `0x900` fan-out (1 ms, 2 ms, 100 ms flags) | `0x6F58` |
| "scan timer" | `0x40006000` | raises IRQ19 (`0x611C`) once per LED time slice; its match flag is read/cleared at `0x40006080+0x28/+0x2C`. This is **the LED multiplex and key scan clock** | `0x611C`, `0x1368E` |
| PWM timers A, B, C | `0x40000000`, `0x40002000`, `0x40004000` (match regs at `+0x20..+0x4C`) | **15 PWM column channels**: timer `0x40002000` drives 7 channels (`+0x30,+0x34,+0x38,+0x3C,+0x40,+0x44,+0x48`), `0x40004000` 4 (`+0x20..+0x2C`), `0x40000000` 4 (`+0x20..+0x2C`). Duty value = LED intensity in a halfword, OR-ed with write key `0x5A000000` | `0x5D04`, `0x5E08` |
| PWM timer D | `0x4000A000` | extra channel(s) enabled/disabled with the others (`+0x28,+0x2C`) | `0x1364C`, `0x13614` |
| timer E | `0x40042000` | configured once at boot (`0xA58`: `[8]=0xF00`, `[0x10]=0xF5BF`, `[0]=0x3302`, `[4]=0x700`, `[0x18]=1`, `[0x24]=0xAA`); no reader found in the code I traced; probably the USB/low-speed helper or ADC time base. U |
| watchdog | `0x40010000` | fed every loop pass with `0x5AFA55AA` at `+0xC` | `0x7C6` |
| UART | `0x40054000` (+`0x4001C000`) | radio module link, 115200 | `0x13B7E` |
| SPI-like peripherals | `0x40058000` (SPI1, external flash), `0x4001C000` (panel SPI-DMA) | external flash / panel | `0x6D1C`, `0x7BB0` |
| clock enables | `0x4005E000` bits 5,6,7,8,10 | gate the five timers (`0x1368E` sets, `0x13782` clears for sleep) | `0x1368E` |
| NVIC | `0xE000E100/E280` | IRQ19 enabled by `0x13756` | `0x1368E` |

No buzzer: no timer channel drives an audio pin, and "Volume" is only a host remote.
**No dedicated screen-backlight PWM**: the backlight is a plain GPIO (P0.16, `0x40044000`
bit 16, `0x7A90` / `0x7AA4`); Fn+Del flips `[0x2000017C]` and calls one of them.

### 5.2 The LED matrix scan (`0x611C`, H structure)

Per interrupt (one "slice"), the ISR: reads and clears the scan-timer flag, stops all
timers, turns every LED row/column pin off (`0x60C0`, writes the clear register +0x28 of
ports 0/1/2/3), zeroes all PWM match registers (`0x1364C`) and the PWM block (`0x13764`),
sets the key-matrix pins (`0x393C`), then, **if a full key scan is not yet complete and the
LED engine is on** (`[0x20000042]==0`, `[0x20000145]!=0`), reads one key column through
`0x388E` into `0x20001353[col]` with column counter `[0x2000017E]` (0..14, 15 columns;
sets `[0x20000042]=1` on wrap). It then re-enables PWM (`0x13614`), loads the duty
values for the next slice (`0x5D04` for the R/G/B data, `0x5E08` for the pin
selection), restarts the timers and increments the slice counter `[0x2000017D]` (0..20).

* **21 slices = 3 colours x 7 row-groups.** `0x5D04`'s switch maps slice 0..6 to the R
  array rows at `0x2000179C + k*0x2A`, slice 7..13 to G (`0x200018C2 + k*0x2A`), slice
  14..20 to B (`0x200019E8 + k*0x2A`) (`0x2A` = 21 halfwords per row-group, of which 15 are
  used). So the board multiplexes **7 anode row-groups x 3 colours** with **15 PWM
  cathode/column channels**; 7 x 15 = 105 positions for 83 LEDs.
* Slot-to-LED order is `ROM[0x1511C]` (144 bytes) as in the main map; `0xB152` writes one
  slot (`SetPwm(slot,R,G,B)` into the three arrays); `0xB118` recomputes the frame
  gain from the brightness table `ROM[0x151C9]` (or `0x151D1` for the multicolour
  variant): `gain = S[0x28] * table / 0x190`, stored in `S[0x2A]`/`S[0x2C]`.
* The scan is therefore fully interleaved with the LED drive: the key scan period equals
  21 slice periods per 15-column pass; the exact time per slice depends on the scan
  timer period register written in `0x1368E` (`[0x40006000+0x20] = 0x5A0000FF`), which
  I could not turn into microseconds without the SN32F290 datasheet. U for the number.

---

## 6. Battery, charging, I2C, RTC

### 6.1 Polling and percent (H unless noted)

* Poll: the 100 ms block of `0x42A` increments `[0x2000010A]` **only while no key is
  down** (`[0x20000099]` and `[0x2000009B]` zero); at **300 counts (30 s)** it clears the
  counter, sets `[0x200000EA]`, calls `0x135EE` (read gauge) and `0x4A38` (bucket).
  After a deep-sleep wake the counter is preset to 0x118 (280) so the first read comes
  about 2 s later. `0x10794` (state 0 -> 1) also forces one read.
* `0x135EE` (`BatteryRead`): `0x13228` (raw cell-voltage-like value into
  `[0x200021CC+4]`), `0x1354C` (percent, `[0x200021CC+8]`), `0x13200` (third value into
  `[0x200021CC+0xC]`).
* `0x1354C` (`FuelGaugeRead`): reads register 4 (SOC integer) and register 5 (SOC
  fraction in 1/256). If the integer is above 100 it counts an error (`[0x200021C8]`); at
  the 6th consecutive error it re-initialises the gauge (`0x1352E` -> `0x13500`).
  Otherwise `ui = ((reg4*256 + reg5) * 100) / 0x6000` (0x6000 = 96*256), i.e. 96 % raw is
  shown as 100 %. A second term `value*10000/0x6000/100` gives hundredths for a
  hysteresis: the displayed percent only changes when the new value differs from the old
  by 2 or more, or the fraction is large (the `±1` window and the `0x14 / 0x3D` test), which
  avoids flicker. Result is the percent at `0x200000ED` after `0x4A38`.
* `0x4A38` bucket: `>95` -> 5, `>75` -> 4, `>50` -> 3, `>25` -> 2, `>5` -> 1, else 0
  into `0x200000EC`; any change queues UI input 5. It also feeds the radio frame `A7`.

### 6.2 The fuel-gauge part and its register map (M)

* Bit-banged I2C master on port 0 (`0x40044000`): byte helpers `0x13C48` (stop), `0x13C7E`
  (clock/read ack), `0x13CBC` (write byte), `0x13D16` (start), `0x13E5A` (read byte),
  `0x13F00` (ack/nack). Register read `0x8C00(reg, buf)` and write `0x8C8C(reg, buf)`
  use slave **0xC6 write / 0xC7 read** (7-bit 0x63) with 100 retries per byte.
* The routine set matches the usual CW2015-style driver: `0x13500` init, retries 3 times
  `0x13480`, which reads register 8 (config) and 0xB (mode/status), checks bit 7 of the mode
  byte and compares an 80-byte profile (registers `0x10..0x5F`) with the copy at
  `0x20000208`; on a mismatch `0x133CE` rewrites it and `0x13378` performs the
  restart sequence (writes `0xF0`, `0x30`, `0x00` to the mode register with 10 ms waits,
  `0x2710` microseconds). Registers decoded: 4 = SOC integer, 5 = SOC fraction, 8 =
  config/mode write target in this routine, `0x10..0x5F` = battery profile. Voltage
  (`0x13228`) and RRT/alert (`0x13200`) paths exist but their output has no user. The
  part number is not stated in the image (L: CW2015 or a pin-compatible CW20xx).

### 6.3 Charging detection (M)

`0x2018` (called from `0x42A` once per 100 ms pass) samples **port 1 bits 17 and 16**
(`0x40046000`): value bit 0 = P1.17, bit 1 = P1.16. A change restarts a debounce count
of 100 passes (10 s); when stable it stores the value to `[0x20000053]`, sets
`[0x20000055] = 1` when bit 0 is high (charger present / charging) or clears
`[0x20000055]` and `[0x20000056]`, queues UI input 6, and sets `[0x20000056] = 1`
when bit 1 is high and `[0x20000055]` is set. `DrawStatus` shows the **charging icon
(`0xE`) when `[0x55]` is set and `[0x56]` is clear**, else the level icon, so P1.16 reads as
a "charge done" input (the pair looks like CHRG/STDBY pins of a charger IC; L for the exact
pin meaning). The idle sleep countdown does not look at either flag in this image.

### 6.4 RTC (M)

`0x7CDC` (`RtcRead`) reads **7 bytes from register 2** of slave **0xA2/0xA3**
(`0x13EA6`, PCF8563 layout: seconds, minutes, hours, days, weekdays, months, years) into
`0x20002630`, converts BCD to binary in `0x200001C4..0x200001CA` (with clamps 59 / 59 / 23 /
31 / 12 / 99) and, **if the home screen is shown**, queues the matching clock draw events
(`0x4E` seconds, `0x4D` minutes, `0x4C` hours, `0x4B` day, `0x4A` month, `0x49` year) only
for the fields that changed. It runs on the 100 ms path of `0x42A` while no flash
command is active, and inside `DrawStatus`. Write path: `0x7E6E`/`0x7ECA` (called from the
USB clock command `0x39DC` and radio command `0x0C`), which uses `0x13DD4` (I2C write
of 7 bytes). The weekday register is read but never displayed.

---

## 7. Dormant per-key editor and the 10 profile slots

**What exists (partly decoded, M).** Fn-layer codes `0xD0`, `0xDC`, `0xDD`, `0xDE` and `0xD8`,
`0xE8`, `0xE9`, `0xAE`, `0xEF`, `0xF7` are tested in `0x2798` / `0x2CD8`:

* `0xD0` (`0x2A2A`): toggles the editor flag `[0x20000153]`; with the flag on it
  clears/saves palette buffers: `0x1EAE(page, ram=0x2000160E, offset, 0x7E)` writes the
  126-byte per-LED palette to a flash slot. Slot offsets seen: `0x8200, 0x8280, 0x8300,
  0x8380, 0x8400, 0x8480, 0x8500` for selector values 1..7 (plus `0x8080, 0x8100, 0x8180`
  in the same page for the low selectors), matching the "10 slots 0x8080-0x8500" claim.
* `0xDC/0xDD/0xDE` (`0x2BEC/0x2C14/0x2C3E`): set the slot selector `[0x2000015A]` to 1/2/3,
  force per-key mode (`[0x20000145]=0`, `[0x20000146]=S[0]`), run `ModeInit`, save.
* `0xE8`: calls `KeyRecord` `0x2708` (start a keystroke recording into the store at
  `0x8800`); `0xE9` (`0x2AF0`) arms playback by clearing `[0x2000005E]`; playback is done by
  the sequence player in `0x2440` from `0x8800/0x8840/0x8880/0x88C0` (4 slots of 64 bytes,
  2 bytes per key: usage + modifier, a 0 usage ends it).
* `0x9F` (Fn+X) toggles `[0x20000163]` (called "editor state" earlier): it clears the
  second-light chain planes and calls `0x7AA4` / `0x7A90`. It is **not** the editor flag;
  the earlier label was wrong. Real editor flag is `[0x20000153]`.

**Can it be reached? No (H).**

1. The only producer of those codes would be the ROM position->code tables at `0x1477C`,
   `0x147C0`, `0x14804`, `0x1483A` (68 bytes each, pairs of "HID usage, internal code").
   I scanned all four: they contain `0xD1..0xD7, 0xDA, 0xDB, 0xDF, 0xF0..0xF2, 0x9F`
   and the plain keys, but **none of `0xD0, 0xD8, 0xDC, 0xDD, 0xDE, 0xE8, 0xE9, 0xAE, 0xEF,
   0xF7`**.
2. Code stage order in `0x318E`: Fn swap `0x2FEA` -> mode keys `0x2CD8` -> Fn light keys
   `0x2798` -> flash keymap `0x24DE`. The flash keymap (user data from the app) is looked
   up **after** the stage that compares those codes, and its kind handlers write the
   report directly, never back into `0x2798`.
3. Kind 7 and the macro player build reports with `0x2176` and bypass `0x2798` too.
4. No other code path writes those values (a search for the immediates in the key code
   region found only the compare instructions).

So the editor, the 10 slots and the keystroke recorder are dead on a stock board even
when the app writes arbitrary keymaps. A hardware debugger or a patched ROM table
would be needed. The USB opcode `0x20` live LED write is a different, working path.

---

## 8. RAM flags

### 8.1 `0x20000062` / `0x20000066` (H): readers found

Base `0x20000060` is the "key engine tail" struct. Layout seen: `+1 [0x61]` sequence
play armed (set by `0x2AFA` = code `0xE9`), `+2 [0x62]` multi-tap armed (set by key kind
7), `+6 [0x66]` step counter. Reader/writer: **`0x2440`** (previously labelled "KeyDiff"),
called once per scan from `0x3704`:

1. A pre-divider `[0x20000041]` lets it act every 4th call.
2. If `[0x61] == 1` (stored keystroke sequence): reads key + modifier pairs from the store
   (`0x8800 + 0x40*[0x2000005F]`), each into `[0x20000046]` / `[0x20000049]`, calls `0x2176`.
3. Else if `[0x62] != 0` (**kind 7**): increments `[0x66]`; on an **even** value it
   presses the key `ptr[value>>1]` where `ptr = [0x20000088]` is the address of the entry
   itself (set by the kind-7 handler `0x26EC`, so bytes 1..3 of the 4-byte keymap entry),
   on an **odd** value it releases all (`0x20C6`); at value 7 it stops (`[0x62]=0`).
   Net effect: **kind 7 sends up to three consecutive taps (press+release) with the
   usage codes in bytes 1, 2, 3 of the entry** (unused bytes must be 0 and send an empty
   press). Each tap step takes 4 scan calls.
4. So the old statement "no consumer: inert" is wrong; kind 7 works if the keymap page
   has `07 u1 u2 u3` for that key. (H for the mechanism; not run on a keyboard.) The
   modifier byte is not set by this path (taps are plain usages).

### 8.2 `0x2000003C` (H)

| Bit | Meaning | Set at | Cleared at |
|---|---|---|---|
| 0 | a 64-byte feature/output **SET_REPORT data packet is waiting** for the command state machine | `0x19C4..0x19C8` in `0x194C` (EP0 OUT data stage: after the 16-word read into `0x200012EC+0x14` and after the fixed 8-byte pair check, when the packet is not that special pair); `0x19DE` clears it instead when a live-LED window is open (`[0xB0]==2 && [0xB2]!=0`) | `0x39EA`, `0x3B1E`, `0x3B40`, `0x3C36`, `0x3FFC` (consumers) and `0x4342` (timeout reset in `0x4316`) |
| 1 | a **GET_REPORT** is pending (host wants to read the reply) | `0x1C6A` in `0x1C60` | `0x3D36`, `0x3FAC`, `0x403C` |

`0x194C` is therefore "UsbEp0OutData" (the earlier map called it EP0 IN), and the
fixed-pair comparison sits inside it at `0x19B2..0x19BE`.

---

## 9. Function naming: previously unnamed functions

Only functions not already named in section 20.3 of `FIRMWARE_MAP.md`. "Conf": H/M/L.
Function boundaries come from the earlier index; entries marked (data) are table or
literal regions the index mistook for code.

### 9.1 Start-up, power, NVIC, GPIO

| Addr | Name | Purpose | Conf |
|---|---|---|---|
| `0xC8` | `ScatterLoad` | copy `.data`, zero `.bss` | H |
| `0x120`, `0x128`, `0x13E`, `0x8F68`, `0x1426C` | `CrtThunks` | C-runtime glue around `0x12C` | L |
| `0x98C` | `DeepSleepPrepare` | NVIC enable of wake IRQs before `wfi` | M |
| `0xD0A` | `WakeIrqDisable` | NVIC disable helper used after link changes | L |
| `0x1274` / `0x1286` / `0x12A2` | `NvicEnable` / `NvicDisable` / `NvicClearPending` | ISER / ICER / ICPR writes (`0xE000E100`, `0xE000E280`) | M |
| `0xD8C` | `WakeGpioInit` | P1 pin interrupt setup for wake | L |
| `0x8D0C` | `GpioInit` | (named in main map) | H |
| `0x8E2C`, `0x8E46` | `WdtIrqEnable`, `WdtFeedFromIsr` | watchdog NVIC + feed | M |
| `0x7F4C`, `0x7F5E` | `ClockGate`, `WdtKick` | `0x40060000` / `0x40010000` helpers | L |
| `0x7F8A` | `DelayInit` | prepares `0x7F78` delay | L |
| `0x138A4` | `ClockUnlock` | `0x40062000` unlock writes (orphan) | L |
| `0x13B76` | `UartBaud` | writes divisor `0x317` | M |
| `0x13F6C`, `0x14244` | `StackCheckFill` | fills stack ranges (`0x20002798..0x20002D98`) | L |

### 9.2 USB (low level and class requests)

| Addr | Name | Purpose | Conf |
|---|---|---|---|
| `0xB2C` | `UsbEpRead` | EP data read into `0x20000030..` (called from `0xEA0`) | M |
| `0xC4C` | `UsbEpConfig(ep, size)` | per-endpoint buffer/size config (`0x4005C048`) | M |
| `0xE40..0xE94` (9 stubs), `0xECA` | `UsbEpIrqN`, `UsbEpArm` | one tiny handler per endpoint event, set `0x4005C048` | M |
| `0x100E`, `0x101E`, `0x1078`, `0x1096`, `0x10C2` | `UsbClockOn/Off`, `UsbSuspendEnter/Resume` | clock switching around suspend (`0x10C2` is called by the USB loop `0x2E4`) | M |
| `0x116C`, `0x117A`, `0x118C`, `0x119E`, `0x11B4`, `0x11F6` | `UsbReg*` | register read/modify helpers for `0x4005C000` | L |
| `0x1240` | `UsbFifoRead` | reads one FIFO word to `[0x20000034]` | M |
| `0x125C` | `UsbEpStall`/`Clear` | | L |
| `0x1326`, `0x1332`, `0x1344`, `0x1358` | `UsbBusEvents` | reset / SOF flags in `0x200012D8` | L |
| `0x1362`, `0x13AA`, `0x13E6`, `0x147A`, `0x14BA` | `UsbStdReq_*` | GET_STATUS / CLEAR_FEATURE / SET_FEATURE / SET_ADDRESS / SET_CONFIG | M |
| `0x14D6`, `0x1566`, `0x15CA`, `0x1600`, `0x1674`, `0x1724` | `UsbDescriptorReq`, `UsbGetDescriptor`... | descriptor transfers (`0x14554`, `0x10180` tables) | M |
| `0x17C0` | `UsbStdDispatch` | standard-request switch | M |
| `0x1A36` | `UsbInit` | called from `0xC5E` | M |
| `0x1AB8..0x1CDC` | `UsbClassReq_*` | HID class: GET_REPORT, SET_REPORT, IDLE, PROTOCOL; `0x1C60` sets pending-read bit 1 | M |
| `0x1D56` | `UsbClassDispatch` | dispatcher | M |
| `0x1D9C` | `UsbDescPtrInit` | initialises `0x200012EC` pointers | L |
| `0x194C` | `UsbEp0OutData` | EP0 OUT data stage: copy 64 B, compare fixed pair, set bit 0 of `0x2000003C` | H |
| `0x2016` | `NopHook` | empty | H |
| `0x1FB0` | `FlashWriteChunk` | called by `0x3C22`, uses `0x138FA` verify | M |

### 9.3 Key and command helpers

| Addr | Name | Purpose | Conf |
|---|---|---|---|
| `0x2018`, `0x2092` | `ChargerDebounce`, `UiTimer100` | charger-pin sampler; countdown that queues UI input `0xA` | H / M |
| `0x2440` | `SequencePlayer` | stored key sequence + kind-7 three-tap (was "KeyDiff") | H |
| `0x2FC6` | `FnTableLookup` | reads `0x1477C`.. position-to-code tables | M |
| `0x2CD8` | `ModeKeys` | (also: Fn+hold timers `[0x2000006E]`, test-mode entry for code `0xDF`) | H |
| `0x318E` | `KeyPostProcess` | code stage pipeline, modifier remap (`0xE3<->0xE2` etc.), then `0x24DE` | H |
| `0x38E8` | `PinSwitch` | switch on a port number (data region) | L |
| `0x3B12`, `0x3E60`, `0x3E6A`, `0x434A` | `CmdAck`, `CmdLenCheck`, `CmdWindowCheck`, `NvicMaskCmd` | command-engine helpers | L |
| `0x43B2`, `0x49F8` | `ShowLinkScreen_*` | set background by language, queue `0x48`, screen state := link status | M |
| `0x43F8`, `0x440E` | `LinkTimerSet` | radio link countdown setters | L |
| `0x4AF4`, `0x4B28` | `LinkCmdClear`, `LinkFlagsClear` | clear link flags after a mode change | L |

### 9.4 Screen, fonts, external flash

| Addr | Name | Purpose | Conf |
|---|---|---|---|
| `0x6D1C` | `Spi1Xfer` | one byte on `0x40058000` | H |
| `0x6D6C` | `ExtFlashReadBegin` | issue read command + start DMA | M |
| `0x6D96`, `0x6DD2`, `0x6E18`, `0x6E78` | `ExtFlashRead/…` | block read / chunk copy; `0x6E18` services USB (`0xA90`, `0x3704`) while waiting | M |
| `0x6F06` | `ExtFlashWriteFromRadio` | used by the radio screen-upload command | L |
| `0x8EA0`, `0x8F4C` | `Spi1Init`, `Spi1Cfg` | external flash SPI | M |
| `0x7800`, `0x7808` | `PanelCmdWrite`, `PanelDataWrite` | one SPI byte with DC pin | M |
| `0x7A90`, `0x7AA4` | `BacklightOn`, `BacklightOff` | P0.16 set/clear (polarity not verified) | M |
| `0x1397C`, `0x139EC` | `PanelSpiInit`, `SpiBitDelay` | panel SPI | M |
| `0x12708`, `0x12712`, `0x12724`, `0x12778`, `0x1273E`, `0x1278C`, `0x12832`, `0x12878` | `GlyphBit*` | bit-level glyph blitters (2/4/8 px per step) | L |
| `0x12924`, `0x12A1C`, `0x12B20`, `0x12C16` | `DrawGbGlyph_{N}` | GB2312 glyph painters, four font sizes (tables `0x19C68`, `0x1960C`, `0x19210`) | M |
| `0x12D8C` | `DrawAsciiGlyph` | ASCII glyph via fonts at `0x1552A`, `0x1599E`, `0x15F8E`, `0x167FE` | M |
| `0x1304A`, `0x130E4` | `NumDigits`, `DrawFloat` | digit helpers; the float variant uses soft-float `0x141FE`, `0x142E8` | L |
| `0x13174`, `0x10272` | `DrawOrphan_*` | no callers | L |
| `0x1061C`, `0x10310` | `DrawEffectPicture` | per-effect picture selection | M |
| `0x10730` | `EnterUserPictures` | state 12 + load `0x740000` header | H |
| `0x10714` | `LoadPictureHeader(extAddr)` | 192 bytes -> `0x2000210B` | H |
| `0x1078A` | `UiTimerSet` | `[UI+0x1C]=r0`, `[UI+0x1E]=0` | H |
| `0x12044` | `SlideshowTimer` | counts `[UI+0x1E]`, queues input 0 | H |
| `0x1207E` | `UiRemoteApply` | applies a remote (radio) effect change, uses the brightness backgrounds | L |
| `0x12014`, `0x12382`, `0x12412`, `0x1248E`, `0x124E6`, `0x125B2` | `ShowSettingScreen_*` | orphan screen helpers (colour, speed, brightness variants); no callers | L |
| `0x12640` | `ShowConnScreen` | called from `0x2CD8` BT key | M |
| `0x5BBC` | `DrawClockBlob` | orphan, draws numbers and a fill | L |

### 9.5 LED / second light (non-maths)

| Addr | Name | Purpose | Conf |
|---|---|---|---|
| `0xDCDA`, `0xDD12`, `0xDD5C`, `0xDDA0`, `0xDE64` | `Orphan LED states` | no caller, no pointer reference | H |
| `0xDE12` | `ResetBlinkStart` | `S[1]=0x1D`; called by `0x42A` and `0x5644` | H |
| `0xDFC6` | `SavePaletteRaw` | orphan, writes `0x20001408` via `0x1EAE` | L |
| `0xCDA2`, `0xD3E0`, `0xD54E`, `0xD70C` | `ModeInit helpers` | per-mode table loaders, call `0xB03A` | M |
| `0xE288`, `0xE3C4`, `0xE6DC` | second-light helpers | speed/colour fill | L |
| `0xE94A..0xEF8E` (11) | second-light orphan effects | no callers | L |
| `0x62CC`, `0x6284`, `0x62A4`, `0x62A6`, `0x62C4` | `Orphan LedFx` | table-driven fade, no caller | L |
| `0x63C2`, `0x63E8` | `PlaneLookup`, `Orphan` | `0x63C2` switch for the PWM arrays (called by `0x5644`, `0x6560`) | L |

### 9.6 Dead radio driver (nRF24-class, bit-banged SPI)

All of this is reachable only from `0x804` (no caller), so it is dead code; it shows
the board family once had a transceiver on bit-banged SPI. Pins (H): CSN = P0.14, CE =
P0.15 (`0x40044000` bits 14/15), SCK = P4.5, MOSI = P4.6 (`0x4004A000`), MISO = P1.9
(`0x40046000`).

| Addr | Name | Purpose | Conf |
|---|---|---|---|
| `0x4B98` | `SoftSpiByte` | 8-bit MSB-first transfer | H |
| `0x4BD8`, `0x4BFA` | `NrfWriteReg`, `NrfReadReg` | CSN low + command byte + data | H |
| `0x4C1A` | `NrfFlushClear` | command `0xE2` (FLUSH_RX), STATUS clear | M |
| `0x4C56`, `0x4C7E`, `0x4CB0`, `0x4CE6`, `0x4D62`, `0x4DCC`, `0x4E00`, `0x4E20`, `0x4FC0`, `0x4FE2`, `0x5010`, `0x502E`, `0x505C`, `0x5102`, `0x5150`, `0x5162`, `0x51B0`, `0x51CC`, `0x53F4`, `0x54E4`, `0x5552`, `0x559A`, `0x55A6`, `0x5606` | `Nrf*` | register init, address (pair data at `0x1FFF0C00`, `0x148D4` table), pipe setup, TX/RX payload, report builders (`0x51CC` is the big loop that mirrors `0xA90` reports) | L |

### 9.7 Battery / I2C (from section 6)

| Addr | Name | Purpose | Conf |
|---|---|---|---|
| `0x8C00`, `0x8C8C` | `I2cRegRead`, `I2cRegWrite` | slave `0xC6/0xC7` | H |
| `0x13200`, `0x13228`, `0x13266` | `GaugeReadWord*` | gauge reads | M |
| `0x13282`, `0x132E4` | `GaugeInit1/2` | | M |
| `0x131E0` | `DelayUs10ms` | the 10 ms wait for gauge mode writes | M |
| `0x133CE` | `GaugeWriteProfile` | write 80-byte profile | M |
| `0x13378` | `GaugeRestart` | `0xF0 / 0x30 / 0x00` | M |
| `0x13480` | `GaugeProfileCheck` | | M |
| `0x1352E` | `GaugeReinit` | | M |
| `0x13D52`, `0x13D8A`, `0x13DD4`, `0x13EA6` | `I2cWrite*`/`I2cReadN` | multi-byte transfers (RTC slave `0xA2/0xA3`) | M |
| `0x7E08`, `0x7EF8` | `RtcFormat`, `RtcRefresh` | BCD to binary / refresh | L |

### 9.8 Data regions the index showed as functions

`0x6FE4` (2076 bytes), `0x8F78` (8328 bytes, scatter-load source), `0x7FD6`..`0x8C00`
(about 3 KB between the delay stub `0x7FD6` and the I2C code: a data block), `0x13F5E..0x13F68`
(vector default handlers), `0x141F4`, `0x14278`, `0x142E8` (`__aeabi` float helpers; the
list of "callees" printed by the index there is garbage). Not code.

---

## 10. Open questions and still undecoded

1. **Timer register semantics.** Which bits of the five timers' control, prescale and
   match registers set the slice time, the PWM period and the PWM mode, and the exact
   role of timer `0x40042000`. Needs the SN32F290 datasheet; the code only shows *what*
   is written. (U)
2. **Real time per LED slice and full-matrix refresh rate.** Same dependency.
3. **External-flash content.** All backgrounds, icons and fonts (`0x120874`.. etc.) live
   outside the image. Their meaning is inferred from the draw code only. The updater
   exe probably carries the resource pack, but it was not parsed (untrusted data, not
   opened). (U)
4. **Draw-event gaps.** Events `0x0F`, `0x1D..0x20`, `0x5D..0x60`, `0x63..0x68` are
   marker bars/pictures whose exact screen role is inferred (M); `0x0F` fill colour `0x99`
   is a guess at "clear".
5. **Timeout behaviour of states 8..12** (`[0x200001F4..0x200001F8]` heartbeat counters,
   inputs `0xA/0xE`): the counters are set but I did not trace what clears each screen
   after inactivity. (U)
6. **Page `0x8000` byte `0x10`** (`0x2000004D`): loaded back, no reader found. (U)
7. **Per-key editor** and **slot save/load details**: only the entry points are decoded;
   not reachable anyway (section 7). The exact slot offsets for the three lowest slots are
   inferred. (M)
8. **Charger pin meaning** (P1.17 / P1.16) and the **gauge part number**. (L)
9. **Whether the nRF24-class cluster was ever enabled** at build time (the `0x804` entry
   has no caller; a build option is possible). (L)
10. **Clock units**: `0x12044` slide-show timer unit (2 ms vs 100 ms tick) and thus
    the frame delay of user pictures. (M)
11. **Which physical key is code `0xDF`** for the factory colour test in each OS-mode
    table variant (tables identified, the variant selection by `[0x2000004C]` was not
    traced to the end). (M)
12. **The meaning of `S[1]` ids `0x1E`/`0x1F`** and the second-light orphan effects
    `0xE94A..0xEF8E` (no callers). (L)
