/**
 * A small self-contained view of one sensor's measured cloud, for cards
 * (e.g. the ceiling cloud seen from above, beside a live breathing rate).
 * Its own canvas and camera, fixed for its lifetime: top-down orthographic
 * over everything the sensor measured (framed on the cloud itself, not on
 * any floor plan), or from the sensor's own position along its axis. Plays
 * at the page's playback time. When the recording has no cloud from that
 * sensor, `fallback` is shown instead (the caller decides what absence
 * means on its card).
 */
import { OrthographicCamera, PerspectiveCamera } from '@react-three/drei';
import { useThree } from '@react-three/fiber';
import type { ReactNode } from 'react';
import type { SensorSpec } from '@/data/contract';
import { toScene, toSceneVec } from '@/scene/coords';
import { SceneCanvas } from '@/scene/SceneCanvas';
import type { CloudColors } from './cloudStyle';
import { SensorCloud } from './SensorCloud';
import { useSensorClouds } from './useSensorClouds';

export interface SensorCloudViewportProps {
  /** Which sensor's cloud: the ceiling camera's by default. */
  sensorKind?: SensorSpec['kind'];
  /** `top`: from above, north up; `sensor`: from the sensor itself. */
  view?: 'top' | 'sensor';
  colors?: CloudColors;
  label?: string;
  className?: string;
  fallback?: ReactNode;
}

/** Height of the top-down camera above the floor, m [D]: above any ceiling. */
const TOP_HEIGHT_M = 12;
/** Free margin around the cloud in the top view, m [D]. */
const TOP_MARGIN_M = 0.3;

/** North-up orthographic camera whose zoom fits the bounds into the canvas. */
function TopCamera({ bounds }: { bounds: readonly [number, number, number, number] }) {
  const size = useThree((s) => s.size);
  const [minX, minY, maxX, maxY] = bounds;
  const center = toScene([(minX + maxX) / 2, (minY + maxY) / 2], TOP_HEIGHT_M);
  const w = maxX - minX + 2 * TOP_MARGIN_M;
  const h = maxY - minY + 2 * TOP_MARGIN_M;
  const zoom = Math.min(size.width / w, size.height / h);
  return (
    <OrthographicCamera
      makeDefault
      position={center}
      up={[0, 0, -1]}
      zoom={zoom}
      near={0.1}
      far={TOP_HEIGHT_M + 5}
      onUpdate={(c) => c.lookAt(center[0], 0, center[2])}
    />
  );
}

export function SensorCloudViewport({
  sensorKind = 'CeilingCamera',
  view = 'top',
  colors = 'depth',
  label,
  className,
  fallback = null,
}: SensorCloudViewportProps) {
  const ready = useSensorClouds().find((c) => c.sensor.kind === sensorKind) ?? null;
  if (!ready?.cloud.bounds) return <>{fallback}</>;
  const { sensor, cloud } = ready;
  const bounds = cloud.bounds;
  const axis = toSceneVec(sensor.axis);
  const eye = toSceneVec(sensor.mount);
  return (
    <SceneCanvas
      label={label ?? `What the ${sensor.part} measured`}
      shadows={false}
      className={className}
    >
      {view === 'top' && bounds ? (
        <TopCamera bounds={bounds} />
      ) : (
        <PerspectiveCamera
          makeDefault
          position={eye}
          fov={sensor.fovDeg[1]}
          near={0.05}
          far={30}
          onUpdate={(c) => c.lookAt(eye[0] + axis[0], eye[1] + axis[1], eye[2] + axis[2])}
        />
      )}
      <SensorCloud cloud={cloud} colors={colors} />
    </SceneCanvas>
  );
}
