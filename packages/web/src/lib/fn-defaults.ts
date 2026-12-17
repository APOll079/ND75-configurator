/**
 * What the ND75's Fn layer does by default, from the official configurator's
 * Fn-layer data (nd75-layout-fn.json): keys whose Fn function differs from
 * the base layer. The keyboard stores these slots as 00 00 00 00 ("firmware
 * default"), so the function itself can't be read or written back.
 *
 * These slots are locked on the Fn layer here, as in the official tool:
 * writing a normal key over BT1 would lose that Bluetooth shortcut, and there
 * is no known way to restore it from this app.
 */

const slot = (page: number, pageNumber: number) => page * 16 + pageNumber;

/** `cap` fits on a 1u key; `name` is for text. */
export const FN_DEFAULTS: Readonly<Record<number, { cap: string; name: string }>> = {
  [slot(0, 1)]: { cap: 'Reset', name: 'Reset' },
  [slot(2, 6)]: { cap: 'BT1', name: 'Bluetooth 1' },
  [slot(2, 7)]: { cap: 'BT2', name: 'Bluetooth 2' },
  [slot(2, 8)]: { cap: 'BT3', name: 'Bluetooth 3' },
  [slot(2, 9)]: { cap: 'BT4', name: 'Bluetooth 4' },
  [slot(2, 10)]: { cap: 'BT5', name: 'Bluetooth 5' },
  [slot(7, 6)]: { cap: 'Effect', name: 'RGB effect' },
  [slot(7, 9)]: { cap: 'Colour', name: 'RGB colour' },
  [slot(6, 5)]: { cap: 'Bright +', name: 'brightness up' },
  [slot(6, 4)]: { cap: 'Bright −', name: 'brightness down' },
  [slot(6, 3)]: { cap: 'Speed +', name: 'effect speed up' },
  [slot(6, 6)]: { cap: 'Speed −', name: 'effect speed down' },
};

/**
 * Also locked on the Fn layer: the official configurator locks X (slot 4.11)
 * there too, though its data gives no Fn label for it.
 */
export const FN_LOCKED: ReadonlySet<number> = new Set([
  ...Object.keys(FN_DEFAULTS).map(Number),
  slot(4, 11),
]);
