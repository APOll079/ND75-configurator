# Live LCD patch for ND75 V1.03 (route B): design

Offline only. The output image is for emulation (`tools/fw/emu.py`). Never flash it,
never build an updater from it. Nothing here was run on hardware.

Input: stock V1.03 image, 262,144 B, 16-bit word sum 0x25FD.
Apply: `python3 tools/fw/patch.py STOCK.bin OUT.bin [--reassemble]`
(refuses unless size and sum match; `--reassemble` needs keystone-engine).
Result: 262,144 B, word sum **0xBA0A**, 212 bytes changed (two call sites, two hooks).

## Idea

The 0x72 screen upload is: feature report `04 72` (begin, chunk count N), then N
output reports of 4096 payload bytes (the 4097th is the report-ID/0 prefix and is
not on the wire). The USB ISR (0xB2C) fills `0x20000298..0x20001297` and sets flag
`0x20000030`; the main-loop handler `0x3A34` then calls `0x6ED0(dest, buf, 0x1000)`
(erase + program 16 pages at `[0x200000B0+0x1C]`, starting 0x740000).

The patch replaces that one `bl` (plus the end hook) with a hook. The hook looks at the first 4 bytes
of the chunk. Not `LIVE`: it calls `0x6ED0` with the untouched arguments (stock).
`LIVE`: it sets a window and streams pixels, and never touches flash.

Chunk layout (live):

| bytes | meaning |
|---|---|
| 0..3 | `4C 49 56 45` ("LIVE") |
| 4, 5 | x, y (u8, screen coordinates, current rotation) |
| 6, 7 | w, h (u8, >= 1) |
| 8.. | w*h pixels, RGB565, **high byte first**, row by row |

Limits: w,h >= 1, w*h*2 <= 4088 (about 2044 pixels per chunk, e.g. 45x45, 135x15),
and the rectangle must fit the panel in the current rotation. The hook reads the
x-offset byte `0x200001AA` that `0x7822` sets: 0x34/0x35 = portrait (x+w <= 135,
y+h <= 240), 0x28 = landscape (x+w <= 240, y+h <= 135). `0x7AB8` adds the panel
offsets itself (portrait 52,40), so x,y are plain panel coordinates, x a column. A chunk with the magic but bad geometry is dropped silently
(still acked, still counts toward N, never written to flash). The rest of the chunk after the pixels is ignored.

Host flow: `04 72` with count N (N large for a long session, e.g. 0xFFFF; the
begin sets state 7, `0x200001D9=0x0E`, `0x200001DB=9`, disables NVIC IRQ 0x13 and
reconfigures GPIO exactly as for a normal upload), then per chunk: output report,
wait for the ack input report (the stock `0x20001298` ack, sent by unchanged code).
Mixing live and stock chunks in one session works but is pointless.
When the count reaches 0 the stock completion runs: `0xDEEE`, then (mode 9) `0x10730`
(reloads the stored frame header, sets pointer 0x740100, queues UI event 0x48 = blit
0,0,135,240 from ext flash, which wipes the screen), then `0x1368E` (GPIO/IRQ restore).
**Second hook** at the `bl 0x10730` (0x3B0C): if the chunk buffer still starts with
`LIVE` (it holds the last chunk), `0x10730` is skipped and the live pixels stay;
otherwise it calls `0x10730` as stock. So **the last chunk of a live session must be a
`LIVE` chunk** (a w=0 chunk works as a no-draw terminator). The screen then stays
until something else redraws it (clock tick, key effects, replug); that is unverified. Stopping early: stop sending; the 2000-tick idle timeout in
`0x4316` resets the state machine (about 4 s if a tick is 2 ms: unverified).

## Patched addresses

