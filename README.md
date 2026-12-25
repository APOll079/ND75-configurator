# ND75-configurator

An app for configuring the Chilkey ND75 (ISO and ANSI) over the USB cable or the 2.4G dongle. Built for Linux; builds on Windows and macOS too, but only Linux has been tried with a real keyboard.

| Tab | |
|---|---|
| Keymap | Remap keys on the base and Fn layers (search, drag to swap), undo, reset the base layer, save and load configs, import a profile from the official configurator |
| Lighting | 19 effects, single colour or rainbow, brightness, speed, direction, per-key colours. Shows what the keyboard is set to when you connect. Live section (USB): effects played from the PC, music (spectrum bars) and screen-colour lighting |
| Macros | Record (also while another window has focus), type text, edit and assign macros; read them back from the keyboard |
| Screen | Show text (scrolling too), weather, a picture or gif, a drawing, the next calendar event or unread mail on the keyboard's screen |
| Settings | Clock, sleep, key debounce, layout, key labels, case colour, a font file of your own |

## 2.4G dongle

Press Fn+R on the keyboard. With no cable in, the app connects through the dongle by itself; "2.4G dongle" on the connect screen does the same. Keymap, macros, lighting, settings and the screen clock are written over the radio, and the music bars work too. Screen pictures and live lighting need the cable.

The radio can't read the keyboard back (the firmware has no such command). Over 2.4G the app shows the copy it saved the last time it read the keyboard over the cable, so connect once with the cable first. Writes over 2.4G update that copy. The keyboard goes to sleep after its sleep setting; press a key to wake it before writing.

## Emulator

The Emulator tab runs keyboard firmware V1.03 on the PC, to try everything without the keyboard: keys, lights and the screen are what the firmware makes of them, and every tab works on it. The firmware isn't included; choose Chilkey's V1.03 updater file or a changed V1.03 image (.bin) to test it before it goes near a keyboard. It can't touch a real keyboard. What you write to it is kept until you press Erase on its tab.

Fn+T, Fn+R and Fn+Q, W or E switch it between cable, 2.4G and Bluetooth, and the app follows it through an emulated dongle. You can pull its cable, drain its battery and switch on problems: key bounce, a stuck or chattering key, a bad radio link, or a write that goes wrong. They are all off to begin with.

Times, currents and other things nobody has measured are guesses, and flashing and the bootloader aren't emulated. The menu pictures exist only in the keyboard's own flash chip, so plain stand-ins are shown.

## Install

Linux: download the tarball from [Releases](https://github.com/APOll079/ND75-configurator/releases), or build it:

Requires [Rust](https://rustup.rs).

```bash
git clone https://github.com/APOll079/ND75-configurator
cd ND75-configurator/desktop
cargo run --release
```

On Linux the app needs access to the keyboard. If it can't find it, the connect screen has an "Install rule" button (asks for your password). Or do it by hand:

```bash
sudo cp 70-nd75.rules /etc/udev/rules.d/ && sudo udevadm control --reload
```

Replug the keyboard, then switch it to USB mode with Fn+T. The same rule file covers the 2.4G dongle.

Windows and macOS: build with `cargo run --release` the same way, no rule needed. They compile and pass the tests, but haven't been tried on real machines.

To add it to your app launcher, from `desktop/`:

```bash
cargo install --path nd75-app && install -Dm644 nd75.desktop ~/.local/share/applications/nd75.desktop
```

This puts `nd75` in `~/.cargo/bin`, which must be on your `PATH`.

## Safety

- The app never flashes firmware.
- Changing or swapping keys writes at once. The app first backs the keymap up and checks the keyboard hasn't changed since the last read, then reads the layer back and shows the old and new bytes. Undo restores the previous layer. Loading a config and resetting the base layer ask first.
- Writing macros replaces all macros on the keyboard; the keys that play them follow. "Read from keyboard" loads what is on it first, and the app caps a write at the size that is safe.
- Every write over the cable is read back, and done again if it didn't arrive whole. If a cut cable leaves a key layer damaged, Keymap says so and can reset it or restore the last backup.
- Keys set to "Run on this PC" need a small helper. The app starts it, also at login, once such a key exists (Linux only).
- Save config writes both layers to `~/Documents/ND75 configs/`.

## Development

```
desktop/nd75-protocol/       HID protocol and a fake keyboard for tests
desktop/nd75-data/           Layouts, key labels, key list
desktop/nd75-emu/            Emulator for the firmware
desktop/nd75-app/            The app
docs/ND75_PROTOCOL_SPEC.md   Protocol reference
docs/FIRMWARE_NOTES.md       What was decoded from the firmware and the Windows driver
docs/FIRMWARE_MAP.md         Function-level map of firmware V1.03
```

```bash
cd desktop
cargo test
ND75_FAKE=1 cargo run   # run against a fake keyboard
```

## License

MIT. Fonts: IBM Plex, SIL Open Font License.

Forked from [cbrwe/control-room](https://github.com/cbrwe/control-room) by HVW8 Labs.
