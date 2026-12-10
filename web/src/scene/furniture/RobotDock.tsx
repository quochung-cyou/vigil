import { useMaterials } from '@/scene/materials/materialsContext';
import { Ball, Block, SoftBlock } from '@/scene/parts/primitives';
import type { ModelProps } from './modelProps';

/** Wall-mounted charging dock: shell back, floor plate, two contacts and a status LED. */
export function RobotDock({ w, d, h }: ModelProps) {
  const m = useMaterials();
  const back = d / 2;
  return (
    <group>
      <SoftBlock
        at={[0, back - 0.035, h / 2]}
        size={[w, 0.07, h]}
        radius={0.02}
        material={m.robotShell}
      />
      <SoftBlock
        at={[0, -0.01, 0.007]}
        size={[w * 0.92, d, 0.014]}
        radius={0.006}
        material={m.darkMetal}
      />
      {[-1, 1].map((sx) => (
        <Block
          key={sx}
          at={[sx * w * 0.18, back - 0.072, h * 0.42]}
          size={[0.035, 0.008, 0.02]}
          material={m.chrome}
        />
      ))}
      <Ball at={[0, back - 0.07, h * 0.78]} radius={0.008} material={m.dockLed} cast={false} />
    </group>
  );
}