| address | stock | new | why |
|---|---|---|---|
| 0x03A5A..0x03A5D | `03 f0 39 fa` = `bl 0x6ED0` | `16 f0 d1 fa` = `bl 0x1A000` | the only retarget |
| 0x03B0C..0x03B0F | `0c f0 10 fe` = `bl 0x10730` | `16 f0 f8 fa` = `bl 0x1A100` | skip the stored-frame redisplay after a live upload |
| 0x1A000..0x1A0B3 | `FF` | main hook + literal pool (180 B) | free flash (checked all 0xFF) |
| 0x1A100..0x1A11B | `FF` | end hook (28 B): `push{r4,lr}; if [0x20000298]=="LIVE" skip else bl 0x10730; pop{r4,pc}` | |

Last 4 bytes at 0x3FFFC unchanged. No change to the USB stack, the bootloader-magic
handler, keymap or settings code. Word sum differs by design (0x25FD -> 0xBA0A);
nothing in the image was found that verifies the sum at boot, but that is **not
verified** (the bootloader checks the Sonix update checksum on upload only, as far
as the notes say).

## Why the hook also writes 0x200000B0 fields

After the call the stock handler (unchanged) does: dest += 0x1000, `[+0x20]++`,
and if the counter == 1 it clears the screen and draws "uploading" text; if
`[+0x24] != 0` it draws a percent. Both would overwrite live pixels. So on a live
chunk the hook writes `[0x200000B0+0x24] = 0` (no percent) and `[+0x20] = 1` (so it
becomes 2, no first-chunk screen). `[+0x20]` is used for nothing else I found
(not exhaustively searched).

## Listing (assembled at 0x1A000, keystone 0.9.2, checked with capstone)

```
hook:   push {r4-r7,lr}
        ldr r3,[r1]            ; first 4 bytes of the chunk
        ldr r4,=0x4556494C     ; "LIVE"
        cmp r3,r4 ; bne stock
        ldr r5,=0x200000B0 ; movs r4,#0
        str r4,[r5,#0x24]      ; no progress text
        movs r4,#1 ; str r4,[r5,#0x20]   ; no first-chunk screen
        ldrb r0,[r1,#4] ; ldrb r2,[r1,#5] ; ldrb r6,[r1,#6] ; ldrb r7,[r1,#7]
        w==0 / h==0 / out of panel for rotation (0x200001AA) / w*h*2>4088 -> done
        r4 = buf+8 (pixels) ; r3 = y+h-1 ; r1 = y ; r2 = x+w-1 ; r0 = x
        bl 0x7AB8              ; CASET/RASET/RAMWR (stock window routine)
        r7 = 0x40046000 ; [r7+0x28] |= 0x100   ; CS low, as 0x7B4A does
        loop: ldrb r0,[r4,r6] ; bl 0x7800 ; r6++ ; every 256 B feed WDT
        [r7+0x24] |= 0x100     ; CS high
done:   pop {r4-r7,pc}
stock:  bl 0x6ED0 ; pop {r4-r7,pc}
```
Full byte-exact listing: see `HOOK_ASM` in `patch.py` (the assembly source) and
`HOOK_HEX`. Size: main hook about 180 B (orientation check added), end hook 28 B.

## RAM

No new static RAM. Stack: 20 B for the hook's push, then `0x7AB8` (40 B) or
`0x7800`/`0x139EC` (8 B). The stock handler already pushes 32 B, so about
+60 B peak. SRAM size is still unverified (the image uses at least up to
0x20002630), but the 4 KB buffer at 0x20000298 is untouched and no new buffer is
added.

## Checked

Using unicorn (orientation byte set) with `0x7AB8`, `0x7800`, `0x6ED0` stubbed (return only):
- LIVE chunk 4x3 at (10,20): one `0x7AB8(10,20,13,22)`, 24 `0x7800` calls with the bytes in order,
  no `0x6ED0` call, r4-r7 and SP restored, `[0xB0+0x20]=1`, `[0xB0+0x24]=0`.
- Bad geometry (w=0, x+w>135 portrait, y+h>240, 46x45 = 4140 B): no calls; boundary cases (95+40, 200+40 rows, landscape 200+40) accepted; landscape y+h>135 rejected. 45x45: 1 + 4050 calls.
- tools/fw/emu.py `--upload` with a 60x30 gradient at (10,20): gradient still on the
  framebuffer after the upload (after_upload.png), ext flash 0x740000 not written.
