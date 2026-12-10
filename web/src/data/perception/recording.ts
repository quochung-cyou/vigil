/**
 * The room node's camera perception over one recording
 * (`recordings/<id>_perception.json`, written by vigil_record beside the
 * recording): what VigilNet found in every analysed camera frame. Checked
 * strictly on load (missing fields, keypoint count, frame order); a file
 * that fails is an error, never partly shown. How long each frame took is
 * in the timing file beside it (./timing.ts); files written before that
 * still carry latencyMs per frame, which is not read.
 */
import type { PerceptionFrame, PerceptionRecording } from '@/data/contract';
import { checks, parseSpec, type Checks } from './checks';

const c: Checks = checks('perception recording');

function checkBox(v: unknown, path: string): void {
  c.numbers(v, 4, path);
}

function checkPosition(v: unknown, path: string): void {
  if (v !== null) c.numbers(v, 2, path);
}

function checkObject(v: unknown, path: string): void {
  if (v === null || v === undefined) return;
  const o = c.object(v, path);
  checkBox(o.bboxPx, `${path}.bboxPx`);
  checkPosition(o.position ?? null, `${path}.position`);
}

function checkPerson(v: unknown, keypoints: number, path: string): void {
  const o = c.object(v, path);
  c.num(o, 'trackId', `${path}.`);
  c.str(o, 'role', `${path}.`);
  c.str(o, 'posture', `${path}.`);
  c.num(o, 'postureConfidence', `${path}.`);
  checkBox(o.bboxPx, `${path}.bboxPx`);
  checkPosition(o.position ?? null, `${path}.position`);
  const points = c.list(o, 'keypoints', `${path}.`);
  if (points.length !== keypoints) c.fail(`${path}.keypoints should list ${keypoints} keypoints`);
  points.forEach((p, k) => c.numbers(p, 3, `${path}.keypoints[${k}]`));
}

export function parsePerceptionRecording(data: unknown): PerceptionRecording {
  const root = c.object(data, 'the file');
  const recording = c.str(root, 'recording', '');
  const spec = parseSpec(c, root.spec, 'spec');
  const frames = c.list(root, 'frames', '');
  if (frames.length === 0) c.fail('frames is empty');
  let last = -Infinity;
  frames.forEach((f, i) => {
    const path = `frames[${i}]`;
    const o = c.object(f, path);
    const t = c.num(o, 't', `${path}.`);
    if (t < last) c.fail(`${path}.t goes back in time`);
    last = t;
    c.num(o, 'residentConfidence', `${path}.`);
    c.str(o, 'residentState', `${path}.`);
    if (o.truthState !== null && typeof o.truthState !== 'string')
      c.fail(`${path}.truthState is not a state or null`);
    c.list(o, 'people', `${path}.`).forEach((p, j) =>
      checkPerson(p, spec.keypoints.length, `${path}.people[${j}]`),
    );
    checkObject(o.walker, `${path}.walker`);
    checkObject(o.robot, `${path}.robot`);
  });
  return { recording, spec, frames: frames as PerceptionFrame[] };
}
