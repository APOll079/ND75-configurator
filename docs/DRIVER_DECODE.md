# Windows driver: what is decoded

Source: `ND75_ISO_Driver-1.0.0.0.exe`, unpacked. `DeviceDriver.exe` (built
2025-05-29) and `mui.dll`. Static reading and emulation of single functions;
the driver was never run and nothing was sent. H = read from code or
reproduced in the emulator, M = inferred. Addresses are driver addresses.

## Coverage, measured

Function bytes found in `DeviceDriver.exe`: 1,324,016. About 985,000 of them
are libraries: SQLite, zlib with unzip, an XML parser and the C++ runtime.
Chilkey's own part is about 340,000 bytes.

"Read" means the behaviour below comes from the code. "Role" means the purpose
is known from its strings, calls and database queries, not line by line.

| Start | Functions | Bytes | Part | State |
|---|---|---|---|---|
| `0x4011B0` | 153 | 39,991 | Settings database, about one function per query | Role; all queries read |
| `0x40B590` | 77 | 14,765 | Paths, registry, config, language | Role |
| `0x40F000` | 25 | 15,914 | Close and custom-key dialogs | Role |
| `0x4130F0` | 28 | 9,907 | Device lookup, settings page | Packets read |
| `0x415A90` | 16 | 5,451 | Main dialog start and stop | Role |
| `0x4170D0` | 25 | 19,558 | Keymap tab, key encoder, PC actions | Encoder, actions, export read |
| `0x41BE50` | 13 | 18,184 | Layout loader, device list, link state | Layout grid read |
| `0x4205B0` | 51 | 28,772 | Screen tab | Uploads read |
| `0x4277D0` | 32 | 11,212 | Live lighting tab | Frames and speed read |
| `0x42A4A0` | 21 | 8,103 | Lighting tab | Packets read |
| `0x42C4A0` | 33 | 16,909 | Macro tab | File format read, rest role |
| `0x4307B0` | 15 | 8,095 | Window messages, tray, global keys | Role |
| `0x4328C0` | 15 | 6,370 | Music tab and frame writers | Read |
| `0x434230` | 18 | 6,254 | Worker queue, sync, input reports, updates | Read |
| `0x435B10` | 22 | 79,727 | Builds the windows, sets texts, places controls | Role |
| `0x43FAA0` | (above) | | Re-applies every text after a language change | Role |
| `0x449370` | 28 | 12,247 | Per-key colour tab | Packets read |
| `0x44C420` | 46 | 8,341 | Small dialogs, send text | Role |
| `0x44E680` | 39 | 13,179 | HID transport | Read |
| `0x45A2A0` | 6 | 1,221 | Threads, download | Read |
| `0x45A870` | 52 | 13,723 | Music engine, screen capture | Read |

`mui.dll` (518,483 function bytes) is a general window toolkit. Its keyboard
part is `CustomLightMode` (18,042 bytes): the effects are read and reproduced,
see below.

No opcode was found that the docs did not already have.

## Worker queue (H)

`0x434230` runs on a thread every 30 ms. It takes one job from a queue; with
no job it sends one live frame, depending on the open tab. Tab 3 (Lighting)
reads the lit colours back (`04 F5`), tab 6 sends Live lighting, tab 7 Music.

| Job | Does |
|---|---|
| 1 | First start |
| 2, 3, 4 | Device list or link changed |
| 5 | Reload the pages from the database |
| 6 | Write all keys of both layers |
| 7 | Write the layer being edited (USB) or the one changed key (2.4G) |
| 8 | Write macros |
| 9 | Write lighting |
| 10 | Write the side light mode (see below) |
| 11 | Write per-key colours |
| 12 | Write settings |
| 13 | Radio reset `0x1F` (never to be sent by our tools) |
| 14 | Write everything; on 2.4G it starts with reset `0x0F` |
| 15 | Export a GIF |
| 16 | Upload to the screen |
| 17 | Import a GIF |
| 19 | Set the clock |
| 20, 21 | Start a downloaded driver or firmware update |

Side light: page `04 13` (USB) or `05` (2.4G) with only the mode number, 31 to
40: Flowing Light, Red, Yellow, Green, Ice Blue, Blue, Pink, White, Neon, Off.
The ND75 layout file has `sidelight=0`, so the driver hides it for this board.

## Transport (H)

* USB pages: each 64-byte packet is tried again up to 10 times when Windows
  reports a failed write, then the page is given up. The content of the reply
  is not checked.
* USB live frames: `FF` in the reply sends the start packet once more. A frame
  that takes over 100 ms is dropped.
* Lit-colour read-back: 9 packets for the RGB model, given up when one takes
  over 360 ms.
* 2.4G: a frame is sent, then the driver waits up to 20 times 10 ms for a
  reply that repeats the first three bytes. A missing reply is not reported.
* 2.4G per-key colours: 21 frames of 28 bytes (the last has 16), 2 ms apart.
* 2.4G screen upload: `7F`, then numbered 28-byte frames 2 ms apart, one try
  each.

## Reports from the keyboard (H)

`0x435160` polls the input endpoint at most every 200 ms.