- Non-LIVE chunk: exactly one `0x6ED0(0x740000, 0x20000298, 0x1000)`, state untouched.
This only proves the hook logic, not the peripherals.

## What could go wrong (all unverified on hardware)

- **Watchdog (0x40010000, key 0x5AFA55AA):** the hook feeds every 256 bytes (at most
  15 feeds per chunk). The timeout is unknown; the stock path feeds inside `0x6E18`.
  The emulator should count feeds and cycles between them.
- **SPI state / chip select:** the hook copies the `0x7B4A` fill pattern (window,
  CS low via GPIOB `0x40046000+0x28` bit 8, `0x7800` per byte, CS high via `+0x24`).
  `0x7800` toggles the same pin per byte through `0x139EC`, so the extra CS low is
  redundant but mirrors stock. The hook skips the flash-SPI setup that the stock
  call needs (`0x40058000 |= 0xC0` before, `0x4001C000 |= 0xC0` after). Both still
  run in the caller, so the bits get set either way. Whether that is harmless
  without a flash transfer is unknown.
- **Concurrent LCD use:** the begin command disables IRQ 0x13 and sets mode 0x0E;
  I did not prove that the animation/UI code (e.g. the flash-to-LCD pipeline at
  `0x7BB0` with its IRQ and flag `0x20000258`) is idle in that mode. A blit still
  in flight when the begin arrives would interleave with the first live chunk. The
  stock handler also draws on the LCD from the same place, so a polled draw there is
  at least as safe as stock.
- **Key scanning:** the begin runs `0x386C/0x39B0/0x60C0` (matrix GPIO setup). A live
  session of minutes is far longer than any stock upload; keys may not scan, and
  the keyboard may need a replug if the state machine hangs. Unknown.
- **USB ack timing:** the ack is sent by unchanged code after the hook returns. A
  4088-byte SPI write takes less than the stock erase+program (tens of ms), so the
  driver's 300 ms timeout is not at risk, but the real SPI clock is not known.
- **Idle timeout:** `0x4316` clears state after 2000 ticks without a chunk; a live
  stream with gaps longer than that drops back to normal mode mid-session.
- **Magic collision:** a normal image chunk starting with "LIVE" would be shown
  instead of stored (2^-32 for random data).
- **Rotation/orientation:** x,y,w,h are in the panel's current rotation; the 0x7AB8
  offsets come from `0x200001AA/AB` (set by `0x7822`). Portrait 135x240 assumed.
- **Pixel byte order:** assumed high byte first (as `0x7B4A` sends it); if the
  display is inverted/swapped the host must swap bytes.
- Opcode 0x38 starts the same state-7 handler with destination 0 (flash start of the
  app). With this patch a `LIVE` chunk in that mode is swallowed rather than
  programmed; a non-LIVE chunk still programs flash exactly as before.
  Never send 0x38.

## What the emulator must check

1. Image loads, word sum 0xBA0A, bytes 0x3FFFC.. unchanged.
2. Run 0x3A34 with flag `0x20000030=1`, state 7, a LIVE chunk: no write to the flash
   peripheral/0x740000 region (no `0x6ED0` entry), SPI1 sees `2A, 4 bytes, 2B, 4 bytes,
   2C`, then exactly w*h*2 data bytes in order, DC/CS pins as expected.
3. Same with a non-LIVE chunk: the flash program path runs as stock (compare traces).
4. Watchdog feed count and spacing; no feed starvation over a full 4088-byte chunk.
5. After the hook: `[0xB0+0x20]==2`, `[0xB0+0x24]==0`, no 1301A/7B4A first-chunk
   draw, `[0xB0+0xC]` decremented, ack buffer `0x20001298 = 01 5A 02`, `0x20000031=1`.
6. Count 1 live chunk to completion: `0xDEEE` runs, `0x10730` does NOT (no event 0x48, no blit), state 3. Stock chunk: `0x10730` runs.
7. Bad geometry chunks: no SPI traffic, still acked.
