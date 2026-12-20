# ND75 V1.03 built-in lighting modes: bit-exact model and test vectors

Scope: firmware `ND75_ISO-HFD80CP100-1.14 V1.03 20250611` (SN32F290, Cortex-M0), image 262144 bytes.
This file answers FIRMWARE_MAP section 19 (the "M-level" LED modes) and gives a reference
model that reproduces the firmware's per-LED PWM output frame by frame. Companion file with
golden vectors: `docs/led_vectors.json` (layout in section 9).

Method (all done offline, nothing was sent to hardware, the exe was never run): the flash
image was copied out of the updater exe, loaded into a Unicorn Cortex-M0 emulator, and the
firmware's own functions were called the way the main loop and the 0.5 ms tick call them:
per tick `0xDD44` (fade divider), `0xDFF4` (frame countdown), `0xDB9C` (LED engine, with R4
set non-zero as the main loop leaves it, so the compose step `0xB164` runs on every pass);
`0x3B8E` for a state packet (apply); `0x33D0` for a key press or release; `0xD9AC` for a
mode init. A hand-written model (section 8, Python) was then run in lock step with the
emulator and compared on every tick (PWM output of all 83 LEDs, plus all 126 intensity
planes). Result: **0 mismatches over more than 1,000,000 compared ticks** (663,201 of them are the vector runs themselves; random sequences of
mode switches with random colour, rainbow flag, brightness 0..7, speed 0..7, direction byte
0..3, colour index 0..8 and 0..6 random key presses per segment, plus per-key mode with random
pages). The 74 vectors in the JSON file come from the emulator and were asserted equal to the
model while they were generated.

## 1. Status per mode

"Bit-exact" means: the model's planes, colour planes and final 16-bit PWM values equal the
firmware code's, tick for tick, in the emulator. Two things are outside that claim for every
mode (section 10): the real random numbers of RandomColour, and the board-specific overrides
(indicator LEDs, limit flash). Modes that call RandomColour are exact in everything except
which table entry is drawn.

| Mode | Name | Bit-exact | Random colour used | Notes |
|---|---|---|---|---|
| 0 | Static | yes | no | rainbow variant = 9 ring gradient, custom = all at once on the first frame |
| 1 | Single on | yes | rainbow, on press | reaction in section 6 |
| 2 | Single off | yes | rainbow, all LEDs at init and on release | |
| 3 | Glittering | yes | rainbow | per-LED sawtooth, start planes from ROM |
| 4 | Falling | yes | rainbow | 7-step cycle, fade on |
| 5 | Colorful | yes | no | direction is forced to 0 at every init |
| 6 | Breath | yes | no (rainbow = palette steps) | 128 frames per breath |
| 7 | Spectrum | yes | no | colour and rainbow flag ignored |
| 8 | Outward | yes | no | rainbow variant forces direction 0 |
| 9 | Scrolling | yes | no | rows |
| 10 | Rolling | yes | no | columns |
| 11 | Rotating | yes | no | 32 diagonals of 3 LEDs |
| 12 | Explode | yes | rainbow | key reaction, fade on |
| 13 | Launch | yes | rainbow | key reaction, planes cleared every frame |
| 14 | Ripples | yes | rainbow | key reaction, four diagonal rays, fade on |
| 15 | Flowing | yes | rainbow | direction cleared on mode change |
| 16 | Pulsating | yes | rainbow | fade on |
| 17 | Tilt | yes | rainbow | direction cleared on mode change |
| 18 | Shuttle | yes | col index 8 only (rainbow flag = hue variant, no random) | |
| 19 | Off | yes | no | not reachable over USB (state byte 0 = 20 is rejected) |
| 20 | Per key | yes | no | page 0x9C00, see section 7 |

FIRMWARE_MAP section 10/19 had several wrong or vague statements; corrections are in section 11.

## 2. Engine: time base, period, fade, compose

All LED code works on **126 entries indexed by LED number**: colour planes `R,G,B` (RAM
`0x20001B0E`, `0x20001B8C`, `0x20001C0A`) and the intensity plane `P` (`0x20001C88`). Everything
below is in ticks of 0.5 ms (SysTick, FIRMWARE_MAP section 3).

* **Frame period.** `ticks = floor(base * sfac[speed] / 400)`, `sfac = 255, 225, 185, 150, 100, 75, 40, 40` for speed
  index 0..7 (state byte 10 is used as the index directly; the app uses 1..5). `base` is set by each mode's init
  (column `base_ticks` in `frame_periods` of the JSON; table in section 3). A frame
  is due when the countdown reaches 0 (`0xDFF4`: decrement 16-bit counter each tick; at 0
  reload and set "frame due"). `0xB118` reloads the counter and the reload value
  with the new period when the recalc flag is set. **Every state packet (0x3B8E) sets the
  recalc flag and restarts the countdown**, so the first frame after an apply comes one full
  period later (a mode shows nothing but its init planes until then; Static custom shows
  black for the first period).
* **Fade.** Only when the mode's fade flag is 1 (modes 4, 12, 14, 15, 16, 17 and 18 non-rainbow). `0xDD44` sets a flag
  every 3rd tick (1.5 ms); `0xDB9C` then does `P[i] -= 1` for every non-zero plane
  (255 to 0 in 382.5 ms), before the effect function of the same pass.
* **Compose** (`0xB164`, runs on every main-loop pass, idempotent). For each of the 83 LEDs in the LED list:
  `if P[led] == 0: pwm = (0,0,0) else pwm_c = ((C[led] * P[led]) * level) >> 16` for c in R,G,B, with
  `level = [0, 48, 96, 144, 192, 255, 255, 255][brightness_index]` (state byte 9; level 0 = black in every mode).
  Maximum output is 253. The result is written to the three 16-bit PWM arrays (index = LED number).
  Not modelled: indicator overrides and blanking conditions (section 10).
* **Colour source.** The app's state always has colour index `0xFF`. Then "custom colour"
  (state bytes 1..3) applies when the rainbow flag (byte 8) is 0, otherwise the mode's rainbow behaviour.
  Firmware colour index 0..7 = palette entry (`0x1493E`), 8 = rainbow (on-keyboard Fn+PgDn path only). Per mode, the
  init and the frame function pick the source exactly as coded in section 8.
* **Direction.** State byte 11 is 1 or 2 to set the direction flag `dir = 1`, anything else `dir = 0`
  (stored before the mode init runs, so an init that clears it wins; see quirks). Counters count up when
  `dir = 1` and down when `dir = 0`.
* **Mode init is conditional.** Each mode init only resets the effect state (planes, counters,
  period, fade) when the effect id changes. Re-sending the same mode keeps running state
  (Breath phase, Explode masks, ...) but still re-applies colours, brightness and period
  (vector T1, T5). Spectrum, Colorful and the Rotating, Outward and Shuttle rainbow inits (`0xD3E0`, `0xCDA2`, `0xC9C4`) reset
  unconditionally; the Scrolling and Rolling rainbow inits (`0xD54E`, `0xD70C`) reset when the effect id changes.

### Quirks found while porting (all verified in emulation)

1. Colorful (mode 5) clears the direction flag at every init: it always runs "down" (`dir=0`).
2. The Outward rainbow variant (`0xCDA2`) also clears the flag at every init: direction byte is ignored there.
3. Flowing (15) and Tilt (17) clear the flag only when the effect id changes, and the state
   packet stores the direction before the init runs: the first apply after a mode switch
   runs with `dir = 0`; applying the same packet again keeps the direction (vector T3).
4. Only modes 5, 8, 9, 10, 11, 15, 17 and 18 read the direction flag; every other mode ignores the direction byte (including Falling, Explode, Launch, Ripples, Pulsating).
5. Single off (mode 2) with rainbow draws a random colour for **every** LED at init and again for the released key.
6. Ripples with the app colour 0xFF + rainbow initialises the colour planes as palette entry `led & 7`, but every lit LED
   gets a fresh random colour each frame anyway; with colour index 8 the init leaves the planes untouched.
7. Speed index 6 and 7 behave like 40/400 and are not reachable from the app.
8. Mode index 19 (Off) cannot be selected with a state packet (byte 0 = 20 is rejected by `0x3B9C`).

## 3. Frame periods