| Report | Driver's reaction |
|---|---|
| `05 A6 FF 01` | Marks the 2.4G link as up |
| `05 A6 FE 02` | Marks the 2.4G link as down |
| other `05 .. id` | Looks `id` up in the database and runs the PC action |

PC actions are stored on the key as `05 02 id`:

| Type | Action |
|---|---|
| 8 | Open a program or file |
| 9 | Open a website (adds the prefix when it is missing) |
| 10 | Send text |
| 11 | Select another driver profile |

Type 11 corrects round 7b, which said there is no profile key. It is done by
the PC: the keyboard only sends the id.

## Speed and effects (H)

* The speed slider is 0..15, default 15. An effect moves one step every
  `max(1, 15 - speed)` ticks of 16 ms, so 14 and 15 are the same speed.
* Starlight and Fluttering are not random. The library calls `srand(0xE8)`
  before every `rand()`, so the value is always 796. The colour is
  `palette[fold((796 + n) & 0x7F)]`, `n` counting 1..100 across both effects.
* The app's ports of Starlight, Fluttering, Dynamic Breathing, Colorful
  Fountain, Rainbow Wave, Following Currents and Peak Revolving equal the
  library for 500 updates on all 81 keys
  (`decoded_effects_equal_the_driver_library`).

## Music engine (H)

`0x45D630`, a thread that repeats every 15 ms.

1. WASAPI capture. Every four float samples are averaged, doubled, multiplied
   by the gain (270 at start, then the Amplitude slider) and pushed twice into
   a 512-sample buffer.
2. A 256-value Hann window on the first half of the buffer (Hamming and
   Blackman exist, unused), a 512-point real FFT, then each bin `i` times
   `0.04 + i / 512`, which lifts the treble.
3. Per bin: `m = sqrt(re^2 + im^2)`, `level = 0.5 * log10(1.1 m) + 0.9 m`,
   limited to 0..1. The first 64 bins fill 256 columns, four each.
4. Rise is immediate. Fall is a factor 0.8 per round.
5. A moving average over 17 columns.

The result is drawn on a 256 x 64 canvas. A pixel is lit when
`level > (64 - row) / 64`. Keys read one pixel each: row
`10 r + 7` for key row r = 0..5, column `15 c` for key column c = 0..16. So
the bottom row needs a level above 0.11 and the top row above 0.89.

Colours by stored number:

| Number | Name | Colour |
|---|---|---|
| 0 | Off | black |
| 1 | Green/Yellow/Red | green at the top, red at the bottom |
| 2 | Rainbow | purple, blue, cyan, green, yellow, red from the top |
| 3 | Reverse Rainbow | the other way round |
| 4 | Gradient | a rainbow around the centre of the canvas, slowly turning |
| 5 | Spectrum Cycle | one colour, all hues in turn |
| 6 to 13 | White, Red, Orange, Yellow, Blue, Green, Cyan, Purple | `FFFFFF FF0000 FF4000 FFFF00 0000FF 00FF00 00FFFF 4000FF` |
| 14 to 20 | not in the menu | three flag-like stripes, moving sine and hue patterns |
| 100 | Ambilight | the screen |

Checked by running the palette code (`tools/fw/driver_music_palettes.py`); 4, 5
and 14 to 20 are read only, except the stripes.

The app's Orange and Purple now use these values. The app's own music
analysis differs on purpose (automatic gain) and its Green Yellow Red has red
at the top.

On 2.4G only the height of 15 columns and two colour numbers are sent
(`0B 1C`), not the picture.

## Ambilight (H)

The desktop is shrunk to 480 x 270, drawn again at 18 x 6, and passed through
a GDI+ saturation matrix that is set to 1.0, so the colours stay as they are.
A key takes the cell with its own row and column.

## Files the driver exports and imports (H)

XML; all values are attributes.

| File | Elements |
|---|---|
| Keymap | `profile` / `profileinfo` (`name`), `keyitems` / `item`: `fn_layer key_code layout_value layout_desc macro_type macro_value macro_value2 macro_value3 macro_desc` |
| Macro | `macro` / `macroinfo` (`name times type delaytime`), `macroitems` / `item`: `desc type value delay_time` |
| Live lighting | `customlight` / `lightinfo` (`name speed`), `keyinfo` / `item`: `keycode lightmode rgbvalue type` |
| Per-key colours | `userlight` / `lightinfo` (`name`), `keyinfo` / `item`: `key_code key_rgb` |

## Database

SQLite: `t_config_data`, `t_profile_data`, `t_key_macro_data`,
`t_key_otherdata`, `t_macro_data`, `t_macrorecord`, `t_light_data`,
`t_userlight_data`, `t_userlightrgb_data`, `t_customlight_data`,
`t_customrgb_data`, `t_ledlayer_data`, `t_ledframe_data`,
`t_musiclayer_data`. `t_profile_data` has an `app` column, but no query
selects by it: switching profile by program is not implemented (M).

## Not decoded

* The window code line by line (about 80,000 bytes). It holds no packets.
* Whether the real-time page looks exactly like the library on the keyboard:
  needs a USB capture of the driver running.
* The updater's bootloader part is left alone on purpose.
