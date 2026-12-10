import type { Furniture } from '@/data/contract';
import { toScene, yawToScene } from '@/scene/coords';
import { useMaterials } from '@/scene/materials/materialsContext';
import { Block, Post, SoftBlock } from '@/scene/parts/primitives';

export interface RadarBedProps {
  bed: Furniture;
  /** +1 when the head end is at local +x, −1 at local −x. */
  headSign: 1 | -1;
}

/** A calm, simplified hospital bed at its recorded place and size: frame, mattress, headboard. */
export function RadarBed({ bed, headSign }: RadarBedProps) {
  const m = useMaterials();
  const [w, d, h] = bed.sizeM;
  const frameTop = h * 0.62;
  const mattress = h - frameTop;
  const legX = w / 2 - 0.08;
  const legY = d / 2 - 0.08;
  return (
    <group position={toScene(bed.position, 0)} rotation={[0, yawToScene(bed.yawRad), 0]}>
      {[-1, 1].flatMap((sx) =>
        [-1, 1].map((sy) => (
          <Post
            key={`${sx}${sy}`}
            at={[sx * legX, sy * legY]}
            z0={0}
            z1={frameTop - 0.08}
            radius={0.025}
            material={m.darkMetal}
          />
        )),
      )}
      <Block at={[0, 0, frameTop - 0.05]} size={[w - 0.02, d - 0.02, 0.1]} material={m.oak} />
      <SoftBlock
        at={[0, 0, frameTop + mattress / 2]}
        size={[w - 0.06, d - 0.06, mattress]}
        radius={0.05}
        material={m.linen}
      />
      <SoftBlock
        at={[headSign * (w / 2 - 0.22), 0, h + 0.05]}
        size={[0.32, d * 0.62, 0.1]}
        radius={0.045}
        material={m.offWhite}
      />
      <SoftBlock
        at={[-headSign * (w / 2 - 0.25), 0, h + 0.02]}
        size={[0.42, d - 0.04, 0.05]}
        radius={0.02}
        material={m.blanket}
      />
      <Block
        at={[headSign * (w / 2 - 0.02), 0, h * 0.95]}
        size={[0.04, d, h * 0.9]}
        material={m.oak}
      />
      <Block
        at={[-headSign * (w / 2 - 0.02), 0, h * 0.8]}
        size={[0.04, d, h * 0.6]}
        material={m.oak}
      />
    </group>
  );
}