`frame_periods` in the JSON has the full table. Base periods in ticks (0.5 ms): Static 300, Single on 160, Single off 160,
Glittering 300, Falling 700, Colorful 100, Breath 240, Spectrum 200, Outward 100 (rainbow variant 80), Scrolling 100,
Rolling 80, Rotating 80, Explode 150, Launch 400, Ripples 240, Flowing 200, Pulsating 400, Tilt 600, Shuttle 350
(rainbow variant 80), Off 400. Frame period in ms for speed index 0..5 (indices 6 and 7 use factor 40, about
0.53 of index 5, and are not reachable from the app):

| Mode | 0 | 1 | 2 | 3 | 4 | 5 |
|---|---|---|---|---|---|---|
| base 80 (Rolling, Rotating, rainbow Outward/Shuttle) | 25.5 | 22.5 | 18.5 | 15.0 | 10.0 | 7.5 |
| base 100 (Colorful, Outward, Scrolling) | 31.5 | 28.0 | 23.0 | 18.5 | 12.5 | 9.0 |
| base 150 (Explode) | 47.5 | 42.0 | 34.5 | 28.0 | 18.5 | 14.0 |
| base 160 (Single on/off) | 51.0 | 45.0 | 37.0 | 30.0 | 20.0 | 15.0 |
| base 200 (Spectrum, Flowing) | 63.5 | 56.0 | 46.0 | 37.5 | 25.0 | 18.5 |
| base 240 (Breath, Ripples) | 76.5 | 67.5 | 55.5 | 45.0 | 30.0 | 22.5 |
| base 300 (Static, Glittering) | 95.5 | 84.0 | 69.0 | 56.0 | 37.5 | 28.0 |
| base 350 (Shuttle) | 111.5 | 98.0 | 80.5 | 65.5 | 43.5 | 32.5 |
| base 400 (Launch, Pulsating, Off) | 127.5 | 112.5 | 92.5 | 75.0 | 50.0 | 37.5 |
| base 600 (Tilt) | 191.0 | 168.5 | 138.5 | 112.5 | 75.0 | 56.0 |
| base 700 (Falling) | 223.0 | 196.5 | 161.5 | 131.0 | 87.5 | 65.5 |

(Exact: `ticks = base*sfac/400` truncated, ms = ticks / 2.)

## 4. Geometry and tables (all in the JSON `tables`)

* LED numbers: 21 per row for rows 0..4 (`led = 21*row + col`), row 5 uses its own numbers (105.. and 111.., 114..119 etc.).
  The firmware draws only the 83 LEDs of the LED list `0x149BC`; the PWM array index is the LED number.
* Effects address the keys through the **column table** `0x14B6D`: `COL[8*c + r]` for column c = 0..14 and row r = 0..5 gives the LED
  number (108 = no LED at that grid position, e.g. column 14 rows 3-4). Row-major effects (Scrolling) use r as the group, column-major
  (Rolling, Shuttle, masks) use c.
* **Rings** (`0x14A0F`, 9 rings x 12 entries around LED 69, 108 = padding), **diagonals** (`0x14BE5`, 32 x 3 LEDs).
* **Key reaction input**: the key engine hands `0x33D0` a matrix scan index `kidx = [0x20000045]` (`8*scan_col + scan_row`, 0..119) and a down flag.
  Table `0x14A7D` (`matrix_index_to_col_row` in the JSON) maps it to (col, row) of the effect grid; (0,6) entries have no LED.
  So a press at LED L is the call `key(col,row,down)` with `(col,row)` such that `COL[8*col+row] == L`. `led_to_matrix_index` lists the kidx per LED.
  Columns 11..14 are reachable (kidx up to 117).
* **LED -> per-key slot**: the per-key page (mode 20) is 144 slots; slot i lights LED `ROM[0x15120 + i]` (108 = none), see `slot_to_led_0x15120` and
  the inverse `led_to_perkey_slot`. (FIRMWARE_MAP lists this table at 0x1511C; the real start is 0x15120, the four bytes before it are code.)
  The app's keymap slot numbering (page*16+n) is a different thing, and the app's own `perkey::led_slot` should be checked against this table.
* Hue wheel `0x14E24` (192), triangle `0x14C46` (96), decay `0x14DA2` (128; Single on/off use the first 64), palette `0x1493E`, ring gradient `0x14980`, random colour table `0x14FE1` (107),
  start tables for every mode (`start_tables`).

## 5. Shared RAM arrays used by the model (address = firmware RAM address)

| Name | Address | Used by |
|---|---|---|
| `CNT[g]` | 0x200014D3 | wave counters: Outward 9 rings, Scrolling 6 rows, Rolling 15 columns, Rotating 32 diagonals |
| `P0,P1,P2[g]` | 0x2000150F, 0x2000153C, 0x20001569 | hue phases (R, G, B) of the rainbow variants (45 bytes apart) |
| `Q0,Q1,Q2[c]` | 0x20001596, 0x200015A5, 0x200015B4 | Shuttle rainbow, second phase set |
| `MASK` | 0x200015C3 | 15-byte arrays: A=+0, B=+15, C=+30, D=+45; Falling/Tilt use A as one mask per column; Explode/Launch use A,B; Ripples A,B,C,D |
| `E[c]` | 0x200015FF | Pulsating column masks |
| `PH[led]` | 0x2000168C | Colorful per-LED hue phase (126) |
| `CT[led]` | 0x2000170A | Single on/off per-key counter (126) |
| `S5,S6,S9,S0C,S21,PH0..2` | 0x20000149.. in the state block | counters and flags (see code) |

## 6. Key reactions (`0x33D0`)

Called once per key press and once per key release with the effect id of the running mode.
Only ids 7, 9, 8, 0x0F, 0x13 do anything (modes 1, 2, 12, 14, 13). `led = COL[8*col+row]`. `lit(led)` below means
`P[led] = 255; if rainbow_mode: RandomColour(led)` (`rainbow_mode` = colour index 8, or 0xFF with the rainbow flag).
The effect function of the next frame continues from the changed state. Mask bit r of column c = row r.

* **Single on (id 7)**: press: `CT[led] = 63; if rainbow_mode: RandomColour(led)`; release: `CT[led] = 62`; both then `P[led] = DECAY[CT[led]]`.
  Frame (every `period`): for each LED with `CT` not 0 and not 63: `CT -= 1; P = DECAY[CT]` (62 frames from the release value 62 down to 0; a held key keeps 255).
* **Single off (id 9)**: init: all `P = 255`, all `CT = 63`. Press: `CT[led] = 0; P[led] = DECAY[0] = 0`. Release: `CT[led] = 1; random colour if rainbow_mode; P[led] = DECAY[1]`.
  Frame: for each LED with CT not 0 and not 63: `CT += 1; P = DECAY[CT]` (fades back up over 62 frames until CT = 63).
* **Explode (id 8)**, press only: `bit = 1<<row; A[col] |= bit; B[col] |= bit;` then `for k in 1..14: A[k-1] |= A[k]` (ascending) and `for j in 14..1: B[j] |= B[j-1]` (descending),
  then draw every set bit of `A|B` (so the pressed column and both neighbours light at once). Frame: shift `A[k-1] = A[k]` (k = 1..14), `B[j] = B[j-1]` (j = 14..1), `A[14] = 0; B[0] = 0`, draw `A|B`:
  one front runs left, one right; the fade (1 per 1.5 ms) makes the trail.
* **Launch (id 0x13)**, press only: `A[col] = B[col] = 0x3F` (the whole column), draw `A|B`. Frame: clear all planes (no fade), shift as in Explode, draw `A|B`:
  two full-height bars leave the column in opposite directions (visible for exactly one frame each step).
* **Ripples (id 0x0F)**, press only: `A[col] = B[col] = C[col] = D[col] = 1<<row` (assignment, not OR), draw `A|B|C|D` (only the pressed LED). Frame (fade on), all in place and in this order:
  `A[0] >>= 1; D[0] = (D[0]<<1) & 0xFF;` for k = 1..14: `A[k-1] |= A[k]; A[k] >>= 1; D[k-1] |= D[k]; D[k] = (D[k]<<1) & 0xFF`;
  then `B[14] >>= 1; C[14] = (C[14]<<1) & 0xFF;` for k = 13 down to 0: `B[k+1] |= B[k]; B[k] >>= 1; C[k+1] |= C[k]; C[k] = (C[k]<<1) & 0xFF`; then draw `A|B|C|D`.
  Net effect (checked by printing the masks): an expanding diamond around the key, one column and one row per frame in every direction. A and D carry the left half (A towards row 0, D towards row 5), B and C the right half;
  bits shifted beyond row 5 or below row 0 are lost; the fade leaves the interior glowing behind the front.
