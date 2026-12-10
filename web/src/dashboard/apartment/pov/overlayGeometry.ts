/**
 * Where camera pixels land on the displayed video. Perception coordinates are
 * camera-image pixels of the room node's frame: the IMX708 16:9 frame binned
 * to the model's input width (vigil-perception spec.rs; the network input adds
 * equal black rows above and below, removed again by the decoder). The stream
 * shows the same sensor frame at a higher resolution, so the camera frame's
 * height follows from the input width and the video's aspect ratio. The video
 * sits in its box with CSS object-fit.
 */
import type { PerceptionSpec } from '@/data/contract';

export interface Size {
  width: number;
  height: number;
}

/** Camera px → box px: x' = ox + x·sx, y' = oy + y·sy. */
export interface PixelMap {
  sx: number;
  sy: number;
  ox: number;
  oy: number;
}

export type ObjectFit = 'contain' | 'cover' | 'fill';

/** The rectangle a `src`-sized image occupies in a `box` under object-fit (centred). */
export function fitRect(
  src: Size,
  box: Size,
  fit: ObjectFit,
): { x: number; y: number; width: number; height: number } {
  if (fit === 'fill' || src.width <= 0 || src.height <= 0)
    return { x: 0, y: 0, width: box.width, height: box.height };
  const k =
    fit === 'contain'
      ? Math.min(box.width / src.width, box.height / src.height)
      : Math.max(box.width / src.width, box.height / src.height);
  const width = src.width * k;
  const height = src.height * k;
  return { x: (box.width - width) / 2, y: (box.height - height) / 2, width, height };
}

/**
 * The camera frame the perception coordinates refer to. Throws if the stream's
 * aspect ratio does not fit the model input (a stream from another camera).
 */
export function cameraFrameSize(spec: Pick<PerceptionSpec, 'inputSize'>, video: Size): Size {
  const [inputW, inputH] = spec.inputSize;
  if (!(video.width > 0 && video.height > 0)) throw new Error('video size unknown');
  const height = Math.round((inputW * video.height) / video.width);
  if (height > inputH || (inputH - height) % 2 !== 0)
    throw new Error(
      `a ${video.width}×${video.height} stream does not match the ${inputW}×${inputH} model input`,
    );
  return { width: inputW, height };
}

/** Camera pixels → pixels of the box the video is drawn in. */
export function cameraToBox(camera: Size, video: Size, box: Size, fit: ObjectFit): PixelMap {
  const r = fitRect(video, box, fit);
  return {
    sx: r.width / camera.width,
    sy: r.height / camera.height,
    ox: r.x,
    oy: r.y,
  };
}

/** Bones between named keypoints (spec order may vary; unknown names are skipped). */
const BONES: readonly (readonly [string, string])[] = [
  ['head', 'neck'],
  ['neck', 'left_shoulder'],
  ['neck', 'right_shoulder'],
  ['left_shoulder', 'left_elbow'],
  ['left_elbow', 'left_wrist'],
  ['right_shoulder', 'right_elbow'],
  ['right_elbow', 'right_wrist'],
  ['left_shoulder', 'left_hip'],
  ['right_shoulder', 'right_hip'],
  ['left_hip', 'right_hip'],
  ['left_hip', 'left_knee'],
  ['left_knee', 'left_ankle'],
  ['right_hip', 'right_knee'],
  ['right_knee', 'right_ankle'],
];

/** Flat index pairs [a0, b0, a1, b1, …] into the spec's keypoint list. */
export function skeletonEdges(keypoints: readonly string[]): Int16Array {
  const pairs: number[] = [];
  for (const [a, b] of BONES) {
    const i = keypoints.indexOf(a);
    const j = keypoints.indexOf(b);
    if (i >= 0 && j >= 0) pairs.push(i, j);
  }
  return Int16Array.from(pairs);
}
