# Handoff: ND75-configurator

State of the project as of 2026-12-18 (updated after hardware testing), written for whoever (person or AI
session) picks this up next. Read this first, then `README.md` and
`docs/ND75_PROTOCOL_SPEC.md`.

---

## 1. What this is

A native desktop app (Rust, egui; Linux first, builds on Windows and macOS too, see §6) that configures the **Chilkey ND75**
keyboard over USB, replacing Chilkey's web configurator
(nd75.chilkey.com / nd75.ndnhkey.com). Supports both the **ISO** and **ANSI**
boards; the owner has the **ISO** board with **Swedish** legends and uses
**Linux + Hyprland (Wayland), fish shell**.

- Repo: `github.com/APOll079/ND75-configurator` (renamed from
  `control-room-iso`; GitHub redirects the old name). Fork of
  `cbrwe/control-room` (MIT, HVW8 Labs), whose web/TypeScript app was the
  starting point and has since been **deleted** from this repo.
- One branch: `main`. Old branches `rust-app` and `iso-layout-view` were
  deleted; PR #1 (web app) was closed. The owner's local clone may still be on
  `rust-app` — fix with `git switch main && git branch -D rust-app`.
- Tabs: **Keymap, Lighting, Macros, Screen, Settings**.

## 2. Hard rules from the owner

These were stated explicitly and still apply:

1. **Never flash firmware.** Nothing in the app does, and nothing should.
2. **Before any write to the real keyboard, tell the owner first** so they can
   back up their config (Keymap → Save config).
3. **Design: not flashy, not "AI-looking".** No gradients, glows, emoji,
   pills/badges, decorative icons, taglines or marketing copy. It doesn't have
   to be plain; it just can't be showy. The owner reacts strongly to wordy text: keep UI copy and docs
   short; don't explain what the GUI already shows.
4. **Don't change things that weren't asked for**, especially in Settings.
5. **Agents/subagents:** only when they actually speed things up, and only
   Sonnet (`model: "sonnet"`).
6. When asked for "answers only / don't edit yet", don't edit.
7. Header colour is **#008B77** (teal) with white text — chosen by the owner
   after several iterations. Don't change it.
8. ANSI must keep working; the app is for any ND75, not ISO-only. Don't
   remove the layout switch.
9. **Never send** the bootloader magic report, opcode `0x38`, `0x20`, or a
   macro write over 48 packets (see `docs/FIRMWARE_NOTES.md`, "risks").

## 3. Build, run, test

```bash
cd desktop
cargo run --release              # needs the udev rule for real hardware
ND75_FAKE=1 cargo run            # pretend keyboard, no hardware needed
cargo test                       # 107 tests, all passing
cargo clippy --all-targets       # clean
cargo fmt
```

- udev: `desktop/70-nd75.rules` (36b5:2ba7, `TAG+="uaccess"`). Replug after
  installing. The connect screen offers a one-click "Install rule" button
  (`udev_install.rs`, via `pkexec`) when the rule is missing and `pkexec` is
  on `$PATH`; it falls back to the manual copy-paste instructions otherwise.
- Launcher: `cargo install --path nd75-app` + `desktop/nd75.desktop`.
- The "Try without a keyboard" button was **removed** on request; the fake is
  only reachable via `ND75_FAKE=1`.

### Testing the GUI headless (what was used in the cloud session)

Xvfb + xdotool + ImageMagick `import`:

```bash
Xvfb :99 -screen 0 1440x1000x24 &
DISPLAY=:99 ND75_FAKE=1 XDG_DATA_HOME=/tmp/x/data HOME=/tmp/x/home \
  WINIT_UNIX_BACKEND=x11 target/debug/nd75 &
DISPLAY=:99 xdotool mousemove 323 81 click 1      # Screen tab
DISPLAY=:99 import -window root shot.png
```

Window is 1240×860. Tab centres at y=81: Keymap 71, Lighting 158, Macros 242,
Screen 323, Settings 407. xdotool drags don't register reliably in egui;
clicks do. Positions shift when the page scrolls — screenshot before clicking.

## 4. Code map