* All other ids ignore key events (no reaction code); Falling, Flowing etc. are free-running.

## 7. Per-key mode (20) in the render path

Reached by state byte 0 = 0 or 0x80. Init `0xCB14`: effect id `0x12`, fade off, planes cleared when the id changes, frame forced due. For the app colour 0xFF
(`0xC4A4` every frame and the init itself) each of the 144 slots i reads the 32-bit word at flash `0x9C00 + 4*i`: if its low byte equals `i`
(erased flash 0xFFFFFFFF never matches) then `LED = ROM[0x15120 + i]` gets `R = byte1, G = byte2, B = byte3, P = 255`, otherwise `P[LED] = 0`.
No effects, no direction, no speed (speed only drives the idle frame timer); brightness level multiplies in compose, so brightness index 0 is black.
The colour index 0..9 branch (ROM default maps at `0x8180` ...) belongs to the dormant on-keyboard editor and is not modelled. Vectors "Per-key #1/#2" cover it.
Note the page is read at init (apply) and by the frame function every frame, so a page write shows after the next frame.

## 8. Per-mode cheat sheet and the reference model

Cheat sheet (details and exact order of operations are in the code below; `rb` = rainbow_mode, i.e. colour index 8, or 0xFF with the rainbow flag set):

* **0 Static** (id 1, base 300). Frame: while `S6 < 9` reveal ring `S6` (LEDs `RINGS[S6]`, colour palette[col] if col < 8 else `GRAD[S6]`, P=255), `S6 += 1`. With colour 0xFF it then repaints all nine rings at once (`GRAD[ring]` if the rainbow flag, else the custom colour) and sets `S6 = 9`, so with the app colour the whole board lights on the first frame.
* **1 Single on / 2 Single off** (ids 7/9, base 160): section 6. Init of 1: all P=0, CT=0; of 2: all P=255, CT=63 (random colour for all LEDs when rb).
* **3 Glittering** (id 6, base 300). Init `P[i] = ROM[0x14EE6 + 2i]` (126 values), colours as init (random for all LEDs when rb). Frame: `P>0: P-=1`, else `P=255` and (rb) new random colour. 255 frames per sawtooth, every LED with its own phase.
* **4 Falling** (id 16, base 700, fade). Init `A[c] = ROM[0x14D74+c]`, lit bits drawn. Frame: `A[c] = (A[c]&0x7F)<<1; if bit 7: A[c] = 1`; every set bit r < 6 lights `COL[8c+r]` (P=255, random if rb). Cycle 7 frames.
* **5 Colorful** (id 5, base 100). Init (always): `PH[led] = ROM[0x14D57 + led%6]` = 0,32,..,160, colour `wheel[p], wheel[p+64], wheel[p+128]` (index mod 192), all P=255, `dir = 0`. Frame: `p = p-1` (0 wraps to 191) for every one of the 126 entries (`dir` is always 0; the `+1` branch exists but is unreachable from init). Cycle 192.
* **6 Breath** (id 2, base 240). `S9 = DECAY[S5]; S5 += 1`; at 128 `S5 = 0` and, when rb, `S21 = (S21+1) mod 8` and every LED takes palette[S21]; all P = S9. Init colour: palette 0 (red) when rb. 128 frames per breath (64 up, 64 down).
* **7 Spectrum** (id 3, base 200). Phases 0x40, 0x80, 0 each +1 per frame (wrap at 192); every LED is `(wheel[ph0], wheel[ph1], wheel[ph2])`, P=255. Cycle 192. Ignores colour and rainbow flag.
* **8 Outward** (id 21 / rainbow id 22): 9 ring counters, `CNT[r]` start `ROM[0x14D3F+r]` (0,8,..,64): `dir=1: +1 (wrap at 96 to 0)`, `dir=0: -1 (0 wraps to 95)`; all 12 LEDs of ring r get `P = TRI[CNT[r]]`. Rainbow variant (base 80): 3 hue phases per ring (start `ROM[0x14D4B+r]` + 0x40/0x80/0) stepping +1/-1 mod 192, colour = wheel, P=255; the init clears `dir`.
* **9 Scrolling** (id 20 / rainbow id 4, base 100): same with 6 row counters (start `ROM[0x14D33+r]`, rainbow `0x14D39`), group = the 15 LEDs of row r.
* **10 Rolling** (id 10 / rainbow id 11, base 80): 15 column counters (start `0x14CA7`, rainbow `0x14CBB`), group = the 6 LEDs of column c.
* **11 Rotating** (id 12 / rainbow id 13, base 80): 32 diagonal counters (start `0x14CCF`, rainbow `0x14D01`), group = `DIAG[d]` (3 LEDs).
* **12 Explode, 13 Launch, 14 Ripples**: section 6 (frame shift rules) with ids 8, 19, 15.
* **15 Flowing** (id 17, base 200, fade). Cursor `S5` walks the LED list: `dir=1: S5 = 82 if S5 == 0 else S5-1`, `dir=0: S5 = (S5+1) mod 83`; the LED `LEDLIST[S5]` gets P=255 and the colour (palette: all LEDs recoloured; custom: that LED gets the custom colour; rb: random for that LED). A trail from the fade. 83 frames per lap.
* **16 Pulsating** (id 14, base 400, fade). Column masks `E[c]` (init `ROM[0x14D5D+c]`, flag `S0C = 1`). Frame: `E[0..8] = E[1..9]` (shift left), `E[14..10] = E[13..9]` (shift right); then column 9 bounces: if `S0C != 1`: `E[9] >>= 1; if E[9] & 1: S0C = 1`, else `E[9] = (E[9]&0x7F)<<1; if bit 7: S0C = 0`. Drawn rows: row r lit when bit r+1 of `E[c]` is set (bit 0 and bits 7 are invisible). A pattern emanates outward from column 9 in both directions.
* **17 Tilt** (id 24, base 600, fade). Column masks start `ROM[0x14D8B+c]` = 1,2,4,8,16,32 repeated; `dir=1`: `m = (m&0x7F)<<1; if bit 7: m = 1`; `dir=0`: `m >>= 1; if m == 0: m = 0x20`. Lit bits r<6 light `COL[8c+r]`.
* **18 Shuttle** (id 23, base 350, fade; rainbow id 26, base 80, no fade). Cursor `n` in 0..14 bouncing like Flowing (`dir=1` counts down, wrap 0 -> 14; `dir=0` counts up, wrap 15 -> 0): lights rows 0, 2, 4 of column n and rows 1, 3, 5 of column 14-n. Rainbow variant: per column hue phases P (+1) and Q (-1) mod 192; even rows use P for `dir=0`, odd rows use Q (swapped for `dir=1`).
* **19 Off** (id 28): planes cleared every frame.
* **20 Per key**: section 7.

The model (Python 3; `ROM` is the 262144-byte image; runs as is: `FW().apply(mode, rgb, rainbow, brightness, speed, dirbyte)` then `tick()` per 0.5 ms). `rc_index` is the
test stub for RandomColour (the real value depends on the SysTick timer). This exact file was used for the lock-step comparison and for the vectors (apart from the ROM path).

