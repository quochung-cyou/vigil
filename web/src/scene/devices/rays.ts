/** Encodings of the bedroom ray view, kept out of the component file (fast refresh). */

/** Opacity for a level relative to the direct sound, dB [D]: the amplitude ratio, floored so weak rays stay visible. */
export function rayOpacity(levelDb: number): number {
  return Math.min(0.9, Math.max(0.15, 10 ** (levelDb / 20)));
}

/**
 * The value of a CSS colour token such as `var(--viz-series-1)`, for three.js materials, which
 * cannot read CSS variables (they parse `var(...)` as white). tokens.css stays the one source;
 * a token that is not defined is an error, not a default. Plain colours pass through.
 */
export function resolveCssColor(value: string, root: Element = document.documentElement): string {
  const name = /^var\((--[\w-]+)\)$/.exec(value.trim())?.[1];
  if (!name) return value;
  const resolved = getComputedStyle(root).getPropertyValue(name).trim();
  if (!resolved) throw new Error(`CSS colour token ${name} is not defined`);
  return resolved;
}
