/** The telescoping neck: three nested tubes that slide out with `neckM`. */
import { useFrame } from '@react-three/fiber';
import { useRef } from 'react';
import type { Group, Mesh } from 'three';
import { formatNumber } from '@/lib/format';
import { UNIT_CYLINDER } from '@/scene/materials/geometries';
import { useMaterials } from '@/scene/materials/materialsContext';
import { PartLabel } from './PartLabel';
import type { RobotPartProps } from './robotFrame';
import { NECK_TUBE_RADII, neckTubes } from './robotDimensions';

export function RobotNeck({ dims, frame, labels }: RobotPartProps) {
  const m = useMaterials();
  const tubes = useRef<(Mesh | null)[]>([]);
  const label = useRef<Group>(null);

  useFrame(() => {
    const { pose, offsets } = frame.current;
    const layout = neckTubes(dims, pose?.neckM ?? dims.neckMin);
    NECK_TUBE_RADII.forEach((_, i) => {
      const mesh = tubes.current[i];
      if (!mesh) return;
      const tube = layout[i];
      mesh.visible = tube !== undefined;
      if (!tube) return;
      mesh.position.y = (tube.bottom + tube.top) / 2 + offsets.neck[i as 0 | 1 | 2];
      mesh.scale.set(tube.radius, tube.top - tube.bottom, tube.radius);
    });
    if (label.current) {
      const middle = layout[1];
      label.current.visible = middle !== undefined;
      if (middle) label.current.position.y = (middle.bottom + middle.top) / 2 + offsets.neck[1];
    }
  });

  return (
    <group>
      {NECK_TUBE_RADII.map((fraction, i) => (
        <mesh
          key={fraction}
          ref={(el) => {
            tubes.current[i] = el;
          }}
          geometry={UNIT_CYLINDER}
          material={i === 0 ? m.robotShell : m.robotNeck}
          castShadow
          visible={false}
        />
      ))}
      <group ref={label}>
        <PartLabel
          at={[0, 0, -dims.head.radius * 0.6]}
          title="Telescoping neck"
          detail={`${formatNumber(dims.neckMin * 1000, 0)}–${formatNumber(dims.neckMax * 1000, 0)} mm`}
          visible={labels}
        />
      </group>
    </group>
  );
}
