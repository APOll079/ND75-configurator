# ND75-configurator

A native Linux app for the **Chilkey ND75**, ISO and ANSI, written in Rust, so
you don't need the official web configurator. Keymap, lighting, macros, the keyboard's
screen and settings. See [desktop/README.md](desktop/README.md) for what each
tab does.

Nothing here flashes firmware. Every keymap write shows the bytes first, is
checked against a fresh read, and is read back afterwards.

## Quick start

```bash
git clone https://github.com/APOll079/ND75-configurator
cd ND75-configurator/desktop
sudo cp 70-nd75.rules /etc/udev/rules.d/ && sudo udevadm control --reload
cargo run --release
```

Plug the keyboard in by cable (replug it after adding the udev rule) and switch
it to USB mode with Fn+T.
`ND75_FAKE=1 cargo run --release` runs against a pretend keyboard.

## Repo layout

```
desktop/                     The app (Rust workspace: protocol, layouts, egui window).
docs/ND75_PROTOCOL_SPEC.md   Byte-level protocol reference.
```

## License

MIT. See `LICENSE`.

## Acknowledgments

A fork of [cbrwe/control-room](https://github.com/cbrwe/control-room) by HVW8
Labs, which reverse-engineered the ND75 protocol from Chilkey's web
configurator. This fork replaces its web app with the Rust app, adds the ISO
layout next to ANSI, and takes macros, mouse scroll and lighting details from the official
configurator's code.
