# Firmware decode, round 6: every function against a model

Image: Chilkey ND75 V1.03 (SN32F290, 262,144 bytes, word sum 0x25FD). Reading and emulation only.
Nothing was sent to a keyboard. The boot area and the ROM hand-off are left alone on purpose.

## 1. Numbers

Share of the 69,196 code bytes (481 functions):

| Confidence | Before, by the tags in the docs | Now |
|---|---|---|
| H | 45.7 % (155 functions) | **99.7 %** (477) |
| M-H | 2.8 % (13) | 0.3 % (3) |
| M | 26.1 % (110) | 0 |
| L | 12.0 % (96) | 16 bytes (1) |
| U (tagged unknown) | 0.1 % | 0 |
| no tag | 11.5 % (98) | 0 |
| no name | 1.7 % (8) | 0 |

The published 32.7 % was the first tag found for a function in fewer docs; the same rule gives
31.3 % today. The two columns use different rules. The old H meant "a doc says H". The new H means
one of these:

- **E, 98.8 % of the bytes.** A Python model written from the decode does the same as the emulated
  code over many random and edge inputs: the whole RAM, all register writes and calls in order with
  their arguments, and the return value. At least 90 % of the function's instructions must have run.
- **R, 0.9 %.** Every instruction was read and accounted for: start-up, main loop, empty handlers.

What H does not say:

- It says what the code does with the bytes it gets, not what the radio module, the charger or the
  board mean by them (section 9).
- Comparisons can miss a difference. As a test, 1,386 random bits were flipped in the code, up to 3
  per function; 1,310 flips (94.5 %) were noticed. Most of the other 76 change nothing (unused
  registers, the same condition written another way). The rest sit in delay loops, in status polls,
  which the harness mostly answers as ready, or in checks for codes that no key table holds.
- Time is not part of a comparison.

Data: 64 regions cover the rest of the image without a gap. Without the 155,500 bytes of fill,
99.3 % is H. The end block 0x3FF00 (256 bytes) was not looked at.

Tables: `tools/fw/functions.tsv` (address, size, name, confidence, evidence) and `tools/fw/data.tsv`.
Repeat with `coverage.py IMG table`, `coverage.py IMG data` and `difftest.py IMG`.

Not H: `0x12C`, `0x13E`, `0x14C` and the boot branch of `0x18A6`.

## 2. Start and main loop

- Reset `0x13F44` sets flash waits and clocks. `0xC0` unpacks 0x264 bytes of start values from
  `0x19F14` to RAM, clears the next 0x2B34 bytes and enters `main` (`0x778`).
- `main`: clock, pins, SysTick, timers, USB, 100 ms wait, light settings, LEDs, screen, UART,
  watchdog, panel queue, battery gauge. Then forever:

| Order | Call | Work |
|---|---|---|
| 1 | watchdog | feed |
| 2 | `0x42A` | everything on the 1, 2 and 100 ms ticks |
| 3 | `0x3704` | keys and macros, once the LEDs run |
| 4 | `0xDB9C`, `0xE876` | key light, second light; not in the factory test |
| 5 | `0x10794`, `0xF0AA` | screen states, one draw job |
| 6 | `0x4448` | radio link |
| 7 | `0x2E4` or `0x194` | USB reports, or wireless idle and sleep |

- Ticks (SysTick every 0.5 ms): `[4]` 0.5 ms, `[3]` and `[0x68]` 1 ms, `[2]` 2 ms, `[5]` 100 ms. All
  100 ms counters follow from this: mode key hold 3 s, battery poll 30 s, live lighting window 5 s.
- `[7]` is never reset, so the clock is not read in 4 of every 256 passes of 100 ms.

## 3. Keys and reports

- **Codes 0x78 and up in the boot report: yes, but only by the user's own doing.** With the stock key
  map no layout produces one, with or without Fn (`keys_emu.py codes`). A key bound to usage 0x80
  sends `00 00 80 00 00 00 00 00`, and A held with it `00 00 80 04 ..`. Three-tap entries and macros
  can do the same.
- **Fn held is not visible to the host.** No report carries it. Letting go of Fn sends a release of
  everything.
- **A second Fn key works.** Caps Lock bound to `02 00 AF 00`: Caps + F1 sends the consumer usage
  0x183, F1 alone is F1 again after release.
- Shortcut usages in a kind-2 entry: table in FIRMWARE_MAP 5.3.
- Only 5 of the 6 slots are used. Key 6 and up go to the NKRO report.
- Code `0xF7` would swap WASD with the arrows, `0x98` and `0xF8`.. are handled too. No key table holds
  them, so all of this is dead.
- Debounce counts for presets 1 to 5: 2, 3, 7, 10, 14 scans. Any other value: 3.
- USB command `0x19` ("ignore the key map") is undone by the next command, so it is of no use.

## 4. Macros disturb each other

Settles the open point of DECODE_5 (`keys_emu.py cross`). "Macro key" is any kind-6 key.

| Running macro | What another macro key does |
|---|---|
| mode 2, until pressed again | its press stops the macro |
| mode 3, while held | its release ends the macro after the current round, though the first key is still down |
| mode 4, step by step | its release plays one more step |

## 5. Radio link

