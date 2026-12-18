# ND75 desktop app (Rust)

A native app for the Chilkey ND75 with Keymap, Lighting, Screen and Settings
tabs, like the web app in `packages/web` but without a browser or WebHID. It talks to the
keyboard over USB with [hidapi](https://crates.io/crates/hidapi) and draws its
window with [egui](https://github.com/emilk/egui).

| Crate | What it is |
|---|---|
| `nd75-protocol` | The HID protocol, ported from `packages/protocol`, plus a pretend keyboard (`fake.rs`) for tests |
| `nd75-data` | Layouts (ISO and ANSI), Swedish/US key labels, the key list and the Fn built-ins, ported from `packages/web/src/lib` |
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
- "Save config" writes both layers' raw bytes as JSON to
  `~/Documents/ND75 configs/` (or `~/ND75 configs/`); "Load config" writes one back
  after showing how many keys change on each layer. Old backup files load too.

## Tests

```bash
cargo test
```

The tests port the protocol and layout tests from the TypeScript packages.
They also run the app's write path against the pretend keyboard: one slot
changes, undo restores it, and a stale read is refused.

The Screen tab's weather comes from Open-Meteo (no key needed); type a town
to look it up.

Fonts: IBM Plex Sans and Mono, SIL Open Font License (`nd75-app/assets/fonts/OFL.txt`).
