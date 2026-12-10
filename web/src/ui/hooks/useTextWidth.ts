import { useEffect, useMemo, useState } from 'react';

/** A label's type: its size in CSS px and its weight, in the site's own family (--font-sans). */
export interface LabelFont {
  px: number;
  weight: number;
}

/** A line of text's advance width in CSS px. */
export type TextWidth = (text: string) => number;

/** Characters' width, in em, of the estimate used until the font is measured. */
export const ESTIMATE_EM = 0.6;

/** A width from the characters' count alone: what a layout uses until the font is measured. */
export function estimateWidth(font: LabelFont): TextWidth {
  return (text) => text.length * font.px * ESTIMATE_EM;
}

/**
 * The width of a line of text in the site's own font at `font`, for SVG labels: SVG text neither
 * wraps nor shortens itself, so a layout that fits a label to a box must know how wide each line
 * is. A canvas measures it in the family the page's text uses (--font-sans) once document.fonts
 * has the face (the bundled Inter shows with font-display: swap, before it has loaded); until then,
 * and where there is no canvas (jsdom), estimateWidth. The layout probe's `outside` rule
 * (web/tools/lib/probeLayout.mjs) checks the drawn result.
 */
export function useTextWidth(font: LabelFont): TextWidth {
  const { px, weight } = font;
  const [measured, setMeasured] = useState<TextWidth | null>(null);
  useEffect(() => {
    const canvas = document.createElement('canvas');
    const ctx = typeof canvas.getContext === 'function' ? canvas.getContext('2d') : null;
    if (!ctx || !document.fonts) return undefined;
    const family =
      getComputedStyle(document.documentElement).getPropertyValue('--font-sans').trim() ||
      'sans-serif';
    const spec = `${weight} ${px}px ${family}`;
    let live = true;
    // A face that fails to load leaves the fallback the page draws with: the canvas measures that.
    void document.fonts
      .load(spec)
      .catch(() => [])
      .then(() => {
        if (!live) return;
        ctx.font = spec;
        setMeasured(() => (text: string) => ctx.measureText(text).width);
      });
    return () => {
      live = false;
    };
  }, [px, weight]);
  return useMemo(() => measured ?? estimateWidth({ px, weight }), [measured, px, weight]);
}