```python
"""Reference model of the ND75 V1.03 LED engine: hand port of the Thumb code, verified tick-for-tick against the firmware in an emulator.
FW.apply() = state packet (0x3B8E); FW.tick() = one 0.5 ms tick, returns the PWM triples of the 83 LEDs; FW.key(kidx,down) = 0x33D0."""
import sys
ROM=open(sys.argv[1] if len(sys.argv)>1 else 'nd75_v103_image.bin','rb').read()   # 262144-byte flash image, offset 0 = flash 0x0000
def rc_index(k): return (k*37+11)%107   # TEST STUB for RandomColour: the real firmware draws from the SysTick timer (not reproducible)
WHEEL=list(ROM[0x14e24:0x14e24+192]); WLEN=ROM[0x14ee4]     # 192
TRI=list(ROM[0x14c46:0x14c46+96]); TRILEN=ROM[0x14ca6]       # 96
DECAY=list(ROM[0x14da2:0x14da2+128]); DEC_A=ROM[0x14e22]; DEC_B=ROM[0x14e23]  # 64, 128
PAL=[tuple(ROM[0x1493e+3*i:0x1493e+3*i+3]) for i in range(8)]
GRAD=[tuple(ROM[0x14980+3*i:0x14980+3*i+3]) for i in range(9)]
COL=list(ROM[0x14b6d:0x14b6d+120])           # COL[8*col+row] -> LED, 108 none
RINGS=[list(ROM[0x14a0f+12*r:0x14a0f+12*r+12]) for r in range(9)]
DIAG=[list(ROM[0x14be5+3*d:0x14be5+3*d+3]) for d in range(32)]
LEDLIST=list(ROM[0x149bc:0x149bc+83]); NLED=ROM[0x7fff]
SFAC=list(ROM[0x151c9:0x151c9+8]); BLEV=list(ROM[0x151b0:0x151b0+8])
ROWBIT=list(ROM[0x148c4:0x148c4+8])
KEYCR=[(ROM[0x14a7d+2*i],ROM[0x14a7d+2*i+1]) for i in range(120)]
SLOT2LED=list(ROM[0x15120:0x15120+144])
RCTAB=[tuple(ROM[0x14fe1+3*i:0x14fe1+3*i+3]) for i in range(107)]
def u8(x): return x&0xff
class FW:
    def __init__(s,perkey=None):
        s.col=0; s.id=0; s.mode=0; s.frame=0; s.recalc=0
        s.s5=s.s6=s.s7=0; s.s9=0; s.s0c=0; s.fade=0
        s.bidx=0; s.blevel=0; s.sidx=0; s.sfac=0; s.dir=0
        s.ph=[0,0,0]; s.fdiv=0; s.fpend=0; s.s21=0
        s.base=0; s.cnt=0; s.rel=0
        s.rgb=(0,0,0); s.rainbow=0
        s.R=bytearray(126); s.G=bytearray(126); s.B=bytearray(126); s.P=bytearray(126)
        s.M=bytearray(0x400)     # RAM 0x20001400..0x200017ff (all effect arrays live here)
        s.rcn=0
        s.perkey=perkey or {}
    # M addressing: 0x2000xxxx -> offset xxxx-0x1400
    def m(s,a): return s.M[(a&0xffff)-0x1400]
    def ms(s,a,v): s.M[(a&0xffff)-0x1400]=v&0xff
    # ---- colour helpers
    def b01c(s,led,idx):  # 0xB01C
        r,g,b=PAL[idx]; s.R[led]=r; s.G[led]=g; s.B[led]=b
    def bb06(s,led):      # RandomColour (stubbed index sequence in tests)
        i=rc_index(s.rcn); s.rcn+=1
        s.R[led],s.G[led],s.B[led]=RCTAB[i]
    def custom_fill(s):
        for i in range(126): s.R[i],s.G[i],s.B[i]=s.rgb
    def b03a(s):
        for i in range(126): s.P[i]=0
    def rand_lit(s,led):
        """colour hook used by every effect when it lights an LED (c.f. 'if col==8 or (col==0xFF and rainbow) bb06')"""
        if s.col==8 or (s.col==0xFF and s.rainbow==1): s.bb06(led)
    # ---- 0xB118 period
    def b118(s):
        if s.recalc:
            s.recalc=0
            s.sfac=SFAC[s.sidx]
            v=(s.base*s.sfac)//400
            s.cnt=s.rel=v&0xffff
    def b000(s): s.blevel=BLEV[s.bidx]
    # ---- apply (0x3B8E) 
    def apply(s,mode,rgb,rainbow,bright,speed,dirbyte):
        s.col=0xff; s.rgb=tuple(rgb); s.rainbow=rainbow
        s.dir=1 if dirbyte in (1,2) else 0
        s.mode=mode
        s.bidx=bright; s.b000()
        s.modeinit()
        s.sidx=speed; s.recalc=1
        s.b118()
    # ---- compose 0xB164 (no indicator overrides)
    def compose(s):
        out=[]
        for led in LEDLIST[:NLED]:
            p=s.P[led]
            if p==0: out.append((0,0,0))
            else: out.append(tuple(((c[led]*p)*s.blevel)>>16 for c in (s.R,s.G,s.B)))
        return out
    # ---- per tick (0.5 ms)
    def tick(s):
        # 0xDD44 fade divider
        s.fdiv+=1
        if s.fdiv>2: s.fdiv=0; s.fpend=1
        # 0xDFF4 frame countdown
        s.cnt=(s.cnt-1)&0xffff
        if s.cnt==0: s.cnt=s.rel; s.frame=1
        # 0xDB9C
        if s.fpend:
            s.fpend=0
            if s.fade:
                for i in range(126):
                    if s.P[i]: s.P[i]-=1
        if s.frame:
            s.frame=0
            s.run_effect()
        s.b118()
        return s.compose()

# ===================== modes =====================
A_CNT=0x14d3   # shared counter array  (rows 6 / cols 15 / diag 32 / rings 9)
A_P0=0x150f; A_P1=0x153c; A_P2=0x1569   # hue phase arrays (45 each)
A_MASK=0x15c3                           # Explode/Launch/Ripples/Falling/Tilt masks (15 each, +15 steps)
A_Q0=0x1596; A_Q1=0x15a5; A_Q2=0x15b4   # Shuttle-rainbow second phase set
A_PH=0x168c                             # Colorful per-LED phase (126)
A_CT=0x170a                             # Single on/off per-key counter (126)
A_E=0x15ff                              # Pulsating columns
class FW(FW):
    # ---- colour init helpers
    def ci_std(s):                      # col<8 palette, custom if not rainbow
        if s.col<8:
            for i in range(126): s.b01c(i,s.col)
        elif s.col==0xff and s.rainbow==0: s.custom_fill()
    def ci_rand_all(s):                 # d874/d2a6 style: col>=8 or rainbow -> random for all
        if s.col<8:
            for i in range(126): s.b01c(i,s.col)
        elif s.col==0xff and s.rainbow==0: s.custom_fill()
        else:
            for i in range(126): s.bb06(i)
    def reset_(s,id_,base,fade):
        s.b03a(); s.base=base; s.recalc=1; s.id=id_; s.fade=fade
    def modeinit(s):
        {0:s.i0,1:s.i1,2:s.i2,3:s.i3,4:s.i4,5:s.i5,6:s.i6,7:s.i7,8:s.i8,9:s.i9,10:s.i10,11:s.i11,12:s.i12,13:s.i13,14:s.i14,15:s.i15,16:s.i16,17:s.i17,18:s.i18,19:s.i19,20:s.i20}[s.mode]()
    def mset(s,a,vals):
        for i,v in enumerate(vals): s.ms(a+i,v)
    def mzero(s,a,n):
        for i in range(n): s.ms(a+i,0)
    # 0: Static d976
    def i0(s):
        if s.id!=1: s.reset_(1,300,0)
        s.s6=0
    # 1: Single on d904
    def i1(s):
        if s.id!=7: s.reset_(7,160,0)
        s.ci_std()
        for i in range(126): s.P[i]=0; s.ms(A_CT+i,0)
    # 2: Single off d874
    def i2(s):
        if s.id!=9: s.reset_(9,160,0)
        s.ci_rand_all()
        for i in range(126): s.P[i]=255; s.ms(A_CT+i,DEC_A-1)
    # 3: Glittering d2a6
    def i3(s):
        if s.id!=6:
            s.base=300; s.recalc=1; s.s5=0; s.id=6; s.fade=0
            for i in range(126): s.P[i]=ROM[0x14ee6+2*i]
        s.ci_rand_all()
    # 4: Falling d32e
    def i4(s):
        if s.id!=0x10:
            s.b03a(); s.base=0x2bc; s.recalc=1; s.s5=0; s.id=0x10; s.fade=1
        s.ci_std()
        for c in range(15):
            m=ROM[0x14d74+c]; s.ms(A_MASK+0xb4-0xb4+c,m)    # 0x150f+0xb4 == 0x15c3
            for r in range(6):
                if m>>r&1:
                    led=COL[8*c+r]; s.P[led]=255; s.rand_lit(led)
    # 5: Colorful d1dc (unconditional)
    def i5(s):
        s.b03a(); s.s9=0xff; s.base=100; s.recalc=1; s.id=5; s.fade=0; s.s5=0; s.dir=0
        k=0
        for i in range(126):
            ph=ROM[0x14d57+k]; s.ms(A_PH+i,ph)
            s.R[i]=WHEEL[ph]
            s.G[i]=WHEEL[(ph+0x40)%WLEN if ph+0x40>=WLEN else ph+0x40]
            s.B[i]=WHEEL[(ph+0x80)%WLEN if ph+0x80>=WLEN else ph+0x80]
            k+=1
            if k>=6: k=0
        for i in range(126): s.P[i]=255
    # 6: Breath cfc0
    def i6(s):
        if s.id!=2:
            s.b03a(); s.s9=0xff; s.base=240; s.recalc=1; s.id=2; s.fade=0; s.s5=0
        if s.col<8:
            for i in range(126): s.b01c(i,s.col)
        elif s.col==0xff and s.rainbow==0: s.custom_fill()
        else:
            s.s21=0
            for i in range(126): s.b01c(i,0)
    # 7: Spectrum cf68
    def i7(s):
        s.b03a(); s.s9=0xff; s.base=200; s.recalc=1; s.id=3; s.fade=0; s.s5=0
        s.ph=[0x40,0x80,0]
        for i in range(126): s.R[i]=WHEEL[0x40]; s.G[i]=WHEEL[0x80]; s.B[i]=WHEEL[0]
        for i in range(126): s.P[i]=255
    def rainbow_mode(s): return s.col==8 or (s.col==0xff and s.rainbow==1)
    def addw(s,v,add): 
        v+=add
        return v-WLEN if v>=WLEN else v
    # 8: Outward cebe
    def i8(s):
        if s.id!=0x15:
            s.b03a(); s.base=100; s.recalc=1; s.s5=0; s.id=0x15; s.fade=0
            for r in range(9):
                st=ROM[0x14d3f+r]; s.ms(A_CNT+r,st)
                for j in range(12): s.P[RINGS[r][j]]=TRI[st]
        if s.col<8:
            for i in range(126): s.b01c(i,s.col)
        elif s.col==0xff and s.rainbow==0: s.custom_fill()
        else: s.cda2()
    def cda2(s):   # ring rainbow init (id 0x16 = 22)
        s.b03a(); s.base=80; s.recalc=1; s.s5=0; s.id=0x16; s.fade=0; s.dir=0   # cda2 clears S[0x15]
        s.ph=[0x40,0x80,0]
        for r in range(12):  # loop bound is ring count 9 (0x14a7b)
            if r>=9: break
            t=ROM[0x14d4b+r]
            p0=s.addw(t,0x40); p1=s.addw(t,0x80); p2=s.addw(t,0)
            s.ms(A_P0+r,p0); s.ms(A_P1+r,p1); s.ms(A_P2+r,p2)
            for j in range(12):
                led=RINGS[r][j]; s.R[led]=WHEEL[p0]; s.G[led]=WHEEL[p1]; s.B[led]=WHEEL[p2]
        for i in range(126): s.P[i]=255
    # generic rainbow-wave init for (groups, start table, id, base, led lists)
    def wave_rb_init(s,id_,base,ngroups,start,leds_of):
        # d54e/d70c read S17..19 (0x40,0x80,0 after an id change), d3e0/c9c4 use constants
        s.ph=[0x40,0x80,0]
        for g in range(ngroups):
            t=ROM[start+g]
            p0=s.addw(t,0x40); p1=s.addw(t,0x80); p2=s.addw(t,0)
            s.ms(A_P0+g,p0); s.ms(A_P1+g,p1); s.ms(A_P2+g,p2)
            for led in leds_of(g): s.R[led]=WHEEL[p0]; s.G[led]=WHEEL[p1]; s.B[led]=WHEEL[p2]
        for i in range(126): s.P[i]=255
    # 9: Scrolling d618
    def i9(s):
        if s.id!=0x14:
            s.b03a(); s.base=100; s.recalc=1; s.s5=0; s.id=0x14; s.fade=0
            for r in range(6):
                st=ROM[0x14d33+r]; s.ms(A_CNT+r,st)
                for c in range(15): s.P[COL[8*c+r]]=TRI[st]
                if s.col==8:
                    for c in range(15): s.bb06(COL[8*c+r])
        if s.col<8:
            for i in range(126): s.b01c(i,s.col)
        elif s.col==0xff and s.rainbow==0: s.custom_fill()
        else: s.d54e()
    def d54e(s):
        if s.id!=4:
            s.b03a(); s.base=100; s.recalc=1; s.s5=0; s.id=4; s.fade=0; s.ph=[0x40,0x80,0]
        s.wave_rb_init(4,100,6,0x14d39,lambda g:[COL[8*c+g] for c in range(15)])
    # 10: Rolling d7d8
    def i10(s):
        if s.id!=0xa:
            s.b03a(); s.base=80; s.recalc=1; s.s5=0; s.id=0xa; s.fade=0
            for c in range(15):
                st=ROM[0x14ca7+c]; s.ms(A_CNT+c,st)
                for r in range(6): s.P[COL[8*c+r]]=TRI[st]
        if s.col<8:
            for i in range(126): s.b01c(i,s.col)
        elif s.col==0xff and s.rainbow==0: s.custom_fill()
        else: s.d70c()
    def d70c(s):
        if s.id!=0xb:
            s.b03a(); s.base=80; s.recalc=1; s.s5=0; s.id=0xb; s.fade=0; s.ph=[0x40,0x80,0]
        s.wave_rb_init(0xb,80,15,0x14cbb,lambda g:[COL[8*g+r] for r in range(6)])
    # 11: Rotating d4aa
    def i11(s):
        if s.id!=0xc:
            s.b03a(); s.base=80; s.recalc=1; s.s5=0; s.id=0xc; s.fade=0
            for d in range(32):
                st=ROM[0x14ccf+d]; s.ms(A_CNT+d,st)
                for j in range(3): s.P[DIAG[d][j]]=TRI[st]
        if s.col<8:
            for i in range(126): s.b01c(i,s.col)
        elif s.col==0xff and s.rainbow==0: s.custom_fill()
        else: s.d3e0()
    def d3e0(s):
        s.b03a(); s.base=80; s.recalc=1; s.s5=0; s.id=0xd; s.fade=0
        s.wave_rb_init(0xd,80,32,0x14d01,lambda g:DIAG[g])
    # 12: Explode d0c0
    def i12(s):
        if s.id!=8:
            s.b03a(); s.base=150; s.recalc=1; s.s5=0; s.id=8; s.fade=1
            s.mzero(A_MASK,30)
        s.ci_std()
    # 13: Launch d044
    def i13(s):
        if s.id!=0x13:
            s.b03a(); s.base=400; s.recalc=1; s.s5=0; s.id=0x13; s.fade=0; s.s6=0
            s.mzero(A_MASK,30)
        s.ci_std()
    # 14: Ripples d138
    def i14(s):
        if s.id!=0xf:
            s.b03a(); s.base=240; s.recalc=1; s.id=0xf; s.fade=1
            s.mzero(A_MASK,60)
        if s.col<8:
            for i in range(126): s.b01c(i,s.col)
        elif s.col==0xff and s.rainbow==0: s.custom_fill()
        elif s.col==0xff and s.rainbow==1:
            for i in range(126): s.b01c(i,i&7)
    # 15: Flowing cca0
    def i15(s):
        if s.id!=0x11:
            s.b03a(); s.base=200; s.recalc=1; s.id=0x11; s.s6=0; s.s5=0; s.s7=0; s.fade=1; s.dir=0
    # 16: Pulsating ccc8
    def i16(s):
        if s.id!=0xe:
            s.b03a(); s.base=400; s.recalc=1; s.s5=0; s.id=0xe; s.fade=1
            for c in range(15):
                m=ROM[0x14d5d+c]; s.ms(A_E+c,m)
                for r in range(6):
                    if (m>>(r+1))&1: s.P[COL[8*c+r]]=255
            s.s0c=1
        if s.col<8:
            for i in range(126): s.b01c(i,s.col)
        elif s.col==0xff and s.rainbow==0: s.custom_fill()
        else:
            for c in range(15):
                m=s.m(A_E+c)
                for r in range(6):
                    if (m>>(r+1))&1:
                        s.P[COL[8*c+r]]=255
                        if s.col==8: s.bb06(COL[8*c+r])
    # 17: Tilt cbea
    def i17(s):
        if s.id!=0x18:
            s.b03a(); s.base=600; s.recalc=1; s.s5=0; s.id=0x18; s.fade=1; s.dir=0
        s.ci_std()
        for c in range(15):
            m=ROM[0x14d8b+c]; s.ms(A_MASK+c,m)
            for r in range(6):
                if m>>r&1:
                    led=COL[8*c+r]; s.P[led]=255; s.rand_lit(led)
    # 18: Shuttle ca90
    def i18(s):
        if s.id!=0x17:
            s.b03a(); s.base=350; s.recalc=1; s.id=0x17; s.s6=0; s.s5=0; s.s7=0; s.fade=1
        if s.col<8:
            for i in range(126): s.b01c(i,s.col)
        elif s.col==0xff and s.rainbow==0: s.custom_fill()
        else: s.c9c4()
    def c9c4(s):
        s.b03a(); s.base=80; s.recalc=1; s.s5=0; s.id=0x1a; s.fade=0
        s.ph=[0x40,0x80,0]
        for c in range(15):
            t=ROM[0x14cbb+c]
            p0=s.addw(t,0x40); p1=s.addw(t,0x80); p2=s.addw(t,0)
            s.ms(A_P0+c,p0); s.ms(A_Q0+c,p0)
            s.ms(A_P1+c,p1); s.ms(A_Q1+c,p1)
            s.ms(A_P2+c,p2); s.ms(A_Q2+c,p2)
            for r in range(6):
                led=COL[8*c+r]; s.R[led]=WHEEL[p0]; s.G[led]=WHEEL[p1]; s.B[led]=WHEEL[p2]
        for i in range(126): s.P[i]=255
    # 19: Off c956
    def i19(s):
        if s.id!=0x1c:
            s.b03a(); s.base=400; s.recalc=1; s.s5=0; s.id=0x1c; s.fade=0; s.s6=0
    # 20: per-key cb14 (col == 0xFF path)
    def i20(s):
        if s.id!=0x12:
            s.id=0x12; s.frame=1; s.b03a(); s.fade=0
        s.perkey_render()
        s.frame=1
    def perkey_render(s):
        for i in range(144):
            led=SLOT2LED[i]
            if i in s.perkey:
                r,g,b=s.perkey[i]; s.R[led]=r; s.G[led]=g; s.B[led]=b; s.P[led]=255
            else: s.P[led]=0

# ===================== frame functions =====================
class FW(FW):
    def run_effect(s):
        f={1:s.f1,2:s.f2,3:s.f3,4:s.f4,5:s.f5,6:s.f6,7:s.f7,8:s.f8,9:s.f9,10:s.f10,11:s.f11,12:s.f12,13:s.f13,14:s.f14,15:s.f15,
           16:s.f16,17:s.f17,18:s.f18,19:s.f19,20:s.f20,21:s.f21,22:s.f22,23:s.f23,24:s.f24,26:s.f26,28:s.f28}.get(s.id)
        if f: f()
    def f28(s): s.b03a()
    # id1 Static c85a
    def f1(s):
        if s.s6<9:
            for j in range(12):
                led=RINGS[s.s6][j]
                if s.col<8: s.b01c(led,s.col)
                else: s.R[led],s.G[led],s.B[led]=GRAD[s.s6]
                s.P[led]=255
            s.s6+=1
        if s.col==0xff:
            s.s6=0
            for r in range(9):
                for j in range(12):
                    led=RINGS[r][j]
                    if s.rainbow: s.R[led],s.G[led],s.B[led]=GRAD[r]
                    else: s.R[led],s.G[led],s.B[led]=s.rgb
                    s.P[led]=255
            s.s6=9
    # id2 Breath c776
    def f2(s):
        s.s9=DECAY[s.s5]; s.s5=(s.s5+1)&0xff
        if s.s5>=DEC_B:
            s.s5=0
            if s.col==8 or (s.col==0xff and s.rainbow==1):
                s.s21=(s.s21+1)&0xff
                if s.s21>=8: s.s21=0
                for i in range(126): s.b01c(i,s.s21)
        for i in range(126): s.P[i]=s.s9
    # id3 Spectrum c1c0
    def f3(s):
        for k in range(3):
            s.ph[k]+=1
            if s.ph[k]>=WLEN: s.ph[k]=0
        for i in range(126): s.R[i]=WHEEL[s.ph[0]]; s.G[i]=WHEEL[s.ph[1]]; s.B[i]=WHEEL[s.ph[2]]
    # id5 Colorful be48
    def f5(s):
        for i in range(126):
            if s.dir:
                p=s.m(A_PH+i)+1
                if p>=WLEN: p-=WLEN
                s.ms(A_PH+i,p)
            else:
                p=s.m(A_PH+i)
                p = WLEN-1 if p==0 else p-1
                s.ms(A_PH+i,p)
            s.R[i]=WHEEL[p]; s.G[i]=WHEEL[s.addw(p,0x40)]; s.B[i]=WHEEL[s.addw(p,0x80)]
    # id6 Glittering c3fa
    def f6(s):
        for i in range(126):
            if s.P[i]!=0: s.P[i]-=1
            else:
                s.P[i]=255
                if s.col==8 or (s.col==0xff and s.rainbow==1): s.bb06(i)
    # id7 Single on c522
    def f7(s):
        for i in range(126):
            c=s.m(A_CT+i)
            if c==DEC_A-1 or c==0: continue
            c-=1; s.ms(A_CT+i,c); s.P[i]=DECAY[c]
    # id9 Single off bc8c
    def f9(s):
        for i in range(126):
            c=s.m(A_CT+i)
            if c==DEC_A-1 or c==0: continue
            c=(c+1)&0xff; s.ms(A_CT+i,c); s.P[i]=DECAY[c]
    # generic wave helpers
    def ctr_step(s,idx,limit=TRILEN):
        c=s.m(A_CNT+idx)
        if s.dir:
            c=(c+1)&0xff
            if c>=limit: c=0
        else:
            c = limit-1 if c==0 else c-1
        s.ms(A_CNT+idx,c); return c
    def rb_step(s,g,limit=WLEN):
        for a,qa in ((A_P0,None),(A_P1,None),(A_P2,None)):
            v=s.m(a+g)
            if s.dir:
                v=(v+1)&0xff
                if v>=limit: v=0
            else:
                v = limit-1 if v==0 else v-1
            s.ms(a+g,v)
    def rb_colour(s,g,leds):
        p0,p1,p2=s.m(A_P0+g),s.m(A_P1+g),s.m(A_P2+g)
        for led in leds: s.R[led]=WHEEL[p0]; s.G[led]=WHEEL[p1]; s.B[led]=WHEEL[p2]
    # id21 Outward bdda
    def f21(s):
        for r in range(9):
            c=s.ctr_step(r)
            for j in range(12): s.P[RINGS[r][j]]=TRI[c]
    # id22 Outward rainbow bd04
    def f22(s):
        for r in range(9):
            s.rb_step(r); s.rb_colour(r,RINGS[r])
    # id20 Scrolling c328  (rows)
    def f20(s):
        for r in range(6):
            c=s.ctr_step(r)
            for col in range(15):
                led=COL[8*col+r]; s.P[led]=TRI[c]
                if s.col==8: s.bb06(led)
    # id4 Scrolling rainbow befc
    def f4(s):
        for r in range(6):
            s.rb_step(r); s.rb_colour(r,[COL[8*c+r] for c in range(15)])
    # id10 Rolling c716 (columns)
    def f10(s):
        for c in range(15):
            v=s.ctr_step(c)
            for r in range(6): s.P[COL[8*c+r]]=TRI[v]
    # id11 Rolling rainbow c0a8
    def f11(s):
        for c in range(15):
            s.rb_step(c); s.rb_colour(c,[COL[8*c+r] for r in range(6)])
    # id12 Rotating c394 (diagonals)
    def f12(s):
        for d in range(32):
            v=s.ctr_step(d)
            for j in range(3): s.P[DIAG[d][j]]=TRI[v]
    # id13 Rotating rainbow bfcc
    def f13(s):
        for d in range(32):
            s.rb_step(d); s.rb_colour(d,DIAG[d])
    # ----- masks
    def draw_masks(s,arrays,clear=False):
        for c in range(15):
            m=0
            for a in arrays: m|=s.m(a+c)
            for r in range(6):
                if m&1:
                    led=COL[8*c+r]; s.P[led]=255; s.rand_lit(led)
                m>>=1
    # id16 Falling c43c
    def f16(s):
        s.s5=(s.s5+1)&0xff
        for c in range(15):
            m=s.m(A_MASK+c)
            m=(m&0x7f)<<1
            if m>>7: m=1
            s.ms(A_MASK+c,m)
            mm=m
            for r in range(6):
                if mm&1:
                    led=COL[8*c+r]; s.P[led]=255; s.rand_lit(led)
                mm>>=1
    # id8 Explode c2a6 / id19 Launch c21e
    def shift_ab(s):
        A=A_MASK; B=A_MASK+15
        for r0 in range(1,15):
            s.ms(A+r0-1,s.m(A+r0))
            j=15-r0
            s.ms(B+j,s.m(B+j-1))
        s.ms(A+14,0); s.ms(B,0)
    def f8(s):
        s.shift_ab(); s.draw_masks([A_MASK,A_MASK+15])
    def f19(s):
        s.b03a(); s.shift_ab(); s.draw_masks([A_MASK,A_MASK+15])
    # id15 Ripples c59a
    def f15(s):
        A=A_MASK; B=A+15; C=A+30; D=A+45
        s.ms(A,s.m(A)>>1); s.ms(D,(s.m(D)<<1))
        for r0 in range(1,15):
            a=s.m(A+r0); s.ms(A+r0-1,s.m(A+r0-1)|a); s.ms(A+r0,a>>1)
            d=s.m(D+r0); s.ms(D+r0-1,s.m(D+r0-1)|d); s.ms(D+r0,d<<1)
        s.ms(B+14,s.m(B+14)>>1); s.ms(C+14,s.m(C+14)<<1)
        for r0 in range(13,-1,-1):
            b=s.m(B+r0); s.ms(B+r0+1,s.m(B+r0+1)|b); s.ms(B+r0,b>>1)
            c=s.m(C+r0); s.ms(C+r0+1,s.m(C+r0+1)|c); s.ms(C+r0,c<<1)
        s.draw_masks([A,B,C,D])
    # id17 Flowing c7dc
    def f17(s):
        if s.dir:
            s.s5 = NLED-1 if s.s5==0 else s.s5-1
        else:
            s.s5=(s.s5+1)&0xff
            if s.s5==NLED: s.s5=0
        led=LEDLIST[s.s5]; s.P[led]=255
        if s.col<8:
            for i in range(126): s.b01c(i,s.col)
        elif s.col==0xff and s.rainbow==0: s.R[led],s.G[led],s.B[led]=s.rgb
        else: s.bb06(led)
    # id14 Pulsating c678
    def f14(s):
        E=A_E
        for i in range(9): s.ms(E+i,s.m(E+i+1))
        for r0 in range(13,8,-1): s.ms(E+r0+1,s.m(E+r0))
        if s.s0c!=1:
            v=s.m(E+9)>>1; s.ms(E+9,v)
            if v&1: s.s0c=1
        else:
            v=(s.m(E+9)&0x7f)<<1; s.ms(E+9,v)
            if v>>7: s.s0c=0
        for c in range(15):
            m=s.m(E+c)>>1
            for r in range(6):
                if m&1:
                    led=COL[8*c+r]; s.P[led]=255; s.rand_lit(led)
                m>>=1
    # id24 Tilt bb5e
    def f24(s):
        s.s5=(s.s5+1)&0xff
        for c in range(15):
            m=s.m(A_MASK+c)
            if s.dir:
                m=(m&0x7f)<<1
                if m>>7: m=1
            else:
                m>>=1
                if m==0: m=0x20
            s.ms(A_MASK+c,m)
            mm=m
            for r in range(6):
                if mm&1:
                    led=COL[8*c+r]; s.P[led]=255; s.rand_lit(led)
                mm>>=1
    # id23 Shuttle bbe4
    def f23(s):
        if s.dir:
            s.s5 = 14 if s.s5==0 else s.s5-1
        else:
            s.s5+=1
            if s.s5==15: s.s5=0
        n=s.s5
        la=[COL[8*n+0],COL[8*n+2],COL[8*n+4]]; lb=[COL[8*(14-n)+1],COL[8*(14-n)+3],COL[8*(14-n)+5]]
        for l in la+lb: s.P[l]=255
        if s.col==8:
            for l in la+lb: s.bb06(l)
    # id26 Shuttle rainbow b798
    def f26(s):
        for c in range(15):
            for a in (A_P0,A_P1,A_P2):
                v=(s.m(a+c)+1)&0xff
                if v>=WLEN: v=0
                s.ms(a+c,v)
            for a in (A_Q0,A_Q1,A_Q2):
                v=s.m(a+c)
                v = WLEN-1 if v==0 else v-1
                s.ms(a+c,v)
            for r in range(6):
                led=COL[8*c+r]
                useQ=(r&1)==1 if s.dir else (r&1)==0
                a=(A_Q0,A_Q1,A_Q2) if useQ else (A_P0,A_P1,A_P2)
                s.R[led]=WHEEL[s.m(a[0]+c)]; s.G[led]=WHEEL[s.m(a[1]+c)]; s.B[led]=WHEEL[s.m(a[2]+c)]
    # id18 per-key c4a4
    def f18(s): s.perkey_render()
    # ---- key reaction 0x33D0 (kidx = matrix key index, down = pressed)
    def key(s,kidx,down):
        col,row=KEYCR[kidx]
        i=s.id
        led=COL[8*col+row]
        if i==7:
            if down:
                s.ms(A_CT+led,DEC_A-1); s.rand_lit(led)
            else: s.ms(A_CT+led,DEC_A-2)
            s.P[led]=DECAY[s.m(A_CT+led)]
        elif i==9:
            if down: s.ms(A_CT+led,0)
            else:
                s.ms(A_CT+led,1); s.rand_lit(led)
            s.P[led]=DECAY[s.m(A_CT+led)]
        elif i==8 and down:
            mk=ROWBIT[row]
            A=A_MASK; B=A+15
            s.ms(A+col,s.m(A+col)|mk); s.ms(B+col,s.m(B+col)|mk)
            for r0 in range(1,15):
                s.ms(A+r0-1,s.m(A+r0-1)|s.m(A+r0))
                j=15-r0
                s.ms(B+j,s.m(B+j)|s.m(B+j-1))
            s.draw_masks([A,B])
        elif i==0xf and down:
            mk=ROWBIT[row]
            for k in range(4): s.ms(A_MASK+15*k+col,mk)
            s.draw_masks([A_MASK+15*k for k in range(4)])
        elif i==0x13 and down:
            s.ms(A_MASK+col,0x3f); s.ms(A_MASK+15+col,0x3f)
            s.draw_masks([A_MASK,A_MASK+15])
```

