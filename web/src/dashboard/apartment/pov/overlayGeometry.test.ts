import { describe, expect, it } from 'vitest';
import type { PerceivedPerson } from '@/data/contract';
import { personLabel } from './drawPerception';
import { cameraFrameSize, cameraToBox, fitRect, skeletonEdges } from './overlayGeometry';

const SPEC_KEYPOINTS = [
  'head',
  'neck',
  'left_shoulder',
  'right_shoulder',
  'left_elbow',
  'right_elbow',
  'left_wrist',
  'right_wrist',
  'left_hip',
  'right_hip',
  'left_knee',
  'right_knee',
  'left_ankle',
  'right_ankle',
];

describe('fitRect', () => {
  it('contain letterboxes and centres', () => {
    expect(fitRect({ width: 16, height: 9 }, { width: 400, height: 300 }, 'contain')).toEqual({
      x: 0,
      y: 37.5,
      width: 400,
      height: 225,
    });
  });
  it('cover crops and centres', () => {
    const r = fitRect({ width: 16, height: 9 }, { width: 300, height: 300 }, 'cover');
    expect(r.height).toBe(300);
    expect(r.width).toBeCloseTo(533.33, 2);
    expect(r.x).toBeCloseTo(-116.67, 2);
  });
  it('fill stretches', () => {
    expect(fitRect({ width: 16, height: 9 }, { width: 10, height: 10 }, 'fill')).toEqual({
      x: 0,
      y: 0,
      width: 10,
      height: 10,
    });
  });
});

describe('camera pixels on the displayed video', () => {
  it('the camera frame is the model input width at the stream aspect (320×192 input → 320×180)', () => {
    expect(cameraFrameSize({ inputSize: [320, 192] }, { width: 1280, height: 720 })).toEqual({
      width: 320,
      height: 180,
    });
    expect(cameraFrameSize({ inputSize: [320, 192] }, { width: 960, height: 540 })).toEqual({
      width: 320,
      height: 180,
    });
  });

  it('rejects a stream whose frame does not fit the model input', () => {
    expect(() => cameraFrameSize({ inputSize: [320, 192] }, { width: 640, height: 480 })).toThrow();
    expect(() => cameraFrameSize({ inputSize: [320, 192] }, { width: 0, height: 0 })).toThrow();
  });

  it('scales camera pixels to a box the video fills', () => {
    const m = cameraToBox(
      { width: 320, height: 180 },
      { width: 1280, height: 720 },
      { width: 680, height: 382.5 },
      'contain',
    );
    expect(m.sx).toBeCloseTo(680 / 320, 9);
    expect(m.sy).toBeCloseTo(382.5 / 180, 9);
    expect([m.ox, m.oy]).toEqual([0, 0]);
    // The camera's right-bottom corner lands on the box's.
    expect(m.ox + 320 * m.sx).toBeCloseTo(680, 9);
    expect(m.oy + 180 * m.sy).toBeCloseTo(382.5, 9);
  });

  it('follows the letterbox offset under object-fit contain', () => {
    const m = cameraToBox(
      { width: 320, height: 180 },
      { width: 1280, height: 720 },
      { width: 400, height: 300 },
      'contain',
    );
    // Image centre → box centre; top edge → letterbox edge.
    expect(m.ox + 160 * m.sx).toBeCloseTo(200, 9);
    expect(m.oy + 90 * m.sy).toBeCloseTo(150, 9);
    expect(m.oy).toBeCloseTo(37.5, 9);
  });
});

describe('skeleton', () => {
  it('maps the 14 named bones onto the spec order', () => {
    const e = skeletonEdges(SPEC_KEYPOINTS);
    expect(e.length).toBe(28);
    expect([e[0], e[1]]).toEqual([0, 1]); // head–neck
  });
  it('skips bones whose joints the spec does not list', () => {
    expect(skeletonEdges(['head', 'neck']).length).toBe(2);
    expect(skeletonEdges([]).length).toBe(0);
  });
});

describe('labels', () => {
  const person = {
    trackId: 2,
    role: 'Resident',
    posture: 'Walking',
    postureConfidence: 0.914,
    withAid: true,
  } as PerceivedPerson;
  it('names role, track, the state the posture amounts to and the confidence', () => {
    expect(personLabel(person)).toBe('Resident #2 · Walking with aid 0.91');
    expect(personLabel({ ...person, withAid: false })).toBe('Resident #2 · Walking, no aid 0.91');
  });
});