- **Config replies `91` go out once.** With a silent module a key frame `A1` goes out at 0, 5 and 11 ms;
  a `91` reply is not saved for repeats, nor are `61 0D 0A` and `A6 00`. A lost reply therefore does
  not mean that the write failed.
- When several reports wait, the order is `A6 00`, ACK, `A1`, `A2`, `A3`, `A4`, `A5`, `A6`, `A7`, `A8`,
  `AB`, `A9`, resend, `91`. With the link down, a boot report becomes `A6 00`.
- In USB mode a waiting report also stops the receiver from reading module frames.
- A received burst has no length limit (known from DECODE_5, confirmed by the model).
- The nRF24 driver is complete but nothing calls it. Its carrier test loses the channel argument and
  always uses 0x25.

## 6. External flash

Commands used, all on SPI1 with chip select P0.13:

| Command | Use |
|---|---|
| `03` | read |
| `06` | write enable |
| `20` | erase 4 KB |
| `02` | program a page |
| `05` | status |
| `90` | read ID, no caller |

The wait after an erase polls the status up to 500 times, then goes on without an error. Each poll
includes a key scan and takes 0.63 ms (no flash wait state) to 0.94 ms (one). In all **0.32 to 0.47 s**,
plus SPI and interrupt time, which the model leaves out (`flash_wait_time.py`). From general knowledge,
common 128 Mbit chips need about 45 ms for a 4 KB erase and 0.3 to 0.4 s at worst. So the wait is
normally ample and close to the limit only with a worn or slow chip. The chip marking would settle it.

## 7. Pins, gauge and clock chip

- **Charger.** P1.17 high = charging, P1.16 high as well = full, both after 200 ms of a steady level.
  Only the battery icon uses them. What they are wired to needs the board.
- **Wake pins** P0.10, P1.1 and P1.2 wake on both edges. Nothing else reads them.
- **Gauge.** I2C 0xC6/0xC7, CW2217 family. Shown percent = raw percent / 0.96, with hysteresis.
- **Clock chip.** I2C address 0xA2 with the register layout of a PCF8563 or BM8563. The part itself
  is not named in the image. The day limit tests the hour by mistake, and setting the clock never
  sets the weekday. The weekday is not shown, so neither is visible in normal use.

## 8. Firmware bugs and corrections

Small bugs found by the models:

- Browsing effects on the screen sets brightness 5, speed 3 and direction 0 with every step, and saves.
- When the screen is redrawn in the menu, the cursor appears two tiles too early (`0x1207E`).
- Packet memory copies over a 256-byte border overrun the stack buffer (`0x1F56`); no caller does it.
- The recorder always saves to its first slot, but playback reads four.
- 12 px Chinese has its own table, `0x1918E`: five times the same character. No caller.
- The factory reset leaves the effect page, the custom picture and the macros.

Corrected in the other docs after checking each point again:

| Doc | Points |
|---|---|
| MAP, MAP_2, NOTES | Fn and consumer table addresses; PFPA, noise detector and SPI0 DMA instead of "timer E", "wake pin" and "UART"; key kind 7; live window 5 s; charger debounce 200 ms; nRF24 on P3; UI input 0xA never comes; no wake by UART |
| NOTES, HANDOFF | Fn+Esc 3 s; pairing hold 3 s; macro delay in ms |
| UI_WIRELESS | dead `A6 52`; `5B 21` and `5B 22`; reset keeps the link; boot order; answered open questions |
| RADIO_IMAGE | length of the erase wait; 12 px font |
| DECODE_5 | `91` is not repeated |
| DECODE_3, DECODE_4, COMPLETENESS | open points and edit lists that are done |

## 9. Still open

| Item | Settled by |
|---|---|
| Meaning of `A6 00`, `A6 51`, `A6 55` to the module, and when it sends `5B 21/22/23` | listening on P1.6 and P1.7 |
| Pictures on the external flash, its size and erase time | the chip marking and a read of the chip |
| What P1.16, P1.17, P0.10, P1.1 and P1.2 are wired to | the board |
| Exact type of the gauge and of the clock chip | the chip markings |
| Exact scan time (140-167 us) | a scope |
| Bytes 0x903C..0x903F (`AA 55`) of the options page | no reader in the image |
| End block 0x3FF00 and the ROM hand-off | left alone on purpose |

## 10. For the app

**App-relevant.** Nothing here was changed in the app.

1. **Key tester drops keys.** `input.rs` throws away a whole boot report if one slot is above 0x77, so
   modifiers and up to four other keys vanish while such a key is held. Only happens with a user's own
   binding or macro (section 3). Better to skip just that slot.
2. **A second Fn key is possible** with `02 00 AF 00`. The app does not offer it.
3. **Lost replies on 2.4G.** The keyboard sends a write reply once. `dongle.rs` (`send_acked`) reports an
   error if it does not come, although the write may have worked. Sending the same frame again is safe,
   except that frame 0 erases the page, so all frames after it must follow.
4. **Two macro keys at once** disturb each other (section 4). Worth a line where modes 2 to 4 are chosen.
5. **Fn cannot be shown** in the key tester.
6. **No fault found** in what the app sends for macro delays, debounce, sleep, clock, live lighting and
   music colours, or in its size limits.