## 9. `docs/led_vectors.json`

Top-level object: `meta` (text descriptions of every field, firmware sha256), `tables`, `frame_periods`, `vectors` (74 entries, about 3 MB).

* `tables`: every ROM table used by the model (names carry the ROM address), including `led_list_0x149BC`, `column_table_0x14B6D`, `rings`, `diagonals`, `matrix_index_to_col_row_0x14A7D`,
  `led_to_matrix_index`, `slot_to_led_0x15120`, `led_to_perkey_slot`, hue wheel, triangle, decay, palette, random colour table, start tables for every mode.
* `frame_periods`: per mode, `base_ticks` (and `_rainbow_variant`), `frame_ticks_by_speed_index[8]`, `frame_ms_by_speed_index[8]` (tick = 0.5 ms), `fade_on`.
* `vectors[i]`:
  * `name`, `mode` (0..20), `mode_name`, `params` = `{rgb:[r,g,b], rainbow:0|1, brightness:0..5, speed:0..7, direction:0..3}` (state bytes 1..3, 8, 9, 10, 11; app colour index 0xFF), optional `params.colour_index` (firmware colour index 0..8 instead of 0xFF, vectors named "colour-index").
  * `script`: ops executed *before* stepping the given tick: `{tick, op:"key", led, kidx, down}` and `{tick, op:"apply", mode, params}` (transition vectors T1..T5); the initial apply is `params` at tick 0 before the first step.
    Per-key vectors also carry `perkey` = `{slot: [r,g,b]}` (per-key page content; all other slots empty).
  * `tick0_pwm`: output after tick 0. `post_frame`: list of `{tick, pwm}`, output right after each frame tick (the first frame is at tick `period-1`). `pre_frame`: output on the tick before a frame, only when it differs
    from the previous post_frame (shows the fade). `pwm` = hex string of 83*3 bytes (R,G,B per LED, LEDs in `led_list_0x149BC` order, all values 0..253) or `"same"` = identical to the previous entry in the same list.
  * `ticks_run`, `rng_calls`, `rng_first_calls` (`[led, table_index]` pairs for the first calls of the RandomColour stub).
