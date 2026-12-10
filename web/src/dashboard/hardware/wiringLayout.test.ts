import { describe, expect, it } from 'vitest';
import type { WiringView } from '@/data/contract';
import { estimateWidth } from '@/ui/hooks/useTextWidth';
import { BOX_H, LABEL_FONT, LINE_H, PAD_Y, PER_ROW, layoutWiring, wrapLabel } from './wiringLayout';

const node = (id: string, kind: string, label = id) => ({ id, label, part: id, kind });

const view: WiringView = {
  nodes: [
    node('battery', 'power'),
    node('main', 'compute'),
    node('safety', 'safety'),
    ...Array.from({ length: 7 }, (_, i) => node(`s${i}`, 'sensor')),
    node('drivers', 'actuator'),
  ],
  links: [],
  rules: [],
};

/** 5 px a character: a width the tests can count. */
const fiveEach = (text: string) => text.length * 5;

describe('layoutWiring', () => {
  it('stacks supply, computers, inputs, outputs', () => {
    const { nodes } = layoutWiring(view, 326, estimateWidth(LABEL_FONT));
    const y = (id: string) => nodes.find((n) => n.id === id)!.y;
    expect(y('battery')).toBeLessThan(y('main'));
    expect(y('main')).toBe(y('safety'));
    expect(y('main')).toBeLessThan(y('s0'));
    expect(y('s6')).toBeLessThan(y('drivers'));
  });

  it('wraps a band onto another row past PER_ROW boxes', () => {
    const { nodes } = layoutWiring(view, 326, estimateWidth(LABEL_FONT));
    const sensorRows = new Set(nodes.filter((n) => n.kind === 'sensor').map((n) => n.y));
    expect(sensorRows.size).toBe(Math.ceil(7 / PER_ROW));
  });

  it('makes a row as tall as its longest label, two lines at least', () => {
    const long = node('ser', 'compute', 'Camera serializer for the head unit on the neck');
    const { nodes, height } = layoutWiring(
      { ...view, nodes: [node('bms', 'power'), long, node('main', 'compute')] },
      326,
      fiveEach,
    );
    const [bms, ser, main] = ['bms', 'ser', 'main'].map((id) => nodes.find((n) => n.id === id)!);
    expect(bms!.h).toBe(BOX_H);
    expect(ser!.lines.length).toBeGreaterThan(2);
    expect(ser!.h).toBe(ser!.lines.length * LINE_H + 2 * PAD_Y);
    expect(main!.h).toBe(ser!.h);
    expect(height).toBe(bms!.h + 22 + ser!.h);
  });
});

describe('wrapLabel', () => {
  it('keeps the full name, a line as many words as fit', () => {
    const label = 'Camera deserializer (bay)';
    expect(wrapLabel(label, 100, fiveEach)).toEqual(['Camera deserializer', '(bay)']);
    expect(wrapLabel(label, 90, fiveEach)).toEqual(['Camera', 'deserializer (bay)']);
    expect(wrapLabel(label, 200, fiveEach)).toEqual([label]);
  });

  it('keeps a word of one or two characters with the word before it', () => {
    expect(wrapLabel('Cliff ToF × 4', 40, fiveEach)).toEqual(['Cliff', 'ToF × 4']);
    expect(wrapLabel('Battery packs A + B', 60, fiveEach)).toEqual(['Battery', 'packs A + B']);
    expect(wrapLabel('DC-DC 5 V', 20, fiveEach)).toEqual(['DC-DC 5 V']);
  });

  it('puts a word wider than the room alone on its line', () => {
    expect(wrapLabel('Head deserializer unit', 30, fiveEach)).toEqual([
      'Head',
      'deserializer',
      'unit',
    ]);
  });
});
