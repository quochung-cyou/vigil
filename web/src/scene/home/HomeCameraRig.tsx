/**
 * The care home's camera: the stage kit's one rig (scene/camera/StageCameraRig,
 * building scale) framing the whole floor. The view mode only chooses what
 * it focuses on (it glides there and back):
 *  - overview: nothing, the whole floor;
 *  - follow: the apartment that needs attention most right now (the most
 *    urgent open episode the room nodes recorded, mostUrgentAt), the whole
 *    floor when all is quiet;
 *  - apartment: the one chosen (a door tile or a click).
 * The free screen area comes from the stage's measured insets.
 */
import { useMemo } from 'react';
import type { WingRecording } from '@/data/contract';
import { homeEpisodes, mostUrgentAt } from '@/data/home/episodes';
import { apartmentPolygons, boundsOf } from '@/data/home/wingDerive';
import { useWingViewStore } from '@/data/home/wingViewStore';
import { usePlaybackTime } from '@/data/store/hooks';
import { preferredAzimuth } from '@/scene/camera/cameraMath';
import { StageCameraRig } from '@/scene/camera/StageCameraRig';
import { boxPoints } from './wingCamera';

export function HomeCameraRig({ wing }: { wing: WingRecording }) {
  const mode = useWingViewStore((s) => s.mode);
  const apartmentId = useWingViewStore((s) => s.apartmentId);
  // Follow re-evaluates the apartment in need once a second of playback.
  const t = usePlaybackTime(1);
  const episodes = useMemo(() => homeEpisodes(wing), [wing]);
  const polygons = useMemo(() => apartmentPolygons(wing), [wing]);
  const frame = useMemo(() => boxPoints(boundsOf(wing.layout.rooms.map((r) => r.polygon))), [wing.layout]);
  const azimuth = useMemo(() => preferredAzimuth(wing.layout), [wing.layout]);
  const target = mode === 'apartment' ? apartmentId : mode === 'follow' ? (mostUrgentAt(episodes, t)?.apartmentId ?? null) : null;
  const focus = useMemo(
    () => (target && polygons.has(target) ? boxPoints(boundsOf(polygons.get(target) ?? [])) : null),
    [target, polygons],
  );
  return <StageCameraRig frame={frame} focus={focus} scale="building" azimuth={azimuth} />;
}
