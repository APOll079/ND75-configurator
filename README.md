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
  desktop/      (planned) Tauri 2 wrapper for Mac and Windows.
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

The Keymap tab has an **ANSI / ISO** switch (saved in the browser). ISO draws ISO Enter, the ISO key
next to Enter (slot 6.11, as numbered by the official configurator) and a split left Shift. The key
left of Z has no slot in the official configurator's data; the firmware sends KEY_102ND (`<` `>`) for
it, so it is drawn dashed and can't be read or remapped. The ISO view is read-only: **Read from
device** reads both layers, and clicking a key shows its base and FN bindings. While ISO is
selected, Quick Actions writes are disabled, because they push a full ANSI base map.

WebHID needs a Chromium-based browser. On Linux, Chromium also needs read/write access to the
keyboard's `hidraw` nodes (usually a udev rule for vendor `36b5`, product `2ba7`).

## License

MIT. See `LICENSE`.

## Acknowledgments

Built by HVW8 Labs. The protocol work was made possible by Chilkey shipping their official web configurator with Chinese debug log strings intact, which acted as a free Rosetta Stone for every command.
