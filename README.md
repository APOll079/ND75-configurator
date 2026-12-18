# ND75-configurator

A Linux app for configuring the Chilkey ND75 (ISO and ANSI) over USB.

| Tab | |
|---|---|
| Keymap | Remap keys on the base and Fn layers, undo, reset the base layer, save and load configs |
| Lighting | 19 effects, single colour or rainbow, brightness, speed, direction |
| Macros | Record, edit and assign macros |
| Screen | Show a clock, text, weather or a picture (GIFs too) on the keyboard's screen |
| Settings | Clock, Windows/Mac mode, sleep timers, Windows key lock, layout, key labels, case colour |

## Install

Requires [Rust](https://rustup.rs).

```bash
git clone https://github.com/APOll079/ND75-configurator
cd ND75-configurator/desktop
sudo cp 70-nd75.rules /etc/udev/rules.d/ && sudo udevadm control --reload
cargo run --release
```

Replug the keyboard after adding the udev rule, then switch it to USB mode with Fn+T.

To add it to your app launcher, from `desktop/`:

```bash
cargo install --path nd75-app && install -Dm644 nd75.desktop ~/.local/share/applications/nd75.desktop
```

This puts `nd75` in `~/.cargo/bin`, which must be on your `PATH`.

## Safety

- The app never flashes firmware.
- Before a keymap write, the app shows the bytes that will change and checks the keyboard hasn't changed since the last read. After writing, it reads the layer back. Undo restores the previous layer.
- Writing macros replaces all macros on the keyboard. The keyboard can't send them back, so the app keeps its own copy.
- Save config writes both layers to `~/Documents/ND75 configs/`.

## Screen updates

"Keep it up to date" keeps running after the window closes. To stop it:

```bash
pkill -f "nd75 --background"
```

## Development

```
desktop/nd75-protocol/       HID protocol and a fake keyboard for tests
desktop/nd75-data/           Layouts, key labels, key list
desktop/nd75-app/            The app
docs/ND75_PROTOCOL_SPEC.md   Protocol reference
```

```bash
cd desktop
cargo test
ND75_FAKE=1 cargo run   # run against a fake keyboard
```

## License

MIT. Fonts: IBM Plex, SIL Open Font License.

Forked from [cbrwe/control-room](https://github.com/cbrwe/control-room) by HVW8 Labs.