```
desktop/
  Cargo.toml                 workspace: nd75-protocol, nd75-data, nd75-app
  70-nd75.rules, nd75.desktop
  nd75-protocol/             HID protocol, no UI
    commands.rs              opcodes (0x10/0x11 base, 0x26/0x27 Fn, 0x13 RGB,
                             0x15 macros, 0x19 begin-macros, 0x28 config, 0x72 TFT)
    packet.rs                64-byte packets, AA55 terminator
    keymap.rs                encode/decode 4-byte key slots, patch_slot,
                             changed_slots, raw_layer_problems
    keycodes.rs              HID usages, KeyPage (incl. Macro = 0x04),
                             mouse masks, MOUSE_WHEEL, SCROLL_UP/DOWN
    rgb.rs                   RgbState, LIGHTING_MODE_NAMES (official),
                             mode_uses_color, mode_directions
    macros.rs                MacroStep, RunMode, encode_macros (MAX_STEPS 60,
                             MAX_PACKETS 48, long delays split at encode time)
    config.rs                time sync, sleep timers, Win/Mac, Win lock
    tft.rs                   135×240 RGB565, 4096-byte chunks, 256-byte header
    device.rs                Nd75Device: read/write keymap, set_rgb_state,
                             write_config, write_macros, upload_image,
                             read_raw (read-only probe)
    hid.rs                   hidapi: control iface usage page 0xFF13/usage 0x01,
                             screen iface 0xFF68/0x61
    fake.rs                  FakeNd75 in-memory keyboard for tests and ND75_FAKE
    perkey.rs                per-key RGB page encode/decode, LED slot table
    settings_page.rs         settings page 0x16/0x17: debounce + sleep
                             presets, read-modify-write-verify
    examples/dump.rs         reads 0x05/0x12/0x14/0x16/0x22 and prints hex
  nd75-data/                 layouts (ISO/ANSI), legends (8 sets, checked
                             against xkb), key catalog, Fn built-ins, labels
    typing.rs                text → macro steps for the chosen legend set
    tests/data/*.json        official configurator layout JSON (test fixtures)
  nd75-app/src/
    main.rs                  App, header/tabs, persistence keys, NativeOptions
                             (vsync: false — see §6), --background entry
    worker.rs                the ONE thread that talks USB; Cmd/Event;
                             Keeper (Keep updated scheduler)
    keyboard.rs              draws the board; CaseColor; brushed aluminium texture
    keymap.rs                Keymap tab: read, picker, confirm modal, write,
                             undo, reset base layer, save/load config
    config_file.rs           ~/Documents/ND75 configs/*.json (format
                             "control-room/nd75-config"; also loads old
                             "control-room/nd75-keymap-backup")
    lighting.rs              Lighting tab (remembered settings, favourites,
                             Per key mode: select/colour/clear/write)
    light_preview.rs         per-key colours for the animated effect preview
    colour_picker.rs         shared SV square + hue bar + hex picker
    macros.rs                Macros tab (record, edit, run mode, write, read
                             macros back from the keyboard)
    settings.rs              Settings tab (Clock, OS, Sleep, Windows key,
                             Key debounce, layout)
    udev_install.rs          one-click udev rule install via pkexec
    theme.rs                 colours, fonts (IBM Plex), buttons, panels
    background.rs            `nd75 --background` helper (screen updates
                             after the window closes); unix + Windows
    paths.rs                 data_dir()/state_dir() via `directories`
    screen/mod.rs            Screen tab, Job, custom colours
    screen/{widgets,raster,themes,weather,picture}.rs
    screen/info.rs, live.rs  calendar and mail screens
    screen/sources.rs        calendar (.ics) and Maildir readers
    screen/store.rs          history (last 20 sends) and presets
docs/ND75_PROTOCOL_SPEC.md   protocol reference (updated with our findings)
docs/FIRMWARE_NOTES.md       what the firmware itself does, per opcode
docs/HANDOFF.md              this file
.github/workflows/ci.yml     fmt + clippy -D warnings + test, on push/PR
.github/workflows/release.yml   tag v* -> build + tarball -> GitHub Release
```

