/**
 * Turn single-channel sensor images into colour previews (pure on RGBA
 * buffers): segmentation class ids → a fixed palette, depth → a warm (near)
 * to cool (far) ramp.
 */

/** Display colours for the optics simulator's class ids (illustrative mask colours). */
export const SEG_COLORS: Record<string, [number, number, number]> = {
  none: [10, 10, 12],
  floor: [58, 49, 39],
  wall: [40, 42, 50],
  bed: [111, 91, 214],
  furniture: [75, 79, 99],
  person: [255, 93, 93],
  robot: [255, 179, 71],
  walker: [87, 209, 201],
};

/** Replace each pixel's class id (red channel) with its class colour. */
export function remapSegmentation(
  data: Uint8ClampedArray,
  classes: readonly { id: number; name: string }[],
): void {
  const lut = new Map<number, [number, number, number]>();
  for (const c of classes) lut.set(c.id, SEG_COLORS[c.name] ?? [128, 128, 128]);
  for (let i = 0; i < data.length; i += 4) {
    const rgb = lut.get(data[i] ?? 0) ?? SEG_COLORS.none ?? [0, 0, 0];
    data[i] = rgb[0];
    data[i + 1] = rgb[1];
    data[i + 2] = rgb[2];
    data[i + 3] = 255;
  }
}

/** Near → far ramp (amber, rose, violet, deep blue); 0 = no surface stays dark. */
const RAMP: [number, number, number][] = [
  [255, 196, 110],
  [240, 110, 120],
  [150, 100, 230],
  [40, 70, 160],
];

export function rampColor(k: number): [number, number, number] {
  const x = Math.min(0.9999, Math.max(0, k)) * (RAMP.length - 1);
  const i = Math.floor(x);
  const f = x - i;
  const a = RAMP[i] ?? [0, 0, 0];
  const b = RAMP[i + 1] ?? a;
  return [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f];
}

/**
 * Colour a depth image whose red channel holds the (8-bit preview of the)
 * range; normalised to the frame's own maximum.
 */
export function remapDepth(data: Uint8ClampedArray): void {
  let max = 1;
  for (let i = 0; i < data.length; i += 4) max = Math.max(max, data[i] ?? 0);
  for (let i = 0; i < data.length; i += 4) {
    const v = data[i] ?? 0;
    const [r, g, b] = v === 0 ? [8, 8, 12] : rampColor(v / max);
    data[i] = r;
    data[i + 1] = g;
    data[i + 2] = b;
    data[i + 3] = 255;
  }
}
