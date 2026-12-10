/**
 * Helpers for the onboarding walkthrough (tools/onboard_walkthrough.mjs):
 * the device labels `vigil_cloud factory` prints, the pairing link a
 * label's QR code carries, a room node's survey (`--survey`), a record of
 * each 3D stage's readiness (`trackStages`, `stageWords`), and a camera
 * file showing that QR code, for
 * Chromium's fake camera (`--use-file-for-fake-video-capture`), so the
 * wizard's own scanner reads a real QR code from a real video stream.
 */
import { generateKeyPairSync } from 'node:crypto';
import zxing from '@zxing/library';

/**
 * Labels from `vigil_cloud factory` output, one block per device:
 * "serial  VRB-0001", "claim code  ABCD-…", "label QR  <payload>",
 * "factory secret  <hex>" (what the device keeps in its secure storage).
 */
export function parseFactory(text) {
  const labels = [];
  let cur = null;
  for (const line of text.split('\n')) {
    const m = /^(serial|claim code|label QR|factory secret)\s+(\S+)/.exec(line.trim());
    if (!m) continue;
    if (m[1] === 'serial') {
      cur = { serial: m[2], code: null, qr: null, secret: null };
      labels.push(cur);
    } else if (cur && m[1] === 'claim code') cur.code = m[2];
    else if (cur && m[1] === 'label QR') cur.qr = m[2];
    else if (cur && m[1] === 'factory secret') cur.secret = m[2];
  }
  return labels.filter((l) => l.code);
}

/** The pairing link for a label (vigil-cloud factory.rs's format; parameters in its order). */
export function pairingLink(origin, { serial, code, kind }) {
  const q = new URLSearchParams({ serial, code });
  if (kind) q.set('kind', kind);
  return `${origin.replace(/\/+$/, '')}/#/pair?${q.toString()}`;
}

/**
 * An installer's survey of a room node, as `--survey` gives it: the JSON of
 * vigil-contract's SensorPlacementValue, in the site-plan frame
 * (`{ position: [x, y, z], headingDeg, toleranceCm, surveyedBy }`), checked
 * as vigil-cloud's commissioning.rs checks it, unknown keys refused, so a
 * typo fails before any device is registered. Returns the value; throws on
 * a bad one.
 */
export function parseSurvey(text) {
  const v = JSON.parse(text);
  const keys = ['position', 'headingDeg', 'toleranceCm', 'surveyedBy'];
  if (!v || typeof v !== 'object' || Array.isArray(v)) throw new Error('a survey is a JSON object');
  const extra = Object.keys(v).filter((k) => !keys.includes(k));
  if (extra.length) throw new Error(`unknown survey key(s): ${extra.join(', ')}`);
  const finite = (n) => typeof n === 'number' && Number.isFinite(n);
  const p = v.position;
  if (!Array.isArray(p) || p.length !== 3 || !p.every(finite) || p[2] < 0)
    throw new Error('position: [x, y, z] metres on the site plan, z not below the floor');
  if (!finite(v.headingDeg))
    throw new Error('headingDeg: degrees counter-clockwise from the plan’s +x');
  if (!finite(v.toleranceCm) || v.toleranceCm <= 0)
    throw new Error('toleranceCm: a positive number');
  const by = typeof v.surveyedBy === 'string' ? v.surveyedBy.trim() : '';
  if (!by || [...by].length > 80) throw new Error('surveyedBy: who surveyed it (1-80 characters)');
  return {
    position: p,
    headingDeg: v.headingDeg,
    toleranceCm: v.toleranceCm,
    surveyedBy: v.surveyedBy,
  };
}

/** A QR code as a 0/1 module grid of `size`×`size` pixels (quiet zone included). */
export function qrPixels(text, size) {
  const hints = new Map([[zxing.EncodeHintType.MARGIN, 4]]);
  const m = new zxing.QRCodeWriter().encode(text, zxing.BarcodeFormat.QR_CODE, size, size, hints);
  const px = new Uint8Array(size * size);
  for (let y = 0; y < size; y++)
    for (let x = 0; x < size; x++) px[y * size + x] = m.get(x, y) ? 1 : 0;
  return px;
}

/**
 * A YUV4MPEG2 (4:2:0) video of `frames` identical frames, `w`×`h`, the QR
 * code of `text` in the middle on white, as Chromium's fake camera reads it.
 */
