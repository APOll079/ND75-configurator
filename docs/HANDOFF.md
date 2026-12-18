# Handoff: ND75-configurator

State of the project as of 2026-12-18 (updated after hardware testing), written for whoever (person or AI
session) picks this up next. Read this first, then `README.md` and
`docs/ND75_PROTOCOL_SPEC.md`.

---

## 1. What this is

A native Linux desktop app (Rust, egui) that configures the **Chilkey ND75**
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
  installing.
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
    macros.rs                MacroStep, RunMode, encode_macros (MAX_STEPS 60)
    config.rs                time sync (byte/BCD), sleep timers, Win/Mac, Win lock
    tft.rs                   135×240 RGB565, 4096-byte chunks, 256-byte header
    device.rs                Nd75Device: read/write keymap, set_rgb_state,
                             write_config, write_macros, upload_image
    hid.rs                   hidapi: control iface usage page 0xFF13/usage 0x01,
                             screen iface 0xFF68/0x61
    fake.rs                  FakeNd75 in-memory keyboard for tests and ND75_FAKE
  nd75-data/                 layouts (ISO/ANSI), legends (Swedish/US), key
                             catalog for the picker, Fn built-ins, labels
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
    lighting.rs              Lighting tab
    macros.rs                Macros tab (record, edit, run mode, write)
    settings.rs              Settings tab
    theme.rs                 colours, fonts (IBM Plex), buttons, panels
    background.rs            `nd75 --background` helper (screen updates
                             after the window closes)
    screen/mod.rs            Screen tab, Job, custom colours, picker
    screen/{widgets,raster,themes,weather,picture}.rs
