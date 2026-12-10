/**
 * The 'camera' preset's goal: the ceiling camera's own pose (sensorView.ts),
 * from its spec in the world (mount, axis, field of view) and the size of
 * the image it produces (the stream manifest), so the twin shows the room as
 * the camera panel does: same point, same direction, same magnification at
 * the image centre, the same people at the same moment.
 *
 * It is a goal, not a camera: the twin's single perspective camera
 * (IsoCameraRig) flies to it, so choosing the preset never swaps r3f's
 * default camera (which would rebuild the post-processing composer).
 */
import { useEffect, useMemo } from 'react';
import { assetUrl } from '@/data/config';
import { useStreamStore } from '@/data/renders/streamStore';
import { useFeedStore } from '@/data/store/feedStore';
import { streamPathFor } from '@/data/home/apartments';
import { sensorCameraPose, type SensorCameraPose } from './sensorView';

/** The ceiling camera's pose, or null until the world and the stream manifest are known. */
export function useSensorView(): SensorCameraPose | null {
  const sensor = useFeedStore(
    (s) => s.world?.sensors.find((x) => x.kind === 'CeilingCamera') ?? null,
  );
  // The image size the camera produces; the same stream the camera panel plays.
  const imageW = useStreamStore((s) => s.manifest?.width ?? 0);
  const imageH = useStreamStore((s) => s.manifest?.height ?? 0);
  const loadStream = useStreamStore((s) => s.load);
  // The stream of the recording being played (each apartment has its own).
  const recordingId = useFeedStore((s) => s.world?.meta.id ?? null);
  useEffect(() => {
    if (recordingId) void loadStream(assetUrl(streamPathFor(recordingId)));
  }, [loadStream, recordingId]);

  return useMemo(() => {
    if (!sensor || !imageW || !imageH) return null;
    return sensorCameraPose({
      mount: sensor.mount,
      axis: sensor.axis,
      hFovDeg: sensor.fovDeg[0],
      aspect: imageH / imageW,
    });
  }, [sensor, imageW, imageH]);
}
