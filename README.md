# control-room-iso

Tools for the **Chilkey ND75 ISO** that don't need the official configurator:

- **`desktop/`: a native Linux app in Rust** (keymap, lighting, macros, the
  keyboard's screen, settings). This is the main one. See
  [desktop/README.md](desktop/README.md).
- **`packages/web/`**: the original browser app (WebHID), with an ISO view and
  safe single-key remapping added.

Nothing here flashes firmware. Every keymap write shows the bytes first, is
checked against a fresh read, and is read back afterwards.

A fork of [cbrwe/control-room](https://github.com/cbrwe/control-room) (MIT),
which reverse-engineered the protocol from Chilkey's web configurator; this
fork adds the ISO layout, the Rust app, and macros, mouse scroll and lighting
details taken from the official configurator's code.

## Quick start (desktop app)

```bash
cd desktop
sudo cp 70-nd75.rules /etc/udev/rules.d/ && sudo udevadm control --reload
cargo run --release
```

Plug the keyboard in by cable and switch it to USB mode (Fn+T).
`ND75_FAKE=1 cargo run --release` runs against a pretend keyboard.

## Repo layout

```
desktop/                Native Rust app (egui + hidapi). See desktop/README.md.
packages/protocol/      TypeScript HID protocol (used by the web app).
packages/web/           Browser app (React + WebHID).
docs/ND75_PROTOCOL_SPEC.md   Byte-level protocol reference.
```

## Web app

```bash
pnpm install
pnpm -F @control-room/protocol test
pnpm -F @control-room/protocol build
```

## Web app: ISO layout

The web app draws the ISO board by default, with Swedish key labels; both can be changed under
**Settings** (saved in the browser). ISO draws ISO Enter, the ISO key next to Enter
(slot 6.11, as numbered by the official configurator) and a split left Shift. The key left of Z has
no slot in the official configurator's data; the firmware sends KEY_102ND (`<` `>`) for it, so it is
drawn dashed and can't be read or remapped. While ISO is selected, the Actions tab's writes are
disabled, because they push a full ANSI base map.

### Changing a key

Click a key and pick what it should do (the keymap is read from the keyboard first if needed). Before
anything is written, the app shows the slot's 4 bytes before and after. On **Write to keyboard** it:

1. reads the layer again and stops if it changed since your last read,
2. changes only that slot's 4 bytes in the raw layer (bytes the app doesn't understand, such as FN
   layer lighting or Bluetooth functions, are written back unchanged),
3. writes the layer, reads it back and compares.

**Undo** writes the layer back to how it was. **Save backup** downloads both layers as JSON
in the official export's shape. Writes go through the configurator's keymap command only; nothing
is flashed. Not yet tested on real hardware.

What a key can become: letters, numbers, all symbol keys (including the two ISO keys, with Swedish
legends), editing and navigation keys, F1–F24, modifiers (stored as a modifier byte, like the
official tool stores AltGr), numpad, media, browser/app keys, mouse buttons, an empty slot, and
combos (Ctrl/Shift/Alt/Win/AltGr held with a key, e.g. Ctrl+C). Left out on purpose: Power, Sleep
and Wake (unconfirmed wire format), FN-layer functions such as Bluetooth and RGB controls (unknown
wire format), and the Fn key itself (it can't be changed, so you can't lock yourself out of the FN
layer).

WebHID needs a Chromium-based browser. On Linux, Chromium also needs read/write access to the
keyboard's `hidraw` nodes (usually a udev rule for vendor `36b5`, product `2ba7`).

## License

MIT. See `LICENSE`.

## Acknowledgments

The original Control Room is by HVW8 Labs. Its protocol work was made possible by Chilkey shipping their official web configurator with Chinese debug log strings intact, which acted as a free Rosetta Stone for every command.
