# ND75 firmware emulator harness (offline)

`emu.py` runs the Chilkey ND75 V1.03 firmware (Sonix SN32F290, Cortex-M0) in
[Unicorn](https://www.unicorn-engine.org/) and captures what it draws on the
ST7789 LCD. It never touches USB or hardware and never runs any `.exe`. The
firmware image is **not** in the repo: pass its path (262144 bytes).

    pip install unicorn            # only dependency (Pillow is NOT needed; PNGs are written by hand)
    python3 -I emu.py /path/to/fw103.bin --out out/ --test-frame
    python3 -I emu.py FW.bin --out out/ --upload payload.bin   # raw payload: header+frames
    python3 -I emu.py FW.bin --extflash dump.bin               # preload the 8 MB external flash

Outputs: `boot.png` (LCD after boot, 3x scale), `upload_*.png` (during upload:
the firmware's own "LOADING nn%" screen), `after_upload.png`, and a framebuffer
SHA-1 per image. To compare a patched image with stock, run both with the same
arguments and compare the PNGs / SHA-1s. `Emu` is importable for scripting
(`Emu.upload_image`, `Emu.run_slices`, `Emu.lcd.save_png`, `Emu.xf.mem`).

## What is modelled
- Flash 256 KB at 0, SRAM at 0x20000000 (16 KB mapped; **real size unverified**,
  initial SP is 0x20002D98 so at least 11.5 KB). Boot starts at the reset vector.
- Peripheral space is MMIO callbacks with a plain register file (writes read
  back), plus special cases: GPIO `DATA`/`BSET`(+0x24)/`BCLR`(+0x28) latches
  (BSET/BCLR read as 0), SYS0 clock-ready/CLKSEL status (0x40060008/C), timer
  `CRST` self-clear, SysTick COUNTFLAG always set.
- SysTick: after every slice of 20,000 instructions the SysTick handler
  (vector 0x6F68) is called as a function (context incl. xPSR saved/restored).
  No other interrupt is delivered.
- ST7789 on SPI1 (0x4001C000, DR at +0x1C): CS = P1.8 (0x40046000 bit 8), DC =
  bit 14 of 0x4004A000. CASET/RASET/RAMWR windows and RGB565 pixels go into a
  135x240 framebuffer; the firmware's panel offset (52,40) is subtracted. MADCTL
  rotation, colour inversion, gamma etc. are ignored.
- External flash on SPI0 (0x40058000), CS = P0.13: 8 MB array, commands 03 read,
  02 page program (AND semantics, 256-byte wrap), 20/52/D8 erase, 05 status
  (never busy), 9F id (invented), WREN not enforced. Initial content is 0xFF.
- 0x72 upload injection (`Emu.upload_image`): runs the dispatcher block at 0x4280
  (state 5, ext addr 0x740000, chunk count) the way handler 0x3FD6 reaches it,
  then for every 4096-byte chunk writes the RAM buffer 0x20000298 and sets
  flag 0x20000030, as the USB ISR (0xB48..0xB9A) does after 64 packets, and runs
  the real main loop until handler 0x3A34 returns. The real firmware erases and
  programs the external flash (0x6ED0), draws its progress screen, then shows
  the frame at 0x740100. Verified: ext flash at 0x740000 equals the payload.

## What is stubbed / HLE
- **Blit 0x7BB0 is high-level emulated**, not run: the real one streams SPI0 to
  SPI1 by DMA with interrupts (vectors 22/24 at 0x13A45/0x13ACD), which is not
  modelled. The hook programs the window (offset from 0x200001AA) and sends
  w*h*2 bytes from the ext-flash model. It ignores the busy flag at 0x20000258.
- Two leaf busy-wait delay loops (0x7F78, 0x7F4C) return immediately.
- USB is absent: no endpoint registers, no real report path; we inject RAM state.
  The 0x72 begin step starts at 0x4280, so the header parsing before it
  (0x3FD6 and the 04-report ISR) is skipped.
- Watchdog, ADC, matrix scan, RF module, RGB drivers, I2C etc. are inert registers.

## Known gaps / honesty
- The stock boot screen is **blank white**: the boot/idle frames (0x290100,
  0x29FE20...) live in the keyboard's external flash, which we do not have. The
  bytes in the frame header (first 0x100 bytes) are unknown; the test frame
  uses zeros there and the firmware still displays it. Use `--extflash` with a
  real dump to see real frames (no dump exists from this project).
- Only about 150 slices (~3M instructions) of the main loop were exercised;
  USB-driven paths, key events, the 0xF0AA event dispatcher and clock/animation
  screens were not driven. No hang detection beyond the instruction budget.
- Slice-boundary SysTick delivery is not cycle exact; code that depends on
  tick timing (e.g. 2 ms frame delay) is only approximately timed.
- Only a one-frame upload was tested (and 3-chunk random data); multi-frame
  GIF-style uploads and the final-chunk side effects (0xDEEE settings save)
  run but are unchecked.
- `emu.py` was developed against V1.03 only; address constants are hardcoded.

## Round 16 scripts

- `radio_emu.py IMG [frames|edge|nobegin|wrap|full]`: drives the radio `7F`/`8x`
  image upload through the real UART parser `0x4448` and prints replies and
  ext-flash writes (docs/FIRMWARE_RADIO_IMAGE.md). Needs `emu.py` beside it.
- `fonts.py IMG OUTDIR`: renders the five ASCII font tables to PNG.
- `draw_events.py IMG`: runs the effect-screen and menu draw paths and lists
  the draw-event ids they queue (MAP_2 Q4).

Naming note: by the manual, `0x4001C000` is SPI0 (panel) and `0x40058000` is
SPI1 (external flash). The text above and `emu.py` comments swap the names;
the addresses are right.

## Driver library

- `driver_fx_emu.py mui.dll rgb-keyboard.xml MODE STEPS [out.json]`: runs the
  effect code of the driver's UI library (`CustomLightMode`) in Unicorn and
  writes, per update, `[LED slot, R, G, B, brightness]` for all 81 keys. The
  hashes in `live_fx.rs` come from it. Needs `unicorn` and `pefile`; the two
  input files come from the driver installer.
- `driver_music_palettes.py DeviceDriver.exe`: runs the driver's music palette
  code and prints the colours each key row and column reads.

## All other scripts

Every script takes the path of the image first and only prints, unless a line says otherwise.
Run them with `python3 -I`. `IMG` is the 262,144-byte V1.03 image.

Coverage and proof:

- `coverage.py IMG table [--list CONF]`: confidence of every function by bytes, from
  `functions.tsv`. Stops if a row claims a passing comparison that `difftest_results.tsv` lacks.
- `coverage.py IMG data`: checks that code and `data.tsv` cover the image without a gap.
- `coverage.py IMG docs [--set old|all] [--pick best|first] [--rev GITREV]`: the old way of
  counting, by the tags in the docs.
- `difftest.py IMG [--only HEX,..] [--trials N] [--uncovered] [--reads] [--mutate N]
  [--write difftest_results.tsv]`: compares the Python models in `models_*.py` with the real code.
  `--reads` lists which table bytes were used by which function, `--mutate N` flips N random bits
  per function and counts how many flips the comparison notices. A full run takes about 90 s.
- `functions.tsv`, `data.tsv`: one row per function and per data region. A changed row needs new
  evidence in its last column.

Static:

- `funcs.py IMG [ADDR ...|--list|--callers ADDR]`: sizes, callers, callees, addresses used.
- `xref.py IMG ADDR[-END] ...`: who reads or writes a RAM or register address.
- `blob_scan.py FILE ...`: looks for other MCU images inside a file.
- `drv_frames.py DeviceDriver.exe`: constant bytes of the driver's frames.

Emulated sessions:

- `session.py`: the shared model (main loop, two interrupts, key matrix, flash controller, UART).
- `keys_emu.py IMG [codes|fnkey|high|cross|retry|all]`: questions about key codes, the second Fn
  key, macros disturbing each other and radio repeats (DECODE_6).
- `flash_wait_time.py IMG`: how long the external-flash wait lasts (DECODE_6).
- `decode4.py IMG [reset|locks|keys|radio|stuck|leds|volume|watch|all]` (DECODE_4).
- `macro_emu.py IMG [usb|modes|edge|cross|radio|all]` (DECODE_5 section 3).
- `battery_emu.py IMG [scale|init|charger|poll|all]` (DECODE_5 section 2).
- `radio_contract.py IMG [silent|noevent|retry|down|modekey|all]` (DECODE_5 section 1).
- `timing.py IMG [--ws N] [--preset P] [--col C --row R] [--trials K]`: cycle model (DECODE_3).
- `ui_emu.py IMG OUTDIR [--scale 2] [--only NAME]`: every screen as PNG.
- `link_trace.py IMG`: frames between the MCU and the radio module.
