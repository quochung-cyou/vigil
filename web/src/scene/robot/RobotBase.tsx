/**
 * The round base: body, domed top shell with the e-stop, the segmented
 * bumper band, the cliff ToF sensors with their beams to the floor, the two
 * drive wheels and the four ball casters. All positions are the hardware
 * export's (vigil-hw design).
 */
import { useFrame } from '@react-three/fiber';
import { useEffect, useMemo, useRef } from 'react';
import { SphereGeometry, type Group } from 'three';
import { useHardwareStore } from '@/data/hardware/hardwareStore';
import { RIM_LOAD_LABEL } from '@/dashboard/hardware/bom';
import { formatNumber } from '@/lib/format';
import { toSceneVec } from '@/scene/coords';
import { useMaterials } from '@/scene/materials/materialsContext';
import { FatLine } from '@/scene/parts/lines';
import { Ball, Bar, Post } from '@/scene/parts/primitives';
import { DriveWheel } from './DriveWheel';
import { PartLabel } from './PartLabel';
import type { RobotPartProps } from './robotFrame';

function useDomeGeometry(sphereRadius: number, rimRadius: number): SphereGeometry {
  const geometry = useMemo(() => {
    const theta = Math.asin(Math.min(1, rimRadius / sphereRadius));
    return new SphereGeometry(sphereRadius, 64, 14, 0, Math.PI * 2, 0, theta);
  }, [sphereRadius, rimRadius]);
  useEffect(() => () => geometry.dispose(), [geometry]);
  return geometry;
}

/** The dome's height at radius r from the centre (sphere cap). */
function domeZ(baseHeight: number, sphereRadius: number, r: number): number {
  return baseHeight - sphereRadius + Math.sqrt(Math.max(0, sphereRadius ** 2 - r ** 2));
}

export function RobotBase({ dims, frame, labels }: RobotPartProps) {
  const m = useMaterials();
  const dome = useRef<Group>(null);
  const bumper = useRef<Group>(null);
  const domeGeometry = useDomeGeometry(dims.domeSphereRadius, dims.baseRadius);
  const band = dims.bumper;
  const rimLoad = useHardwareStore(
    (s) => s.hardware?.stability.find((n) => n.label === RIM_LOAD_LABEL)?.value ?? null,
  );
  const estopZ = domeZ(
    dims.baseHeight,
    dims.domeSphereRadius,
    Math.hypot(dims.estop[0], dims.estop[1]),
  );

  useFrame(() => {
    const o = frame.current.offsets;
    if (dome.current) dome.current.position.y = o.dome;
    if (bumper.current) bumper.current.position.y = o.bumper;
  });

  return (
    <group>
      <Post
        at={[0, 0]}
        z0={band.bottom}
        z1={dims.bodyTop}
        radius={dims.baseRadius}
        material={m.robotShell}
      />
      <group ref={dome}>
        <mesh
          geometry={domeGeometry}
          material={m.robotShell}
          position={[0, dims.baseHeight - dims.domeSphereRadius, 0]}
          castShadow
          receiveShadow
        />
        <Post
          at={[dims.estop[0], dims.estop[1]]}
          z0={estopZ - 0.004}
          z1={estopZ + 0.022}
          radius={0.02}
          material={m.robotEstop}
        />
        <PartLabel
          at={[dims.baseRadius * 0.7, dims.baseHeight + 0.02, 0]}
          title="Domed shell"
          detail={`Ø ${formatNumber(dims.baseRadius * 2000, 0)} mm${rimLoad !== null ? ` · not a seat: ${formatNumber(rimLoad, 0)} N on the rim tips it` : ''}`}
          visible={labels}
        />
        <PartLabel
          at={[dims.estop[0], estopZ + 0.04, -dims.estop[1]]}
          title="E-stop"
          detail="cuts motor power after the controlled stop"
          visible={labels}
        />
      </group>
      <group ref={bumper}>
        <Post
          at={[0, 0]}
          z0={band.bottom}
          z1={band.top}
          radius={band.radius}
          material={m.robotBumper}
        />
        {/* Detail parts stay mounted; shown only in the hardware views (no draw calls elsewhere). */}
        <group visible={labels}>
          {Array.from({ length: band.segments }, (_, i) => {
            // Segment joints at the boundaries of the design's switch segments.
            const a = (i * 2 * Math.PI) / band.segments;
            const p: [number, number] = [band.radius * Math.cos(a), band.radius * Math.sin(a)];
            return (
              <Bar
                key={i}
                from={[p[0], p[1], band.bottom]}
                to={[p[0], p[1], band.top]}
                radius={0.0025}
                material={m.darkMetal}
              />
            );
          })}
        </group>
        <PartLabel
          at={[0, (band.bottom + band.top) / 2, -band.radius]}
          title="Bumper band"
          detail={`${band.segments} switch segments to the safety controller`}
          visible={labels}
        />
      </group>
      <group visible={labels}>
        {dims.cliff.map((c, i) => (
          <group key={i}>
            <Ball at={[c.mount[0], c.mount[1], c.height]} radius={0.008} material={m.robotLens} />
            <FatLine
              points={[
                toSceneVec([c.mount[0], c.mount[1], c.height]),
                toSceneVec([c.spot[0], c.spot[1], 0.002]),
              ]}
              color="#ff8f5e"
              lineWidth={1.5}
              opacity={0.85}
              transparent
            />
          </group>
        ))}
        {dims.casters.at.map((c, i) => (
          <Ball
            key={i}
            at={[c[0], c[1], dims.casters.radius]}
            radius={dims.casters.radius}
            material={m.darkMetal}
          />
        ))}
      </group>
      {dims.cliff[0] ? (
        <PartLabel
          at={[dims.cliff[0].spot[0], 0.03, -dims.cliff[0].spot[1]]}
          title="Cliff sensors"
          detail="4 × VL53L4CD ToF, beams ahead of the casters"
          visible={labels}
        />
      ) : null}
      <DriveWheel dims={dims} frame={frame} labels={labels} side={1} />
      <DriveWheel dims={dims} frame={frame} labels={labels} side={-1} />
    </group>
  );
}
