/**
 * The robot's remaining planned path: a glowing amber line from the robot
 * to each waypoint, with a marker at the goal. Updated in place every frame
 * from the scene frame (no React re-render, no allocation), so the line
 * starts exactly at the moving robot.
 */
import { useFrame } from '@react-three/fiber';
import { useMemo, useRef } from 'react';
import { AdditiveBlending, Color, type Mesh } from 'three';
import { FLOOR_ROTATION, writeSceneVec } from '@/scene/coords';
import { useSceneFrame } from '@/scene/frame/sceneFrameContext';
import { GLOW, PALETTE } from '@/scene/materials/palette';
import { DynamicFatLine, type DynamicLineHandle } from '@/scene/parts/lines';

const LIFT = 0.02;
/** Robot position plus planned waypoints; longer plans are truncated. */
const CAPACITY = 128;

export function PathTrail() {
  const frame = useSceneFrame();
  const line = useRef<DynamicLineHandle>(null);
  const goal = useRef<Mesh>(null);
  const points = useMemo(() => new Float32Array(CAPACITY * 3), []);
  const color = useMemo(() => new Color(PALETTE.amber).multiplyScalar(GLOW.medium), []);

  useFrame(() => {
    const robot = frame.current?.robot;
    const path = robot?.path ?? [];
    const last = path[path.length - 1];
    if (!robot || !last) {
      line.current?.clear();
      if (goal.current) goal.current.visible = false;
      return;
    }
    writeSceneVec(points, 0, robot.position[0], robot.position[1], LIFT);
    const n = Math.min(CAPACITY, path.length + 1);
    for (let i = 1; i < n - 1; i += 1) {
      const p = path[i - 1];
      if (p) writeSceneVec(points, i * 3, p[0], p[1], LIFT);
    }
    // The last point is always the goal, even when a long plan is truncated.
    writeSceneVec(points, (n - 1) * 3, last[0], last[1], LIFT);
    line.current?.set(points, n);
    if (goal.current) {
      goal.current.visible = true;
      goal.current.position.fromArray(points, (n - 1) * 3);
    }
  });

  return (
    <group>
      <DynamicFatLine
        ref={line}
        capacity={CAPACITY}
        color={color}
        lineWidth={2.4}
        toneMapped={false}
        transparent
        opacity={0.9}
      />
      <mesh ref={goal} visible={false} rotation={FLOOR_ROTATION} renderOrder={2}>
        <ringGeometry args={[0.1, 0.14, 40]} />
        <meshBasicMaterial
          color={color}
          toneMapped={false}
          transparent
          opacity={0.9}
          depthWrite={false}
          blending={AdditiveBlending}
        />
      </mesh>
    </group>
  );
}