export function qrY4m(text, { w = 640, h = 480, size = 360, frames = 10 } = {}) {
  const px = qrPixels(text, size);
  const y = new Uint8Array(w * h).fill(235);
  const x0 = Math.floor((w - size) / 2);
  const y0 = Math.floor((h - size) / 2);
  for (let r = 0; r < size; r++)
    for (let c = 0; c < size; c++) if (px[r * size + c]) y[(y0 + r) * w + x0 + c] = 16;
  const chroma = new Uint8Array((w / 2) * (h / 2)).fill(128);
  const header = Buffer.from(`YUV4MPEG2 W${w} H${h} F10:1 Ip A1:1 C420jpeg\n`, 'ascii');
  const frame = Buffer.concat([Buffer.from('FRAME\n', 'ascii'), y, chroma, chroma]);
  return Buffer.concat([header, ...Array.from({ length: frames }, () => frame)]);
}

/**
 * A device's site-link key pair, as vigil-link reads it: X25519, each half
 * 32 bytes in hex (RFC 7748, the curve the site link's Noise IK uses).
 */
export function siteKeypair() {
  const { privateKey, publicKey } = generateKeyPairSync('x25519');
  const raw = (k) =>
    Buffer.from(
      k.export({ format: 'jwk' })[k.type === 'private' ? 'd' : 'x'],
      'base64url',
    ).toString('hex');
  return { private: raw(privateKey), public: raw(publicKey) };
}

/**
 * Browser side, as a page init script (`context.addInitScript(trackStages)`):
 * keeps a record of every 3D stage (SceneCanvas's wrapper, the element with
 * `data-quality`) in `globalThis.__walkStages.stages`: its label, when it was
 * mounted and removed, when it first carried `data-scene-ready="true"`, how
 * often that flipped back, and the page's frame count at mount and at ready
 * (from a requestAnimationFrame tick of its own), so a slow stage (few frames
 * per second) is told apart from a stuck one (frames, but never ready) or a
 * remounting one (several stages of one label). Self-contained: Playwright
 * sends its source to the page.
 */
export function trackStages() {
  const stages = [];
  let frames = 0;
  const tick = () => {
    frames += 1;
    globalThis.requestAnimationFrame(tick);
  };
  globalThis.requestAnimationFrame(tick);
  const records = new WeakMap();
  const isReady = (el) => el.getAttribute('data-scene-ready') === 'true';
  const track = (el) => {
    if (records.has(el)) return;
    const now = performance.now();
    const r = {
      label: el.getAttribute('aria-label') ?? '',
      mountedAt: now,
      framesAtMount: frames,
      readyAt: isReady(el) ? now : null,
      framesAtReady: isReady(el) ? frames : null,
      unready: 0,
      removedAt: null,
    };
    records.set(el, r);
    stages.push(r);
  };
  const within = (n) => [
    ...(n.matches('[data-quality]') ? [n] : []),
    ...n.querySelectorAll('[data-quality]'),
  ];
  globalThis.__walkStages = { stages, frames: () => frames, of: (el) => records.get(el) ?? null };
  new globalThis.MutationObserver((changes) => {
    for (const m of changes) {
      for (const n of m.addedNodes) if (n instanceof globalThis.Element) within(n).forEach(track);
      for (const n of m.removedNodes)
        if (n instanceof globalThis.Element)
          for (const el of within(n)) {
            const r = records.get(el);
            if (r && r.removedAt === null) r.removedAt = performance.now();
          }
      const r = m.type === 'attributes' ? records.get(m.target) : null;
      if (!r) continue;
      if (isReady(m.target) && r.readyAt === null) {
        r.readyAt = performance.now();
        r.framesAtReady = frames;
      } else if (!isReady(m.target) && r.readyAt !== null) r.unready += 1;
    }
  }).observe(globalThis.document, {
    subtree: true,
    childList: true,
    attributes: true,
    attributeFilter: ['data-scene-ready'],
  });
}

/**
 * One 3D stage's readiness in words, from what the walkthrough reads of it
 * before a shot: `{ label, ready, readyAfterS, fps, ageS, unready, mounts,
 * contextLost }` (seconds from mounting to ready and the page's frames per
 * second meanwhile; its age when not ready; flips back from ready; stages
 * of the same label mounted on the page so far).
 */
export function stageWords(s) {
  const n = (v) => (typeof v === 'number' && Number.isFinite(v) ? v.toFixed(1) : '?');
  const how = s.ready
    ? `ready ${n(s.readyAfterS)} s after mounting (${n(s.fps)} frames/s)`
    : `NOT ready ${n(s.ageS)} s after mounting${s.contextLost ? ', WebGL context lost' : ''}`;
  const more = [
    s.unready ? `flipped back from ready ${s.unready}×` : '',
    s.mounts > 1 ? `${s.mounts} stages of this label mounted on the page` : '',
  ].filter(Boolean);
  return `“${s.label}”: ${how}${more.length ? `; ${more.join('; ')}` : ''}`;
}