Persistence (eframe storage; `paths::data_dir()` = `$XDG_DATA_HOME/nd75/` on
Linux, the OS's own app-data folder on Windows/macOS): keys `layout`,
`legends`, `case`, `screen-colours`, `screen` (selected mode, theme and all Screen options as JSON), `tab`, `macros`.
Screen history (last 20 sends, with thumbnails and copies of pictures) and presets are files in
`$XDG_DATA_HOME/nd75/history/` and `presets.json`.
Lighting settings and favourites: key `lighting`. Not persisted:
settings-tab values.

## 5. Protocol facts we rely on (and how sure we are)

Source: the official configurator bundle `index-B9pz2FVL.js` (downloaded from
nd75.chilkey.com). Everything except time sync works on the owner's ISO
keyboard.

| Thing | Fact | Confidence |
|---|---|---|
| Key slot | slot = page×16 + index; layer = 9 × 64-byte packets | High (upstream used it) |
| Key bytes | keyboard `[2,mod,usage,0]`, consumer `[3,lo,hi,0]`, mouse `[1,1,mask,0]`, wheel `[1,3,FF up/01 down,0]`, macro `[6,index,runmode,count]`, all-zero = firmware default | Bundle-derived |
| Mouse masks | Left 01, Right 02, Middle 04, Forward 08, Back 10. "Double click" in the official UI = same bytes as Left, so omitted | Bundle |
| RGB packet | [0] mode+1 (all zero = off), [1..3] RGB, [8] rainbow flag ("colorFull", 1 = rainbow), [9] brightness, [10] speed, [11] direction, [14..15] AA55 | Bundle |
| Modes | 0 Static, 1 Single on, 2 Single off, 3 Glittering, 4 Falling, 5 Colorful (no colour), 6 Breath, 7 Spectrum (no colour), 8 Outward, 9 Scrolling (dir Up 2 / Down 3), 10 Rolling, 11 Rotating, 12 Explode, 13 Launch, 14 Ripples, 15 Flowing, 16 Pulsating, 17 Tilt (dir Left 0 / Right 1), 18 Shuttle, 19 Off | Bundle |
| 0x15 | **Macros**, not per-key RGB (upstream guessed wrong) | Bundle |
| Macro write | 04 19 (read reply) → 04 15 with [8]=packet count (read reply) → packets 20 ms apart → 04 02. Offset table of `[lo,hi,0,0]`, first macro at byte 400; per macro header `[steps*2,0…]`, per event `[0,0,usage,0xB0 down/0x30 up,delay(10 ms units),0,0,0x50]`; ≥7 packets + AA55 terminator packet; max 60 steps | Bundle |
| Run modes | 0 once, 1 N times, 2 stop when pressed again, 3 release to stop, 4 click to play | Bundle |
| Macros readable? | Firmware has `0x14` (48 packets, raw flash 0xA000); used by the Macros tab's "Read from keyboard" | Firmware |
| Macro size | ≤ 48 packets incl. terminator; a 49th lands on the Fn keymap page | Firmware |
| Config 0x28 | Time sync: `[1]=01 [2]=5A`, then year-2000, month, day, hour, minute, second as plain numbers. Fixed 2026-12-18 to match the bundle; **untested on hardware** | Bundle + firmware |
| Win-Mac / Win lock | Sent as 0x28 `[3]`=0x20/0x30. The firmware ACKs and **ignores** these (only the clock is parsed). Rows kept, unchanged, pending the owner's decision | Firmware (high) |
| Sleep | Settings page 0x16/0x17 `[6]`; Off/1/2/3 (0 disables, 1–3 ≈ 10 ms × 600/3000/18000 counts, clock speed unconfirmed so labelled by number, not minutes). Replaces the old (ignored) 0x28 sleep packet | Firmware (medium) |
| Per-key RGB | 0x22/0x23, 9 packets, `[slot,R,G,B]` per slot (83 LED slots, from the ROM table); editable from Lighting → Per key. Off now sends Static, black, brightness byte `[9]`=0, not an empty per-key map | Firmware (medium) |
| Battery | `04 F6` ACK reply `[4]` = 0..5 bucket; shown in the header, read every 60 s by the worker | Firmware (medium) |
| Debounce | Settings page 0x16/0x17 `[8]`, read-modify-write with read-back check (`settings_page.rs`); same page/pattern as Sleep | Firmware + dump |
| TFT | 135×240 RGB565, 4096-byte chunks on the screen interface, 256-byte header in chunk 0, frame delays per frame, max 60 frames | Upstream (worked in their web app) |
| Fn+T/Q/W/E/R | USB / BT1-3 / 2.4 GHz (hold 3 s to pair) | Manual |
| ISO key left of Z | **Has no slot** in the official data; firmware sends KEY_102ND. Drawn dashed, not remappable | Bundle + layout JSON |
| Official profile export | `{id,text,keyboardJson,keyboardJson1,rowList0,rowList1}`, each layer as 9 `Uint8Array(64)`; same wire layout the app already uses, no conversion needed. Importable from Keymap ("Import official profile"); rowLists are ignored | Bundle |

## 6. Quirks and gotchas (read before changing things)

- **vsync is off on purpose** (`main.rs` NativeOptions). On Wayland a hidden
  window (other workspace) gets no frame callbacks; with vsync the swap
  blocked and Hyprland showed "Application Not Responding". Don't turn it
  back on.
- **Never drive timed work from the UI loop.** Hidden Wayland windows may not
  get redraws at all. That's why "Keep updated" runs in `worker.rs`
  (`Keeper`, `recv_timeout` loop), not in `ScreenTab`. The UI only sends
  `Cmd::Keep(Option<Job>)` when the job changes.
- **Keep updated semantics:** pressing it snapshots the current weather, calendar or mail
  settings into `ScreenTab.keeping`. Changing colours/mode afterwards does
  not affect it until pressed again. "Show on keyboard" clears it (the
  keyboard then shows something else). Stop is in the Screen tab and in the
  header ("Updating the screen on the keyboard · Stop"). Disconnect also stops.
  `forget_kept()` on connect/disconnect makes the tab re-send the job.
- Weather jobs use the **looked-up place** (`place.query`), not the raw text
  field, so typing doesn't trigger a fetch per keystroke. No job exists until
  a lookup succeeded.
- **Background helper** (`nd75 --background`): started in `on_exit` when a
  job exists (not in fake mode). State in `paths::state_dir()`
  (`$XDG_STATE_HOME/nd75/` on Linux; `background.json` job, `background.pid`).
  Unix: detached with `setsid`; `stop_running()` checks `/proc/<pid>/cmdline`
  (Linux only), signal 0, SIGTERM, waits ≤3 s. Windows: spawned with
  `DETACHED_PROCESS|CREATE_NO_WINDOW`, liveness via `OpenProcess`, stopped
  with `taskkill /F` (compiles clean, **never run on Windows**). The app
  on start calls `stop_running()`, then `resume(job)`, then `clear_job()`. Helper exits when the
  job file disappears; single instance via pid file. Retries USB every 20 s.
  Works on the owner's Hyprland setup.
- Only one process can drive the keyboard at a time: the app or the helper.
  The official web configurator open in a browser also conflicts.
- Keymap writes always: re-read layer → refuse if it changed since the UI's
  read → patch only the target slots (unknown bytes preserved) → write →
  read back. Undo restores the whole layer. Reset base layer skips slots
  stored as 00000000; it now includes the Fn key.
- Fn layer: the official tool stores plain keys on the Fn layer too (Fn+A
  sends A); the board shows built-in Fn functions (red) only where the Fn slot
  is empty.
- Every key can be edited or dragged except the built-in Fn-layer
  functions (BT, RGB effect/colour, brightness, speed, Reset, X). Static RE
  (FIRMWARE_NOTES.md, "Fn-layer built-ins"): they are tied to the physical
  position through a ROM table, flash entries there are never read, and they
  work only while Fn is held, so no key can be given them. The Fn key itself
  is editable; whether the firmware honours that entry is unconfirmed.
  Official-profile import skips those keys and the Fn key.
- Macro run-mode/count live in the **key binding** (`[6,idx,mode,count]`),
  not in the macro data. Writing macros replaces **all** macros.
- Macro recording handles egui `Event::Copy/Cut/Paste` (otherwise Ctrl+C
  loses the C).
- Case colours (Settings → Case colour) only change the drawing: Pure White
  `#ececea`, Jet Black `#1e1e1e` (default), Mountain Blue `#09809d`, Elegant
  Purple `#b78aba` (sampled from the owner's photos #08748F / #A77EA9, then
  brightened to compensate for the aluminium texture). The owner rejected an
  earlier pale blue guess ("that blue is sooo wrong").
- The dashed ISO key outline colour depends on the case (dark on White/Purple,
  light on Black/Blue).
- Custom screen colours: Screen → Colours → "Your own" → Custom. Three
  buttons (chip, name, hex) open an inline picker (own SV square + hue bar,
  hex field, Done) — egui's built-in picker was rejected as ugly. Stored as
  `"#rrggbb,#rrggbb,#rrggbb"` under `screen-colours`; included in `Job` as
  `custom`.
- "Picture" mode is labelled **"Image or GIF"**.
- Load config uses `rfd` with the **xdg-desktop-portal** backend. Hyprland's
  own portal doesn't provide a file chooser; the user needs
  `xdg-desktop-portal-gtk` (or similar) running. A file-path text field
  exists on the Screen tab as a fallback for images, **not** for Load config.
  Load config could not be tested in the cloud session (no portal in Xvfb).
- Settings → Clock: the old packet lacked `[1]=01 [2]=5A`, which the
  firmware requires. Fixed; the Byte/BCD toggle is gone.
- Screen language setting was deliberately removed (never worked upstream).
- Config files keep the format string `control-room/...` for compatibility;
  don't rename it.
- `gh` in the cloud session: GraphQL is blocked (use `gh api repos/...` REST),
  repo-settings writes and branch deletion are blocked by the proxy, and
  `git push --delete` fails there. The owner does those on GitHub.
- The official configurator site needed the environment "control-room-iso"
  with hosts nd75.chilkey.com and nd75.ndnhkey.com allowed.

## 7. Known issues / unverified

1. Tested on the owner's ISO keyboard before 2026-12-18; everything after
   that (clock fix, lighting favourites/preview, label sets, typed and long
   macros, all new Screen features) is tested against `FakeNd75` only.
   ANSI has only been tested against `FakeNd75`.
2. There is no Operating system row: the 0x28 packet is ignored by firmware V1.01, and Fn+A / Fn+S do nothing (both checked on hardware). The OS mode is set only in the keyboard's screen menu and can't be read or written over HID. Settings has four
   rows built on settings-page bytes (static RE; Block Alt+Tab and Block Alt+F4
   confirmed on hardware with Right Alt, Left Alt not tested):
   Windows key lock `[4]`, Fn lock `[5]`, Block Alt+Tab `[2]`, Block Alt+F4
   `[3]` (`Flag` in `settings_page.rs`, one read-modify-write each, applied on
   click). `[2]`/`[3]` are not loaded at boot, so they reset on power loss.
   `[1]` is a dead field and is never written. Sleep uses `[6]`; its time
   unit is probably 6 s / 30 s / 3 min (FIRMWARE_NOTES.md, "round 2").
3. Long macro delays (> 2.55 s) are split into repeated events; unconfirmed
   on hardware.
4. Lighting brightness/speed ranges assumed 0–6 (manual: six levels).
5. xdotool drags don't register in Xvfb; real drags (keymap swap, Per-key
   multi-select with Shift/Ctrl) weren't observed in testing, only coded.
