/**
 * The staff app's floor plan (the one 2D plan docs/SITE_MAP.md allows): the
 * home drawn from the same model as the 3D miniature (each apartment's
 * confirmed map), the called apartment in the call's tone and every door out
 * of it marked. The way there from the staff station needs the home's common-area
 * map (the CommonAreas commissioning item), which the cloud does not hold
 * yet, so no route is drawn rather than a guessed one.
 */
import { toneColor, type Tone } from '@/ui/status';
import type { HomeModel } from '@/scene/tenant/careHomes';
import styles from '../Org.module.css';

const PAD_M = 0.6;

export function StaffPlan({
  home,
  apartmentId,
  tone,
}: {
  home: HomeModel;
  apartmentId: string;
  tone: Tone;
}) {
  const [x0, y0, x1, y1] = home.bounds;
  const w = x1 - x0 + 2 * PAD_M;
  const h = y1 - y0 + 2 * PAD_M;
  // Plan y points north; SVG y points down.
  const sx = (x: number) => x - x0 + PAD_M;
  const sy = (y: number) => y1 - y + PAD_M;
  const pts = (poly: readonly [number, number][]) => poly.map(([x, y]) => `${sx(x)},${sy(y)}`).join(' ');
  const called = home.apartments.find((a) => a.apartmentId === apartmentId);
  return (
    <svg
      className={styles.plan}
      viewBox={`0 0 ${w} ${h}`}
      role="img"
      aria-label={`Floor plan of ${home.name}${called ? `, ${called.label} highlighted` : ''}`}
    >
      {home.apartments.map((a) => {
        const on = a.apartmentId === apartmentId;
        return (
          <g key={a.apartmentId}>
            {a.floors.map((poly, i) => (
              <polygon
                key={i}
                points={pts(poly)}
                fill={on ? toneColor(tone) : 'var(--surface-raised, var(--surface))'}
                fillOpacity={on ? 0.35 : 1}
                stroke="none"
              />
            ))}
            {a.walls.map((wl, i) => {
              const dx = (Math.cos(wl.angle) * wl.length) / 2;
              const dy = (Math.sin(wl.angle) * wl.length) / 2;
              return (
                <line
                  key={i}
                  x1={sx(wl.centre[0] - dx)}
                  y1={sy(wl.centre[1] - dy)}
                  x2={sx(wl.centre[0] + dx)}
                  y2={sy(wl.centre[1] + dy)}
                  stroke={on ? toneColor(tone) : 'var(--ink-muted)'}
                  strokeWidth={Math.max(0.08, wl.thickness)}
                  strokeLinecap="square"
                />
              );
            })}
            <text
              x={sx(a.centre[0])}
              y={sy(a.centre[1])}
              textAnchor="middle"
              dominantBaseline="middle"
              fontSize={0.7}
              fill="var(--ink-primary)"
              fontWeight={on ? 600 : 400}
            >
              {a.label}
            </text>
          </g>
        );
      })}
      {called?.exits.map(([ex, ey], i) => (
        <g key={i}>
          <circle
            cx={sx(ex)}
            cy={sy(ey)}
            r={0.45}
            fill={toneColor(tone)}
            stroke="var(--surface)"
            strokeWidth={0.12}
          />
          <text
            x={sx(ex)}
            y={sy(ey) - 0.8}
            textAnchor="middle"
            fontSize={0.6}
            fill="var(--ink-primary)"
          >
            Door
          </text>
        </g>
      ))}
    </svg>
  );
}
