import { hashString, seededRandom } from '@/lib/random';
import type { Vec3 } from '@/lib/vec';

export interface Leaf {
  readonly at: Vec3;
  readonly stem: Vec3;
  readonly size: number;
  readonly dark: boolean;
}

/** Deterministic leaf cluster: stems fan out from the pot, leaves cluster toward the top. */
export function plantLeaves(seed: string, w: number, h: number, count = 16): Leaf[] {
  const rand = seededRandom(hashString(seed));
  const potTop = Math.min(0.34, h * 0.3);
  return Array.from({ length: count }, (_, i) => {
    const a = (i / count) * Math.PI * 2 + rand() * 0.8;
    const r = (0.25 + rand() * 0.75) * w * 0.48;
    const z = potTop + (0.35 + rand() * 0.65) * (h - potTop - 0.08);
    return {
      at: [Math.cos(a) * r, Math.sin(a) * r, z],
      stem: [Math.cos(a) * r * 0.3, Math.sin(a) * r * 0.3, potTop],
      size: 0.05 + rand() * 0.06,
      dark: rand() > 0.55,
    };
  });
}
