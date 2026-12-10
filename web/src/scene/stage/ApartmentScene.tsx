/**
 * The apartment twin as a self-contained full-bleed scene: the current feed
 * rendered at the playback time, with a camera preset. Pages put glass panels
 * over it with <StageLayout>.
 */
import { useMemo, type ReactNode } from 'react';
import type { Vec3 } from '@/lib/vec';
import type { CameraPreset, SceneLayer } from '@/data/store/viewStore';
import { useViewStore } from '@/data/store/viewStore';
import { useFeedStore } from '@/data/store/feedStore';
import type { StaticWorld } from '@/data/feeds/Feed';
import { Apartment } from '@/scene/apartment/Apartment';
import { preferredAzimuth } from '@/scene/camera/cameraMath';
import type { ScreenInsets } from '@/scene/camera/insets';
import { IsoCameraRig } from '@/scene/camera/IsoCameraRig';
import { useStageInsets } from '@/scene/camera/stageInsets';
import { GroundShadow } from '@/scene/env/GroundShadow';
import { RoomEnvironment } from '@/scene/env/RoomEnvironment';
import { Lighting } from '@/scene/env/Lighting';
import { SceneFrameProvider } from '@/scene/frame/SceneFrameProvider';
import { People } from '@/scene/people/People';
import { Duvets } from '@/scene/people/human/Duvets';
import { SceneCanvas } from '@/scene/SceneCanvas';
import { MeasuredClouds, SimulatedWorld } from '@/scene/sensors/clouds/MeasuredClouds';
import { TwinOverlays } from './TwinOverlays';
import type { TwinRobotExtras } from './TwinRobot';

export type { ScreenInsets } from '@/scene/camera/insets';

export interface ApartmentSceneProps {
  label: string;
  /** Camera preset; when omitted the shared view store decides (twin page controls). */
  preset?: CameraPreset;
  /** Allow orbit/zoom by the user. */
  interactive?: boolean;
  /**
   * Screen space covered by panels, so framing centres the model in the free
   * area; when omitted, what the page's StageLayout measures (stage kit).
   */
  insets?: ScreenInsets;
  /** Override overlay layers for this scene only. */
  layers?: Partial<Record<SceneLayer, boolean>>;
  /** Slow automatic orbit (ambient backgrounds). */
  autoOrbit?: boolean;
  /** A page's own camera rig instead of the preset rig (the System page's apartment-to-chip stage). */
  rig?: ReactNode;
  /** The robot's exploded view (TwinRobot): the System page opens it to show the electronics bay. */
  robot?: TwinRobotExtras;
  /** Daylight 0 (night) … 1 (midday), read every frame (the day's sun); default lighting otherwise. */
  daylight?: () => number;
  /** Extra points the overview camera keeps in view (the day's 24-hour ring around the apartment). */
  framePoints?: readonly Vec3[];
  /** Page-specific 3D drawn with the apartment, inside its frame context (the System page's stage, the resident view's day dial). */
  children?: ReactNode;
}

/** The camera rig is the only part of the scene that follows the camera preset. */
function StoreCameraRig({ world, ...props }: ApartmentSceneProps & { world: StaticWorld }) {
  const storePreset = useViewStore((s) => s.preset);
  const nonce = useViewStore((s) => s.presetNonce);
  const measured = useStageInsets();
  return (
    <IsoCameraRig
      layout={world.layout}
      preset={props.preset ?? storePreset}
      nonce={props.preset ? 0 : nonce}
      insets={props.insets ?? measured}
      interactive={props.interactive}
      autoOrbit={props.autoOrbit}
      framePoints={props.framePoints}
    />
  );
}

/** The store's overlay layers with this scene's overrides; a new object only when a value changes. */
function useSceneLayers(override: ApartmentSceneProps['layers']): Record<SceneLayer, boolean> {
  const storeLayers = useViewStore((s) => s.layers);
  const key = JSON.stringify(override ?? {});
  // `key` is the value of `override`, whose identity changes on every parent render.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  return useMemo(() => ({ ...storeLayers, ...override }), [storeLayers, key]);
}

/** Architecture and overlays: re-render only when a layer is toggled. */
function LayeredContent({
  world,
  layers: override,
  robot,
}: Pick<ApartmentSceneProps, 'layers' | 'robot'> & { world: StaticWorld }) {
  const layers = useSceneLayers(override);
  return (
    <>
      <Apartment layout={world.layout} showDetections={layers.detections} />
      <TwinOverlays world={world} layers={layers} robot={robot} />
    </>
  );
}

/**
 * Subscribes to nothing itself, so a camera or layer change re-renders only
 * the part that depends on it, never the whole scene.
 */
function TwinContent({ world, ...props }: ApartmentSceneProps & { world: StaticWorld }) {
  const azimuth = useMemo(() => preferredAzimuth(world.layout), [world.layout]);
  return (
    <SceneFrameProvider>
      {props.rig ?? <StoreCameraRig world={world} {...props} />}
      <Lighting layout={world.layout} cameraAzimuth={azimuth} daylight={props.daylight} />
      <RoomEnvironment />
      <SimulatedWorld>
        <GroundShadow layout={world.layout} />
        <LayeredContent world={world} layers={props.layers} robot={props.robot} />
        <Duvets furniture={world.layout.furniture}>
          <People />
        </Duvets>
      </SimulatedWorld>
      <MeasuredClouds />
      {props.children}
    </SceneFrameProvider>
  );
}

export function ApartmentScene(props: ApartmentSceneProps) {
  const world = useFeedStore((s) => s.world);
  return (
    <SceneCanvas label={props.label}>
      {world ? <TwinContent world={world} {...props} /> : null}
    </SceneCanvas>
  );
}
