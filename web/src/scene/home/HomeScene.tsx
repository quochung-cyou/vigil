/**
 * The care home in 3D at the playback time, the building scene of the site
 * page (pages/tenants/SitePage):
 * - the whole floor as an architectural cutaway (the same apartment, wall
 *   and furniture models as the resident view, laid out by the wing's own
 *   layout);
 * - everyone and everything that moves;
 * - where the home needs attention;
 * - where the night staff walked.
 * It is built on the stage kit: one camera rig (building scale, focused by
 * the view mode), one label layer, and the page's measured insets.
 * Everything is mounted for the session; per-frame changes are written in
 * useFrame from the wing frame (WingFrameProvider). Only the characters
 * this recording casts are fetched.
 */
import { memo, useEffect, useMemo } from 'react';
import type { Layout, WingRecording } from '@/data/contract';
import type { WingFeed } from '@/data/home/WingFeed';
import { devFreeze } from '@/lib/freeze';
import { Apartment } from '@/scene/apartment/Apartment';
import { preferredAzimuth } from '@/scene/camera/cameraMath';
import { GroundShadow } from '@/scene/env/GroundShadow';
import { RoomEnvironment } from '@/scene/env/RoomEnvironment';
import { LabelLayer } from '@/scene/labels/LabelLayer';
import { BatchLodContext, FLOOR_LOD } from '@/scene/parts/batch';
import { SceneStats } from '@/scene/parts/batch/SceneStats';
import { preloadHumansFor } from '@/scene/people/human/humanAssets';
import { SceneCanvas } from '@/scene/SceneCanvas';
import { ApartmentHighlight } from './ApartmentHighlight';
import { ApartmentPicker } from './ApartmentPicker';
import { HomeCameraRig } from './HomeCameraRig';
import { HomeLabels } from './HomeLabels';
import { StaffTrails } from './StaffTrails';
import { WingActors } from './WingActors';
import { WingAlarms } from './WingAlarms';
import { wingCast, withoutMovables } from './wingAdapters';
import { WingFrameProvider } from './WingFrameProvider';
import { WingLighting } from './WingLighting';
import { withEnclosedVoids } from './wingVoids';

// Triangle accounting categories (scene/parts/batch/sceneStats); people are counted on their own.
const STATS = {
  ground: { statsCategory: 'ground' },
  actors: { statsCategory: 'robots+walkers' },
  overlays: { statsCategory: 'overlays' },
};

export interface HomeSceneProps {
  wing: WingRecording;
  feed: WingFeed;
}

/**
 * The floor as drawn, one object per wing layout for the session: movables come from the
 * frames; enclosed voids get floor and interior walls (wingVoids). Deterministic, so the care
 * home entered again neither derives it nor merges its batches again (StaticBatch keeps the
 * merged geometry by this object). Deep-frozen in dev and test builds (lib/freeze): it is
 * shared by every mount, so a write to it throws there.
 */
const drawn = new WeakMap<Layout, Layout>();
function drawnLayout(layout: Layout): Layout {
  let d = drawn.get(layout);
  if (!d) {
    d = devFreeze(withEnclosedVoids(withoutMovables(layout)));
    drawn.set(layout, d);
  }
  return d;
}

const HomeContent = memo(function HomeContent({ wing }: { wing: WingRecording }) {
  // The whole floor is seen from far: batches below draw distance level of detail (scene/parts/batch/lod).
  const layout = useMemo(() => drawnLayout(wing.layout), [wing.layout]);
  const azimuth = useMemo(() => preferredAzimuth(wing.layout), [wing.layout]);
  // Only the characters this night casts, at the floor's three levels of detail (BODY-B).
  useEffect(() => preloadHumansFor(wingCast(wing), 'lod0', 'lod1', 'lod2'), [wing]);
  return (
    <BatchLodContext.Provider value={FLOOR_LOD}>
      <HomeCameraRig wing={wing} />
      <WingLighting wing={wing} cameraAzimuth={azimuth} />
      <RoomEnvironment />
      <group userData={STATS.ground}>
        <GroundShadow layout={wing.layout} />
      </group>
      <Apartment layout={layout} showDetections={false} />
      <group userData={STATS.actors}>
        <WingActors wing={wing} />
      </group>
      <group userData={STATS.overlays}>
        <WingAlarms wing={wing} />
        <ApartmentHighlight wing={wing} />
        <StaffTrails wing={wing} />
      </group>
      <SceneStats />
      <LabelLayer>
        <HomeLabels wing={wing} />
      </LabelLayer>
      <ApartmentPicker wing={wing} />
    </BatchLodContext.Provider>
  );
});

export function HomeScene({ wing, feed }: HomeSceneProps) {
  return (
    <SceneCanvas label="3D model of the care home at the playback time">
      <WingFrameProvider feed={feed}>
        <HomeContent wing={wing} />
      </WingFrameProvider>
    </SceneCanvas>
  );
}