docs/ND75_PROTOCOL_SPEC.md   protocol reference (updated with our findings)
docs/HANDOFF.md              this file
```

Persistence (eframe storage, `$XDG_DATA_HOME/nd75/`): keys `layout`,
`legends`, `case`, `screen-colours`, `screen` (selected mode, theme and all Screen options as JSON), `tab`, `macros`.
Screen history (last 20 sends, with thumbnails and copies of pictures) and presets are files in
`$XDG_DATA_HOME/nd75/history/` and `presets.json`.
Not persisted: lighting settings, settings-tab values.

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
| Macros readable? | No read command found; the app keeps its own copy | Bundle |
| Config 0x28 | `[3]`=0x10 sleep (l1,l2 minutes), 0x20 Win/Mac, 0x30 Win lock; time sync layout in config.rs | Sleep, Win/Mac, Win lock work on hardware. **Time sync doesn't work** in either encoding |
| TFT | 135×240 RGB565, 4096-byte chunks on the screen interface, 256-byte header in chunk 0, frame delays per frame, max 60 frames | Upstream (worked in their web app) |
| Fn+T/Q/W/E/R | USB / BT1-3 / 2.4 GHz (hold 3 s to pair) | Manual |
| ISO key left of Z | **Has no slot** in the official data; firmware sends KEY_102ND. Drawn dashed, not remappable | Bundle + layout JSON |
| Official profile export | `{id,text,keyboardJson,keyboardJson1,rowList0,rowList1}`; importing needs rowList, so full compatibility was skipped | Bundle |

## 6. Quirks and gotchas (read before changing things)

- **vsync is off on purpose** (`main.rs` NativeOptions). On Wayland a hidden
  window (other workspace) gets no frame callbacks; with vsync the swap
  blocked and Hyprland showed "Application Not Responding". Don't turn it
  back on.
- **Never drive timed work from the UI loop.** Hidden Wayland windows may not
  get redraws at all. That's why "Keep updated" runs in `worker.rs`
  (`Keeper`, `recv_timeout` loop), not in `ScreenTab`. The UI only sends
  `Cmd::Keep(Option<Job>)` when the job changes.
- **Keep updated semantics:** pressing it snapshots the current clock/weather
  settings into `ScreenTab.keeping`. Changing colours/mode afterwards does
  not affect it until pressed again. "Show on keyboard" clears it (the
  keyboard then shows something else). Stop is in the Screen tab and in the
  header ("Updating the clock on the keyboard · Stop"). Disconnect also stops.
  `forget_kept()` on connect/disconnect makes the tab re-send the job.
- Weather jobs use the **looked-up place** (`place.query`), not the raw text
  field, so typing doesn't trigger a fetch per keystroke. No job exists until
  a lookup succeeded.
- **Background helper** (`nd75 --background`): started in `on_exit` when a
  job exists (not in fake mode). State in `$XDG_STATE_HOME/nd75/`
  (`background.json` job, `background.pid`). Detached with `setsid`. The app
  on start calls `stop_running()` (checks `/proc/<pid>/cmdline`, SIGTERM,
  waits ≤3 s), then `resume(job)`, then `clear_job()`. Helper exits when the
  job file disappears; single instance via pid file. Retries USB every 20 s.
  Works on the owner's Hyprland setup.
- Only one process can drive the keyboard at a time: the app or the helper.
  The official web configurator open in a browser also conflicts.
- Keymap writes always: re-read layer → refuse if it changed since the UI's
  read → patch only the target slots (unknown bytes preserved) → write →
  read back. Undo restores the whole layer. Reset base layer skips slots
  stored as 00000000 and the Fn key.
- Fn layer: the official tool stores plain keys on the Fn layer too (Fn+A
  sends A); the board shows built-in Fn functions (red) only where the Fn slot
  is empty.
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
- Settings → Clock (Byte/BCD toggle) doesn't work on the owner's keyboard.
  The owner wants it kept for now; to be fixed or removed later.
- Screen language setting was deliberately removed (never worked upstream).
- Config files keep the format string `control-room/...` for compatibility;
  don't rename it.
- `gh` in the cloud session: GraphQL is blocked (use `gh api repos/...` REST),
  repo-settings writes and branch deletion are blocked by the proxy, and
  `git push --delete` fails there. The owner does those on GitHub.
- The official configurator site needed the environment "control-room-iso"
  with hosts nd75.chilkey.com and nd75.ndnhkey.com allowed.

## 7. Known issues / unverified

1. Tested on the owner's ISO keyboard: everything works except clock sync.
   ANSI has only been tested against `FakeNd75`.
2. **Clock sync doesn't work** (Settings → Clock, both Byte and BCD). Kept
   for now; fix it (needs a USB capture of the official tool) or remove it.
3. Lighting brightness/speed ranges assumed 0–6 (manual: six levels).
4. Macro delays: unit assumed 10 ms; behaviour of very long macros unknown.
5. xdotool drag tests in the colour picker didn't register; clicks did. Real
   mouse drags should work (egui `click_and_drag`) but weren't observed.
6. Screen widgets that fetch (weather, crypto price) need the network; price uses CoinGecko's keyless endpoint (untested live from the dev sandbox).
7. Lighting tab doesn't read the current state from the keyboard (opcode 0x12
   READ_RGB_STATE exists but isn't used).
8. No release binaries/packaging; users build with cargo.
9. Bluetooth / 2.4 GHz: the app only works over USB cable.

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

## 9. Feature ideas

### Needs reverse engineering (protocol work, USB captures or bundle reading)

- Read current lighting state (0x12) so the Lighting tab opens with the real values.
- Per-key RGB, if the firmware supports it at all (0x15 turned out to be macros; look for another opcode).
- Read macros back from the keyboard (no read command found yet).
- Battery level (does 0x05 or another reply carry it?).
- Current connection mode and paired Bluetooth slots.
- Switch USB/BT/2.4 GHz from the app.
- Knob/encoder events (`r[0]==0x14` input reports) — the ISO board has no knob, but other variants may.
- Fix time sync (capture what the official tool sends), then add "sync on connect".
- Screen: brightness, sleep/off timer, built-in screen modes, deleting/storing multiple images, current image readback.
- Screen language (upstream said it never worked).
- Fn-layer functions as assignable actions (BT switching, RGB controls, etc.) — unknown encodings.
- Power / Sleep / Wake keys (unconfirmed wire format).
- Factory reset of keymap/lighting via a firmware command (instead of rewriting slots).
- Unknown opcode 0x01 and 0x04 0x01.
- Debounce / polling rate / NKRO settings, if exposed.
- Other ND75 firmware versions and variants (detect and adapt).
- Lighting: side/underglow zones, if present.
- Macro features the official tool lacks: mouse events, modifiers as separate events, longer delays.
- Exact behaviour of run modes and repeat counts.
- Import the official configurator's profile export (needs rowList mapping).

### No reverse engineering needed (uses what already works)

Keymap
- Search box in the key picker.
- Drag a key onto another to swap.
- Remap several keys in one write (batch with one confirm).
- Presets: "Swap Caps and Ctrl", "Caps as Esc", Mac layout, gaming layer, etc.
- Show a diff between the keyboard and a saved config before loading.
- Config library: list saved configs with names and dates, rename, delete.
- Auto-save a config before every write (rolling backups).
- Highlight changed keys versus stock.
- Export/print a cheat sheet of the Fn layer.
- More legend sets (Nordic variants, German, UK, French…).
- Keyboard shortcut navigation in the picker.

Lighting
- Remember last lighting settings; favourites/presets.
- Live preview animations per effect on the drawn board.
- Colour picker same as Screen's (hex field).
- Schedules: dim at night, off when idle.

Macros
- Import/export macros as JSON.
- Text-to-macro (type a string, generate key events).
- Insert delay / edit timing in bulk (e.g. set all delays to 20 ms).
- Duplicate a macro.
- Show which keys a macro is assigned to.

Screen
- More widgets: date only, CPU/RAM/GPU usage, temperatures, now playing (MPRIS), calendar next event, countdown/timer, Pomodoro, unread mail count, stock/crypto ticker, notification count, Hyprland workspace, network speed, battery of other devices.
- Text: multiple lines, font size, alignment, scrolling marquee (as GIF).
- Clock: 12/24 h, seconds-less styles, analogue face, different fonts.
- Image editing: crop/zoom/position, rotate, dither, brightness/contrast.
- Image library with history of what was sent.
- Animated themes rendered to GIF for a static push.
- Save screen setups as presets.
- Persist the selected mode/theme between launches.
- Weather: more fields (wind, rain chance), forecast pages.

Settings / app
- Profiles: one file holding keymap + lighting + macros + screen, switchable in one click.
- Per-application profiles (watch the focused Hyprland window via IPC and switch).
- Tray icon / Waybar module showing status and Stop.
- Start helper on login (systemd user service) instead of only after closing.
- `nd75` CLI: `nd75 screen clock`, `nd75 light static ff0000`, `nd75 config save` — scriptable from Hyprland binds.
- Auto-reconnect when the keyboard is replugged.
- Dark mode for the app itself.
- Keyboard-only navigation and accessibility pass.
- Packaging: AUR package, Flatpak, release binaries via GitHub Actions.
- First-run check for the udev rule with a one-click install command.
- Logs/diagnostics view (last N HID transactions) for bug reports.
- Translations (Swedish UI).
- Update checker.
- Hardware test checklist mode that walks through each feature safely.
