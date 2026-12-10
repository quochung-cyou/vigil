import { useMemo, useState } from 'react';
import type { WiringView } from '@/data/contract';
import { Panel } from '@/ui/Panel';
import { InfoHint } from '@/dashboard/devices/InfoHint';
import { useElementSize } from '@/ui/hooks/useElementSize';
import { useTextWidth } from '@/ui/hooks/useTextWidth';
import { shownDesignText } from './designText';
import { linksOf } from './wiring';
import { LABEL_FONT, LINE_H, MAX_WIDTH, layoutWiring, type PlacedNode } from './wiringLayout';
import styles from './WiringDiagram.module.css';

function curve(a: PlacedNode, b: PlacedNode): string {
  const [top, bottom] = a.y <= b.y ? [a, b] : [b, a];
  const x1 = top.x + top.w / 2;
  const x2 = bottom.x + bottom.w / 2;
  if (top.y === bottom.y) {
    const y = top.y + top.h;
    return `M${x1},${y} C${x1},${y + 16} ${x2},${y + 16} ${x2},${y}`;
  }
  const y1 = top.y + top.h;
  const y2 = bottom.y;
  const my = (y1 + y2) / 2;
  return `M${x1},${y1} C${x1},${my} ${x2},${my} ${x2},${y2}`;
}

/**
 * Power and data wiring from the hardware export, each part by its full name; hover a part to light
 * its links. Laid out at its panel's width, MAX_WIDTH at most.
 */
export function WiringDiagram({ wiring }: { wiring: WiringView }) {
  const textWidth = useTextWidth(LABEL_FONT);
  const [frame, { width: room }] = useElementSize<HTMLDivElement>();
  // Before the first measure the room is 0: the widest layout, until the panel says its width.
  const width = Math.min(MAX_WIDTH, Math.floor(room)) || MAX_WIDTH;
  const { nodes, height } = useMemo(
    () => layoutWiring(wiring, width, textWidth),
    [wiring, width, textWidth],
  );
  const [focus, setFocus] = useState<string | null>(null);
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const lit = new Set(focus ? linksOf(wiring, focus).map((l) => `${l.from}-${l.to}`) : []);
  const focused = focus ? byId.get(focus) : undefined;
  return (
    <Panel
      title="Wiring"
      aside={
        <InfoHint label="Wiring rules">
          <ul className={styles.rules}>
            {wiring.rules.map((r) => (
              <li key={r}>{r}</li>
            ))}
          </ul>
        </InfoHint>
      }
    >
      <div ref={frame}>
        <svg
          width={width}
          height={height + 18}
          className={styles.svg}
          role="img"
          aria-label="Robot power and data wiring"
        >
          {wiring.links.map((link) => {
            const a = byId.get(link.from);
            const b = byId.get(link.to);
            if (!a || !b) return null;
            const key = `${link.from}-${link.to}`;
            return (
              <path
                key={key}
                d={curve(a, b)}
                className={styles.link}
                data-kind={link.kind}
                data-lit={lit.has(key) || undefined}
              >
                <title>{`${a.label} → ${b.label}: ${link.bus}${link.note && shownDesignText(link.note) ? ` (${shownDesignText(link.note)})` : ''}`}</title>
              </path>
            );
          })}
          {nodes.map((n) => (
            <g
              key={n.id}
              transform={`translate(${n.x},${n.y})`}
              onPointerEnter={() => setFocus(n.id)}
              onPointerLeave={() => setFocus((f) => (f === n.id ? null : f))}
            >
              <rect
                width={n.w}
                height={n.h}
                rx={7}
                className={styles.box}
                data-kind={n.kind}
                data-lit={focus === n.id || undefined}
              >
                <title>{`${n.label}: ${n.part}`}</title>
              </rect>
              <text
                x={n.w / 2}
                y={n.h / 2 - ((n.lines.length - 1) * LINE_H) / 2}
                textAnchor="middle"
                dominantBaseline="central"
                fontSize={LABEL_FONT.px}
                fontWeight={LABEL_FONT.weight}
                className={styles.label}
              >
                {n.lines.map((line, i) => (
                  <tspan key={`${i}-${line}`} x={n.w / 2} dy={i === 0 ? 0 : LINE_H}>
                    {line}
                  </tspan>
                ))}
              </text>
            </g>
          ))}
        </svg>
      </div>
      <div className={styles.focus} aria-live="polite">
        {focused
          ? linksOf(wiring, focused.id)
              .map(
                (l) =>
                  `${l.from === focused.id ? '→' : '←'} ${byId.get(l.from === focused.id ? l.to : l.from)?.label ?? ''}: ${l.bus}`,
              )
              .join(' · ')
          : `${wiring.nodes.length} parts, ${wiring.links.length} links. Hover a part.`}
      </div>
    </Panel>
  );
}
