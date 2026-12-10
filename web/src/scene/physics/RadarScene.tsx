/**
 * The physics view: the ceiling radar's beam falling on a resident lying in
 * bed, the chest (as a point cloud) rising with each breath, and a floating
 * trace of the last 20 s of chest motion. Geometry comes from the recording;
 * the beam's wavelength and range points from the radar configuration, to
 * scale (the page's inset magnifies the wavefronts).
 */
import { memo, useMemo } from 'react';
import type { StaticWorld } from '@/data/feeds/Feed';
import type { CeilingRadar } from '@/data/radar/ceilingRadar';
import { useFeedStore } from '@/data/store/feedStore';
import type { Vec2, Vec3 } from '@/lib/vec';
import { SceneFrameProvider } from '@/scene/frame/SceneFrameProvider';
import { PALETTE } from '@/scene/materials/palette';
import { SceneCanvas } from '@/scene/SceneCanvas';
import { BeamCone } from './BeamCone';
import { BeamSpot } from './BeamSpot';
import { BreathingBody } from './BreathingBody';
import { BreathTrace } from './BreathTrace';
import { StageCameraRig } from '@/scene/camera/StageCameraRig';
import { StageLights } from '@/scene/env/StageLights';
import { LabelLayer } from '@/scene/labels/LabelLayer';
import { RadarBed } from './RadarBed';
import { beamRadius } from './radarGeometry';
import { RadarLabels } from './RadarLabels';
import { RadarPuck } from './RadarPuck';
import { radarSceneModel } from './radarSceneModel';
import { RoomFloor } from './RoomFloor';
import { InsetProbe } from './InsetProbe';
import { beamParams } from './wavefronts';

export interface RadarSceneProps {
  world: StaticWorld;
  /** The ceiling radar's configuration (wavelength, range points). */
  radar: CeilingRadar;
  residentId: string;
}

/** The side the camera looks from (world, horizontal) [D]: the bed's long side, so the
 *  beam, the body and the trace read side by side. The stage rig keeps the kit's
 *  elevation and framing; this only picks the azimuth. */
const CAMERA_SIDE: Vec2 = [3.9, -5.4];
const CAMERA_AZIMUTH = Math.atan2(CAMERA_SIDE[1], CAMERA_SIDE[0]);

/**
 * Memoised: the physics page re-renders twice a second (charts follow the
 * playback time), and a re-render here would re-render the canvas and
 * rebuild the post-processing passes. The scene follows time per frame itself.
 */
export const RadarScene = memo(function RadarScene({
  world,
  radar,
  residentId,
}: RadarSceneProps) {
  const feed = useFeedStore((s) => s.feed);
  const range = useFeedStore((s) => s.range);
  const model = useMemo(
    () => (feed ? radarSceneModel(world, feed.frames, residentId, CAMERA_SIDE) : null),
    // `range` changes whenever the frames a feed holds change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [world, feed, residentId, range],
  );
  const params = useMemo(() => beamParams(radar), [radar]);
  // What the shot must contain: the radar on the ceiling, the chest it measures and the bed.
  const frame = useMemo<Vec3[]>(() => {
    if (!model) return [];
    const points: Vec3[] = [model.sensor.mount, model.target];
    const bed = model.bed;
    if (bed) {
      const c = Math.cos(bed.yawRad);
      const s = Math.sin(bed.yawRad);
      for (const sx of [-0.5, 0.5])
        for (const sy of [-0.5, 0.5]) {
          const lx = sx * bed.sizeM[0];
          const ly = sy * bed.sizeM[1];
          points.push([bed.position[0] + c * lx - s * ly, bed.position[1] + s * lx + c * ly, 0]);
        }
    }
    return points;
  }, [model]);
  if (!model) return null;
  const { sensor, target } = model;
  // The radar pipeline's own displacement for this sensor, when the recording carries it.
  const radarTrace = world.radarTraces?.find((r) => r.source === sensor.device);
  const focus: Vec3 = [target[0] + 0.25, target[1], (target[2] + sensor.mount[2]) / 2 - 0.3];

  return (
    <SceneCanvas
      label="The ceiling radar's beam on a resident breathing in bed"
      fx={{ aoRadius: 0.4, bloom: 0.8 }}
    >
      <SceneFrameProvider>
        <StageCameraRig
          frame={frame}
          scale="object"
          azimuth={CAMERA_AZIMUTH}
          autoOrbit
        />
        <StageLights target={focus} radius={1.8} />
        {model.room ? <RoomFloor room={model.room} /> : null}
        {model.bed ? <RadarBed bed={model.bed} headSign={model.headSign} /> : null}
        {model.pose ? <BreathingBody residentId={residentId} pose={model.pose} /> : null}
        <RadarPuck mount={sensor.mount} />
        <BeamCone
          mount={sensor.mount}
          axis={sensor.axis}
          fovDeg={sensor.fovDeg[0]}
          length={model.beamLength}
          color={PALETTE.radar}
          params={params}
        />
        <InsetProbe target={target} residentId={residentId} distanceM={model.beamLength} />
        <BeamSpot
          at={target}
          radius={beamRadius(model.beamLength, sensor.fovDeg[0])}
          color={PALETTE.radar}
        />
        <LabelLayer>
          <BreathTrace residentId={residentId} {...model.trace} radarTrace={radarTrace} />
          <RadarLabels sensor={sensor} residentId={residentId} target={target} />
        </LabelLayer>
      </SceneFrameProvider>
    </SceneCanvas>
  );
});
