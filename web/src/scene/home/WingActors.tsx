/**
 * Everyone and everything that moves in the wing, mounted for the session
 * and posed every frame from the wing frame: the residents and night staff,
 * one robot per apartment, and each apartment's walking aid.
 */
import { useFrame } from '@react-three/fiber';
import { memo, useMemo, useRef } from 'react';
import type { Furniture, Layout, RobotSpec, WingRecording } from '@/data/contract';
import { toScene, yawToScene } from '@/scene/coords';
import { FURNITURE_MODELS } from '@/scene/furniture/models';
import { inferOrientation } from '@/scene/furniture/orientation';
import { Robot } from '@/scene/robot/Robot';
import type { Group } from 'three';
import { emptyRobotPose, walkerOf, wingCast, writeRobotPose } from './wingAdapters';
import { useWingFrame } from './wingFrameContext';
import { WingPersonFigure } from './WingPersonFigure';

function WingRobot({ id, spec }: { id: string; spec: RobotSpec }) {
  const frame = useWingFrame();
  const pose = useMemo(() => emptyRobotPose(), []);
  return (
    <Robot
      spec={spec}
      pose={() => {
        const r = frame.current?.robots.find((x) => x.id === id);
        return r ? writeRobotPose(r, pose) : null;
      }}
    />
  );
}

function WingWalker({
  item,
  layout,
  apartmentId,
}: {
  item: Furniture;
  layout: Layout;
  apartmentId: string;
}) {
  const frame = useWingFrame();
  const group = useRef<Group>(null);
  const o = useMemo(() => inferOrientation(item, layout), [item, layout]);
  const Model = FURNITURE_MODELS.Walker;
  useFrame(() => {
    const g = group.current;
    const obj = frame.current?.objects.find((x) => x.apartmentId === apartmentId);
    if (!g || !obj) return;
    const [x, y, z] = toScene(obj.position);
    g.position.set(x, y, z);
    g.rotation.y = yawToScene(obj.yawRad);
  });
  return (
    <group ref={group} position={toScene(item.position)} rotation={[0, yawToScene(item.yawRad), 0]}>
      <group rotation={[0, o.canonicalYaw, 0]}>
        <Model w={o.width} d={o.depth} h={o.height} />
      </group>
    </group>
  );
}

export const WingActors = memo(function WingActors({ wing }: { wing: WingRecording }) {
  const cast = useMemo(() => wingCast(wing), [wing]);
  return (
    <group>
      {cast.map((c) => (
        <WingPersonFigure key={c.id} id={c.id} role={c.role} />
      ))}
      {wing.apartments.map((a) => (
        <WingRobot key={a.robotId} id={a.robotId} spec={wing.robot} />
      ))}
      {wing.apartments.map((a) => {
        const item = walkerOf(wing.layout, a.id);
        return item ? (
          <WingWalker key={item.id} item={item} layout={wing.layout} apartmentId={a.id} />
        ) : null;
      })}
    </group>
  );
});
