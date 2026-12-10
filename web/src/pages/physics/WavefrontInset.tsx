/**
 * The radar's carrier magnified at the chest: a 30 mm stretch of the beam
 * where it meets the resident, drawn to a stated scale. Wavefronts one
 * wavelength apart (from the radar configuration), drifting outward slowed
 * by a stated factor; the chest surface moving with the resident's recorded
 * chest excursion, true size (a breath moves it about one wavelength, which
 * is why the radar measures breathing from the carrier's phase).
 * Updated from requestAnimationFrame through refs; React renders it once.
 */
import { useEffect, useMemo, useRef } from 'react';
import type { CeilingRadar } from '@/data/radar/ceilingRadar';
import { formatNumber } from '@/lib/format';
import {
  formatPowerOfTen,
  frontPhase,
  INSET_PROBE,
  INSET_WINDOW_M,
  magnification,
  slowdown,
} from '@/scene/physics/wavefronts';
import { PALETTE } from '@/scene/materials/palette';
import styles from './WavefrontInset.module.css';

const W = 260;
const H = 180;
/** Where the chest surface rests, from the top (the antenna is above). */
const CHEST_Y = H * 0.72;
/** Scale bar, metres. */
const BAR_M = 0.01;

export function WavefrontInset({ radar }: { radar: CeilingRadar }) {
  const pxPerM = H / INSET_WINDOW_M;
  const lambdaPx = radar.wavelengthM * pxPerM;
  const fronts = useMemo(() => Math.ceil(CHEST_Y / lambdaPx) + 2, [lambdaPx]);
  const svg = useRef<SVGSVGElement>(null);
  const frontGroup = useRef<SVGGElement>(null);
  const chest = useRef<SVGGElement>(null);
  const zoom = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    let frame = 0;
    let lastText = -1;
    const loop = (now: number) => {
      const t = now / 1000;
      const breathPx = INSET_PROBE.breathM * pxPerM;
      // Fronts drift away from the antenna (downward); the chest rises (up) as breathM grows.
      frontGroup.current?.setAttribute('transform', `translate(0 ${frontPhase(t) * lambdaPx})`);
      chest.current?.setAttribute('transform', `translate(0 ${-breathPx})`);
      if (zoom.current && now - lastText > 500) {
        lastText = now;
        // The drawing scales with the panel: its on-screen pixels per metre.
        const onScreen = svg.current ? (svg.current.clientHeight / H) * pxPerM : pxPerM;
        const n = magnification(onScreen, INSET_PROBE.viewPxPerM);
        zoom.current.textContent = n === null ? '×…' : `×${Math.round(n)}`;
      }
      frame = requestAnimationFrame(loop);
    };
    frame = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(frame);
  }, [pxPerM, lambdaPx]);

  const lambdaMm = radar.wavelengthM * 1000;
  const barPx = BAR_M * pxPerM;
  // Bracket one wavelength between two fronts above the chest.
  const bracketTop = CHEST_Y - 3 * lambdaPx;
  return (
    <figure className={styles.inset} aria-label="The radar carrier magnified at the chest">
      <figcaption className={styles.head}>
        <span className={styles.title}>
          At the chest <span ref={zoom}>×…</span> · λ = {formatNumber(lambdaMm, 2)} mm
        </span>
        <span className={styles.sub}>magnified over the 3D view, to the scale bar</span>
      </figcaption>
      <svg
        ref={svg}
        width={W}
        height={H}
        viewBox={`0 0 ${W} ${H}`}
        className={styles.svg}
        role="img"
        aria-label={`Wavefronts ${formatNumber(lambdaMm, 2)} mm apart above the chest surface`}
      >
        <defs>
          <clipPath id="wavefront-air">
            <rect x={0} y={0} width={W} height={H} />
          </clipPath>
        </defs>
        <g clipPath="url(#wavefront-air)">
          <g ref={frontGroup}>
            {Array.from({ length: fronts }, (_, i) => {
              const y = CHEST_Y - (i + 1) * lambdaPx;
              return (
                <line
                  key={i}
                  x1={0}
                  x2={W}
                  y1={y}
                  y2={y}
                  stroke={PALETTE.radar}
                  strokeWidth={1.6}
                  strokeOpacity={0.85}
                />
              );
            })}
          </g>
          <g ref={chest}>
            <rect x={0} y={CHEST_Y} width={W} height={H} fill={PALETTE.resident} fillOpacity={0.28} />
            <line x1={0} x2={W} y1={CHEST_Y} y2={CHEST_Y} stroke={PALETTE.resident} strokeWidth={2} />
          </g>
        </g>
        <g className={styles.ink}>
          <line x1={W - 34} x2={W - 34} y1={bracketTop} y2={bracketTop + lambdaPx} />
          <line x1={W - 38} x2={W - 30} y1={bracketTop} y2={bracketTop} />
          <line x1={W - 38} x2={W - 30} y1={bracketTop + lambdaPx} y2={bracketTop + lambdaPx} />
          <text x={W - 42} y={bracketTop + lambdaPx / 2 + 3} textAnchor="end">
            λ
          </text>
          <line x1={10} x2={10 + barPx} y1={H - 10} y2={H - 10} strokeWidth={2} />
          <text x={10 + barPx + 6} y={H - 6}>
            {BAR_M * 1000} mm
          </text>
          <text x={10} y={CHEST_Y + 16}>
            chest, recorded excursion, true size
          </text>
        </g>
      </svg>
      <p className={styles.note}>
        Fronts drift outward slowed {formatPowerOfTen(slowdown(radar))}× (the carrier runs at{' '}
        {formatNumber(radar.carrierHz / 1e9, 1)} GHz). The chest moves in real time. Beam to scale
        in the 3D view: {formatNumber(radar.hpbwDeg, 1)}° half-power width from the{' '}
        {radar.lensDiameterM * 1000} mm lens; rings at the {radar.numPoints} configured range points
        every {formatNumber(radar.stepLength * radar.pointSpacingM * 1000, 0)} mm.
      </p>
    </figure>
  );
}