6. The Lighting tab reads the keyboard's current state (0x12) on connect and
   when first shown, unless a control was already changed (fake only; the
   real-board read matched the dump). Per-key colours are read (0x22) when
   entering Per key mode.
7. Release packaging (`.github/workflows/release.yml`, tag `v*`) builds a
   Linux x86_64 tarball only. Windows/macOS binaries are not published.
8. Windows/macOS: Ubuntu and Windows CI (fmt/clippy/test) pass; the macOS CI
   job (non-blocking in `ci.yml`) has never run because GitHub never gave it
   a runner. Nothing has been run on real Windows/macOS hardware. On those
   OSes the connect screen shows an OS hint instead of the udev rule.
9. Bluetooth / 2.4 GHz: USB only. The radio is a separate module; no HID
   command switches mode or reports connection state.
10. Per-key lighting, macro readback (0x14), Screen text options/scrolling,
    and animated themes sent as real frames are all new and tested against
    `FakeNd75` only. Per-key's ISO "#" key LED slot (67) is now confirmed
    against the firmware's own ROM table and the ISO layout (see
    FIRMWARE_NOTES.md, "round 2"), but not against real hardware.

## 8. History (condensed)

1. Forked upstream; built an ISO view in the web app with safe single-key
   remapping (PR #1, now closed).
2. Ported everything to a native Rust app in `desktop/` on `rust-app`.
3. Merged upstream's "Actions" tab into Keymap (Reset base layer, configs);
   Actions removed.
4. Added macros, mouse buttons + scroll, official lighting names, rainbow
   switch, teal header, case colours (from photos), aluminium texture,
   background helper, vsync fix.
5. Design review fixes: Screen button under the sticky preview, Windows key
   needs Apply, Keymap messages above the board, visible dashed ISO key.
6. Removed the web app entirely; fast-forwarded `main` to `rust-app`;
   repo renamed to ND75-configurator; docs and protocol spec rewritten.
7. Screen: Keep updated/Stop moved to the worker thread with a header
   indicator; custom colours with a hand-drawn picker; "Image or GIF".
8. Firmware analysis (Sonix updater, read only), clock fix, 48-packet macro
   cap, dump tool. Lighting favourites/preview/hex, 8 label sets, text to
   macro, long delays, Screen widgets/clock/weather/editing/history/presets.
9. Battery + debounce settings; CI (fmt/clippy/test) and release-tarball
   workflows; one-click udev install (pkexec). Keymap: picker search, drag
   to swap, import an official profile export. Per-key RGB editor and a
   real sleep setting (settings page `[6]`); Off now sends Static black
   instead of an empty per-key map. Macro readback (0x14); Screen text
   options (size/alignment/scroll) and animated themes sent as real frames.

## 9. Feature ideas

Done items were removed. See `docs/FIRMWARE_NOTES.md` for what the firmware
offers.

### Needs protocol work

- Settings page 0x16/0x17 `[1]` and other bits still unclear.
- Fn-layer functions as assignable actions; Power/Sleep/Wake keys.
- Other ND75 firmware versions and variants.
- Exact behaviour of run modes and repeat counts.
- Not possible over USB HID (per firmware): connection mode, switching
  USB/BT/2.4 GHz, screen language/brightness, polling rate, NKRO toggle,
  current screen image readback.

### No protocol work needed

Keymap: batch remaps; diff against
a saved config; config library; auto-backup before writes; highlight
changes; Fn cheat sheet; keyboard navigation.

Lighting: schedules (dim at night, off when idle); Per-key Shift/Ctrl-click
multi-select hasn't been exercised outside unit tests (Xvfb drops
modifiers on xdotool clicks).