* Test recipe for the Rust port: create the model, apply `params`, then for tick t = 0.. execute the script ops of tick t, step one tick, and when t equals a `tick0`/`post_frame`/`pre_frame` entry compare all 83 LEDs.
  Use the same RandomColour stub (k-th call, counted from the apply, selects table entry `(k*37+11) % 107`) for vectors with `rng_calls > 0`; all others need no RNG.
  The first call order inside one frame is the loop order of the code (section 8), so the port must call the RNG in the same order as the Python (row/column loops exactly as written).
* Vector inventory: modes 0..19 with three parameter sets each (custom colour no rainbow dir 0 speed 3 brightness 5; rainbow dir byte 1 speed 5 brightness 3; custom dir byte 3 speed 1 brightness 1), 100/64/64 frames
  (130 for Breath, 16 for Static, 8 for Off), the reactive modes 1, 2, 12, 13, 14 with four key presses (LEDs 45, 0, 119, 69; down and up); palette examples (colour index 7, 8, 3, 5); two per-key vectors; five transition vectors.

## 10. What is not covered (and why)

1. **RandomColour values.** The real routine seeds its generator from the live SysTick value, so which of the 107 table colours is drawn is not reproducible. Geometry, intensities and timing are exact; colour choice is "random table entry" (use any RNG over `random_colour_table_0x14FE1`).
2. **Board overrides in compose** (`0xB1FE`..`0xB364`, FIRMWARE_MAP 9.2): Bluetooth/2.4G slot blink on LEDs 0x2B..0x2E, Caps Lock LED 0x3F white, Win-lock LED 0x6A white, Fn latch LED 0x73, the "limit reached" white flash, the all-black cases (USB suspended, `[0xB8]`),
   the live window `[0xB2]` and `[S+0x1F]` (per-key editor active: all LEDs black). These depend on keyboard/host state, not on the mode, and are not in the model or the vectors; an on-screen preview should leave them out or draw them separately.
