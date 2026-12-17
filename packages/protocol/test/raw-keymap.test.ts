import { describe, expect, it } from 'vitest';
import {
  KEYMAP_PACKET_COUNT,
  PACKET_SIZE,
  changedSlots,
  encodeBinding,
  key,
  patchSlot,
  rawLayerProblems,
  readSlotBytes,
  Modifier,
  consumer,
  CONSUMER,
} from '../src/index.js';

function layer(): Uint8Array[] {
  const p = Array.from({ length: KEYMAP_PACKET_COUNT }, () => new Uint8Array(PACKET_SIZE));
  p[8]![62] = 0xaa;
  p[8]![63] = 0x55;
  return p;
}

describe('raw keymap editing', () => {
  it('encodes bindings the way the official export stores them', () => {
    expect(encodeBinding(key(0, Modifier.AltR))).toEqual([0x02, 0x40, 0x00, 0x00]);
    expect(encodeBinding(key(0x33))).toEqual([0x02, 0x00, 0x33, 0x00]);
    expect(encodeBinding(key(0x06, Modifier.CtrlL))).toEqual([0x02, 0x01, 0x06, 0x00]);
    expect(encodeBinding(consumer(CONSUMER.VolumeUp))).toEqual([0x03, 0xe9, 0x00, 0x00]);
  });

  it('changes exactly one slot and keeps unknown bytes intact', () => {
    const before = layer();
    // Bytes the decoder doesn't understand (e.g. an FN-layer function).
    before[2]!.set([0x09, 0x07, 0x05, 0x01], 8); // slot 34
    before[6]!.set([0x02, 0x00, 0x32, 0x00], 44); // slot 107
    const after = patchSlot(before, 107, [0x02, 0x00, 0x33, 0x00]);
    expect(changedSlots(before, after)).toEqual([107]);
    expect(readSlotBytes(after, 107)).toEqual([0x02, 0x00, 0x33, 0x00]);
    expect(readSlotBytes(after, 34)).toEqual([0x09, 0x07, 0x05, 0x01]);
    expect(after[8]![62]).toBe(0xaa);
    expect(readSlotBytes(before, 107)).toEqual([0x02, 0x00, 0x32, 0x00]); // input untouched
  });

  it('refuses the terminator slot and out-of-range slots', () => {
    expect(() => patchSlot(layer(), 143, [0, 0, 0, 0])).toThrow(/terminator/);
    expect(() => patchSlot(layer(), 144, [0, 0, 0, 0])).toThrow(/outside/);
  });

  it('flags layers that are unsafe to write back', () => {
    expect(rawLayerProblems(layer())).toEqual([]);
    const noTerm = layer();
    noTerm[8]![63] = 0;
    expect(rawLayerProblems(noTerm)).toEqual(['the last packet has no 0xAA 0x55 terminator']);
    expect(rawLayerProblems(layer().slice(0, 8))[0]).toMatch(/expected 9 packets/);
  });
});