Macros: import/export; bulk delay edit; show which keys use a
macro.

Screen: stocks (needs a keyless source).

App: profiles; tray/Waybar module; start helper at login; auto-reconnect;
dark mode; packaging (AUR, Flatpak); diagnostics log; update checker; guided
hardware test mode; support bundle (dump + logs); reset-to-factory button;
several timestamped auto-backups; toast when background sends keep failing;
`--self-check` flag; Windows/macOS release binaries.

## Unplug handling

The worker checks every 2 s that the ND75 is on the USB bus (`hid::is_present`).
If it vanishes the app shows the connect screen ("Keyboard unplugged") and retries
the connection by itself every 2 s. Never tried on a real unplug (the fake keyboard
can't be unplugged). Fn-layer slots 2.10 and 2.9 are labelled USB and 2.4G (the
manual and the firmware agree: Fn+Q/W/E = BT1-3, Fn+R = 2.4G, Fn+T = USB).

## Per key tools

Lighting → Per key, one rule: drag over keys to paint them with the current colour;
the keys of a stroke stay selected and a new stroke replaces the selection. Picking a
colour (swatch, Recent, Custom picker) recolours the selected keys at once, one undo
step per pick or picker drag. Shift/Ctrl-click toggles a key without painting; right-click
copies a key's colour into the brush. Select menu: All, None, Invert and the quick
selects (Letters, F-row, Numbers, Arrows, Modifiers, Other), which toggle and combine.
Clear selected, Clear all, Undo/Redo, black ("Off") removes a key's colour. Gradient
(left to right, top to bottom, diagonal; linear light) and Groups sit under a closed
"Gradient and groups" section. Shortcuts when no text box has focus: Ctrl+A, Esc,
Delete, Ctrl+Z, Ctrl+Y. The Custom picker opens beside the swatches. Unpainted keys are
drawn slightly dimmer. "Not written yet" compares with what the keyboard holds (read on
connect, or the last successful write). The keyboard's per-key page is read once per
connection and never replaces unwritten edits. Recent colours, groups and the last
effect are stored with the lighting settings.

ISO `<` key: LED slot 111 (LED 85 by the firmware's ROM table, between Left Shift and
Z). It is colourable in Per key but still not remappable (no keymap slot). Static
analysis only; hardware test: paint it red and Write. Mirror left/right was left out.
The ISO `#` key is still mapped to LED slot 67; the same analysis suggests slot 110
(LED 75) is the real one. Not changed until tested on hardware.