3. **Real main-loop pass rate.** The model steps exactly one engine pass per 0.5 ms tick. On the board the engine runs once per main-loop pass; frames are flag-based (never lost, may be delayed by up to one pass), and the fade flag is serviced once per pass,
   so if a pass takes longer than 1.5 ms (USB/screen work) the fade runs slightly slower than modelled. Pass duration was not measured (cannot be emulated without the peripherals).
4. **Hardware PWM to light.** The 16-bit arrays hold compare values with a maximum of 253 (= 255*255*255 >> 16). How the SN32F290 PWM/scan and the LEDs turn this into brightness (gamma, current limit) is not decoded; treating `pwm/253` as linear brightness is an assumption.
5. **Other animations** that share the engine: boot reveal (id 0, `0xDA5E`), the sweep `0xB768` (id 27), `0xBA28` (id 25), factory-reset blink (id 29), indicator test (id 30) and the on-keyboard handlers (Fn+PgDn colour index change `0xD998` default colour table `0x14956` = per mode colour/colmax, Fn speed/brightness steps,
   Fn+PgUp mode cycle). The colour-index 0..8 paths of every mode are modelled and verified (vectors use colmax 8), but the default-colour reload rule is described, not exercised.
6. **Per-key colour index 0..9 maps** (ROM `0x8180`..) of the dormant on-keyboard editor: not modelled.
7. **Initial conditions.** All runs start from zeroed RAM with effect id 0 (like a fresh boot after the first mode switch); a keyboard that already ran another mode starts with that mode's stale arrays. The init rules in section 8 reproduce this (the random-sequence tests switch between modes continuously and still match), but the boot sequence itself (flash-stored mode, boot reveal) was not run.

