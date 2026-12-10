/** One drive wheel (tyre + hub) under the base; slides sideways in the exploded view. */
import { useFrame } from '@react-three/fiber';
import { useRef } from 'react';
import type { Group } from 'three';
import { formatNumber } from '@/lib/format';
import { useMaterials } from '@/scene/materials/materialsContext';
import { Wheel } from '@/scene/parts/primitives';
import { PartLabel } from './PartLabel';
import type { RobotPartProps } from './robotFrame';

/** `side` +1 is the robot's left (world +y), −1 its right. */
export function DriveWheel({ dims, frame, labels, side }: RobotPartProps & { side: 1 | -1 }) {
  const m = useMaterials();
  const group = useRef<Group>(null);
  const { wheel } = dims;

  useFrame(() => {
    // World +y (left) is scene −z, so the left wheel travels toward −z.
    if (group.current) group.current.position.z = -side * frame.current.offsets.wheels;
  });

  return (
    <group ref={group}>
      <Wheel
        at={[0, side * wheel.track, wheel.radius]}
        radius={wheel.radius}
        width={wheel.width}
        axis="y"
        material={m.rubber}
      />
      <Wheel
        at={[0, side * (wheel.track + wheel.width * 0.08), wheel.radius]}
        radius={wheel.radius * 0.45}
        width={wheel.width}
        axis="y"
        material={m.metal}
      />
      {side === -1 ? (
        <PartLabel
          at={[0, wheel.radius, wheel.track + wheel.width]}
          title="Drive wheels"
          detail={`Ø ${formatNumber(wheel.radius * 2000, 0)} mm`}
          visible={labels}
        />
      ) : null}
    </group>
  );
}
