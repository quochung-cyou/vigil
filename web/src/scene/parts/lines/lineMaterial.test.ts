import { AdditiveBlending, NormalBlending } from 'three';
import { LineMaterial } from 'three-stdlib';
import { describe, expect, it } from 'vitest';
import { applyLineStyle } from './lineMaterial';

describe('applyLineStyle', () => {
  it('sets every style field', () => {
    const m = new LineMaterial();
    applyLineStyle(m, {
      color: '#ff0000',
      lineWidth: 2.5,
      opacity: 0.4,
      transparent: true,
      toneMapped: false,
      dashed: true,
      dashSize: 0.08,
      gapSize: 0.06,
      depthWrite: false,
      blending: AdditiveBlending,
    });
    expect(m.color.getHexString()).toBe('ff0000');
    expect(m.linewidth).toBe(2.5);
    expect(m.opacity).toBe(0.4);
    expect(m.transparent).toBe(true);
    expect(m.toneMapped).toBe(false);
    expect(m.dashed).toBe(true);
    expect(m.dashSize).toBe(0.08);
    expect(m.depthWrite).toBe(false);
    expect(m.blending).toBe(AdditiveBlending);
  });

  it('defaults to an opaque, tone-mapped, solid white line', () => {
    const m = new LineMaterial();
    applyLineStyle(m, {});
    expect(m.color.getHexString()).toBe('ffffff');
    expect(m.transparent).toBe(false);
    expect(m.toneMapped).toBe(true);
    expect(m.dashed).toBe(false);
    expect(m.blending).toBe(NormalBlending);
  });

  it('restyling with the same style does not ask for a recompile', () => {
    const m = new LineMaterial();
    const style = { color: '#00ff00', lineWidth: 1, opacity: 0.5, transparent: true, dashed: true };
    applyLineStyle(m, style);
    const version = m.version;
    applyLineStyle(m, style);
    applyLineStyle(m, { ...style, color: '#0000ff', opacity: 0.9, lineWidth: 3 });
    expect(m.version).toBe(version);
  });

  it('only a change of dashed asks for a recompile', () => {
    const m = new LineMaterial();
    applyLineStyle(m, { dashed: false });
    const version = m.version;
    applyLineStyle(m, { dashed: true });
    expect(m.version).toBe(version + 1);
  });
});