## 11. Corrections and additions to FIRMWARE_MAP.md

* Section 10 Colorful: the direction flag is cleared at every init, so the hue always decreases; start phase of LED `i` is `ROM[0x14D57 + i%6]` (the "which entry belongs to which LED" open point).
* Section 10 Ripples: exact rule in section 6 (four masks, an expanding diamond); "second pair U" is resolved (C and D shift towards higher rows).
* Section 10 Pulsating: exact rule in section 8 (bouncing column 9 feeding both sides); visible rows are mask bits 1..6.
* Section 10 Tilt: all 15 columns run the same single-bit row shifter (1,2,4,8,16,32 pattern from the ROM), `dir=1` moves toward row 5 with one blank step, `dir=0` toward row 0 with no blank; the diagonal look is the staggered start. Not a left/right sweep.
* Section 10 Shuttle: rows 0,2,4 of column n and rows 1,3,5 of column 14-n, exactly; rainbow variant described in section 8.
* Section 10 Launch/Explode edge handling: shift `A[k-1] = A[k]`, `B[j] = B[j-1]`, `A[14] = 0`, `B[0] = 0`; Explode's press lights columns col-1..col+1 at once, Launch's press lights the pressed column (in addition to the bars already in flight).
* Section 9.4 `0x3B8E`: it also sets the recalc flag (`[0x20000148] = 1`) and restarts the frame countdown on every state packet; the direction flag is stored before the init and some inits clear it (quirks 1-3).
* Section 9.3 frame times: periods are truncated to whole ticks (base 300, speed 0: 95.5 ms, not 95.6).
* Section 20.1 / 1: the slot-to-LED table is at `0x15120` (not `0x1511C`), 144 entries.
* The key-reaction argument `[0x20000045]` is the matrix scan index (`8*scan_col + scan_row`, table `0x14A7D` has 120 entries, 8 per column), not a key-list index.

## 12. Notes for the Rust port

* One state struct (126 planes, 126 x RGB, a 1 KiB scratch array addressed like the firmware RAM, a handful of fields). `tick()` does: fade divider, frame countdown, fade step, effect function, period recompute, compose.
  Drive it with `ticks = elapsed_ms * 2` per UI frame (about 33 ticks at 60 Hz); each tick is a few hundred byte operations, so cost is negligible.
* Keep the init rules literally (conditional resets, quirks): the preview then also reproduces what the real board does when the user changes only the colour or speed of a running mode.
* Key reactions: map the pressed LED (or app slot via `led_to_perkey_slot`) to `(col,row)` with the column table, and call `key(col,row,down)`. Only modes 1, 2, 12, 13, 14 react. Real key events arrive at arbitrary times between frames, exactly like the vector script (the planes change immediately, the next frame function continues from them).
* RandomColour: draw from the 107-entry table with any RNG; do not call the RNG elsewhere. Use the stub in tests only.
* Speed: state byte 10 is the index into the speed table (use 1..5 from the app); brightness byte 0..5 gives the level table. Mode 19 (Off) is the app's black Static (brightness 0), mode 20 is the per-key page.
* App colours: always colour index 0xFF; "custom colour" = RGB state, "rainbow" = rainbow flag. Spectrum (7) and Colorful (5) ignore both. Colour indices 0..8 exist only for the on-keyboard colour key.
