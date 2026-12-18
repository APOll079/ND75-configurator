# ND75-configurator

A native Linux app for the **Chilkey ND75**, ISO and ANSI (pick yours under
Settings → Layout), written in Rust, so you don't need the official web
configurator. It talks to the keyboard over USB with
[hidapi](https://crates.io/crates/hidapi) and draws its window with
[egui](https://github.com/emilk/egui); no browser needed.

Nothing here flashes firmware. Every keymap write shows the bytes first, is
checked against a fresh read, and is read back afterwards.

| Tab | What it does |
|---|---|
| Keymap | Change any key on the base or Fn layer, with the bytes shown before each write; Undo; reset the base layer; save and load configs |
| Lighting | The 19 effects under their official names, single colour or rainbow, brightness, speed, direction |
| Macros | Record key presses, edit steps and delays, pick a run mode, write them; then put a macro on a key in Keymap |
| Screen | Clock, text, weather or a picture (GIFs too) on the keyboard's screen, in 21 colour themes; can keep the clock or weather updated, also after the window is closed |
| Settings | Clock, Windows/Mac mode, sleep timers, Windows key lock; layout, key labels and case colour (Pure White, Jet Black, Mountain Blue, Elegant Purple) |

## Quick start

You need Rust (https://rustup.rs). Nothing else: the Linux USB backend is pure Rust.

```bash
git clone https://github.com/APOll079/ND75-configurator
cd ND75-configurator/desktop
sudo cp 70-nd75.rules /etc/udev/rules.d/ && sudo udevadm control --reload
cargo run --release
```

The udev rule gives your user permission to open the keyboard; unplug and
replug it afterwards. The keyboard must be plugged in by cable and switched to
USB mode with Fn+T.

To look around without a keyboard, use "Try without a keyboard" on the connect
screen, or:

```bash
ND75_FAKE=1 cargo run --release
```

### In your app launcher

For rofi, wofi, fuzzel and the like, from `desktop/`:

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
  `~/Documents/ND75 configs/` (or `~/ND75 configs/`); "Load config" writes one
  back after showing how many keys change on each layer. Old backup files load
  too.

## Screen updates after closing

With "Keep it up to date" ticked for the clock or weather, closing the window
starts `nd75 --background`, a helper without a window that keeps sending the
clock every minute (weather every 15 minutes). Opening the app stops it and
carries on. To stop it without opening the app:

```bash
pkill -f "nd75 --background"
```

The weather comes from Open-Meteo (no key needed); type a town to look it up.

## Repo layout

```
desktop/                     The app, a Rust workspace:
  nd75-protocol/             The HID protocol, plus a pretend keyboard (fake.rs) for tests
  nd75-data/                 Layouts (ISO and ANSI), Swedish/US key labels, the key list, Fn built-ins
  nd75-app/                  The window (nd75 binary)
docs/ND75_PROTOCOL_SPEC.md   Byte-level protocol reference.
```

## Tests

```bash
cd desktop
cargo test
```

The tests port upstream's protocol and layout tests, and run the app's write
path against the pretend keyboard: one slot changes, undo restores it, and a
stale read is refused.

## License

MIT. See `LICENSE`. Fonts: IBM Plex Sans and Mono, SIL Open Font License
(`desktop/nd75-app/assets/fonts/OFL.txt`).

## Acknowledgments

A fork of [cbrwe/control-room](https://github.com/cbrwe/control-room) by HVW8
Labs, which reverse-engineered the ND75 protocol from Chilkey's web
configurator. This fork replaces its web app with the Rust app, adds the ISO
layout next to ANSI, and takes macros, mouse scroll and lighting details from
the official configurator's code.
