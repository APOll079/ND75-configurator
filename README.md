# CONTROL ROOM

A control app for the Chilkey ND75 mechanical keyboard. Mac, Windows, Web.

CONTROL ROOM replaces Chilkey's broken official "web driver" with a proper cross-platform tool. It remaps keys, controls RGB, uploads images to the LCD, and turns the screen into a live widget surface for clock, weather, and custom text.

## Why

The ND75 ships great hardware crippled by bad software. The official configurator is Windows-only as a native app, has a web version that doesn't work on macOS for many users, treats the LCD like a battery indicator, and has features that silently fail (the "Time Correction" button has never worked). CONTROL ROOM fixes all of that and gives the community a real tool for this hardware.

## Status

Early development. The protocol has been fully reverse-engineered from Chilkey's official web bundle (see `docs/ND75_PROTOCOL_SPEC.md`). The `protocol` package is the foundation everything else builds on.

## Repo layout

```
packages/
  protocol/     Pure TypeScript HID protocol implementation. No UI, no platform.
  ui/           (planned) Shared React component library.
  web/          (planned) Browser app, deploys to Vercel.
desktop/        Native Rust app (egui + hidapi): keymap, lighting, settings.
                See desktop/README.md.
docs/
  ND75_PROTOCOL_SPEC.md   Complete byte-level protocol reference.
```

## Hacking

```bash
pnpm install
pnpm -F @control-room/protocol test
pnpm -F @control-room/protocol build
```

## ISO layout (ND75 ISO)

The app draws the ISO board by default, with Swedish key labels; both can be changed under
**Settings → This app** (saved in the browser). ISO draws ISO Enter, the ISO key next to Enter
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

Built by HVW8 Labs. The protocol work was made possible by Chilkey shipping their official web configurator with Chinese debug log strings intact, which acted as a free Rosetta Stone for every command.
