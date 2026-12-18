# ND75 desktop app (Rust)

A native Linux app for the Chilkey ND75, ISO and ANSI (pick yours under
Settings → Layout). It talks to the keyboard over USB with
[hidapi](https://crates.io/crates/hidapi) and draws its window with
[egui](https://github.com/emilk/egui); no browser needed.

| Tab | What it does |
|---|---|
| Keymap | Change any key on the base or Fn layer, with the bytes shown before each write; Undo; reset the base layer; save and load configs |
| Lighting | The 19 effects under their official names, single colour or rainbow, brightness, speed, direction |
| Macros | Record key presses, edit steps and delays, pick a run mode, write them; then put a macro on a key in Keymap |
| Screen | Clock, text, weather or a picture (GIFs too) on the keyboard's screen, in 21 colour themes; can keep the clock or weather updated, also after the window is closed |
| Settings | Clock, Windows/Mac mode, sleep timers, Windows key lock; layout, key labels and case colour (Pure White, Jet Black, Mountain Blue, Elegant Purple) |

| Crate | What it is |
|---|---|
| `nd75-protocol` | The HID protocol, ported from upstream's TypeScript, plus a pretend keyboard (`fake.rs`) for tests |
| `nd75-data` | Layouts (ISO and ANSI), Swedish/US key labels, the key list and the Fn built-ins, ported from upstream's web app |
| `nd75-app` | The window (`nd75` binary) |

## Build and run

You need Rust (https://rustup.rs). Nothing else: the Linux USB backend is pure Rust.

```bash
cd desktop
cargo run --release
```

To look around without a keyboard:

```bash
ND75_FAKE=1 cargo run --release
```

The connect screen also has "Try without a keyboard".

## Linux setup

The keyboard must be plugged in by cable and switched to USB mode. Your user
needs permission to open it, which the udev rule gives:

```bash
sudo cp 70-nd75.rules /etc/udev/rules.d/ && sudo udevadm control --reload
```

Then unplug and replug the keyboard.

To get it in your app launcher (rofi, wofi, fuzzel…):

```bash
cargo install --path nd75-app && install -Dm644 nd75.desktop ~/.local/share/applications/nd75.desktop
```

`cargo install` puts `nd75` in `~/.cargo/bin`, which needs to be on your `PATH`.
Runs on Wayland (Hyprland, Sway, GNOME, KDE) and X11.

## Safety

- Nothing in this app flashes firmware.
- A key change writes one 4-byte slot. Before writing, the app reads the layer
  again and stops if the keyboard changed since you last read it. After
  writing, it reads back to check, and Undo restores the layer.
- "Reset base layer" on the Keymap tab uses the same path: it lists every
  slot it will change, with old and new bytes, before writing, and can be
  undone. Keys stored as 00 00 00 00 (firmware default) and the Fn key are
  left alone.
- Macros are written the way the official configurator writes them, and
  replace every macro on the keyboard (it can't send them back, so the app
  keeps the list).
- "Save config" writes both layers' raw bytes as JSON to
  `~/Documents/ND75 configs/` (or `~/ND75 configs/`); "Load config" writes one back
  after showing how many keys change on each layer. Old backup files load too.

## Tests

```bash
cargo test
```

The tests port the protocol and layout tests from upstream's TypeScript packages.
They also run the app's write path against the pretend keyboard: one slot
changes, undo restores it, and a stale read is refused.

## Screen updates after closing

With "Keep it up to date" ticked for the clock or weather, closing the window
starts `nd75 --background`, a helper without a window that keeps sending the
clock every minute (weather every 15 minutes). Opening the app stops it and
carries on. To stop it without opening the app: `pkill -f "nd75 --background"`.

The Screen tab's weather comes from Open-Meteo (no key needed); type a town
to look it up.

Fonts: IBM Plex Sans and Mono, SIL Open Font License (`nd75-app/assets/fonts/OFL.txt`).
