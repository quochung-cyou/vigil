/**
 * StageLayout's breakpoint, derived: the stage pages' slots stack below the width two side columns
 * and the least free stage between them need (src/pages/StageLayout.module.css), and the whole
 * stage scrolls there, under an opaque top bar (src/app/TopBar.module.css). Here, beside the
 * layout probe that measures what it prevents, because a test under src reads a stylesheet as an
 * empty string (vitest does not load CSS) and has no node:fs.
 */
import { readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { FREE_VIEWPORT_MIN } from '../../src/scene/camera/stageFraming.ts';
import { STAGE_INSET_GAP } from '../../src/scene/camera/stageInsets.ts';
import { mediaBlock, ruleOf } from './cssBlocks.mjs';

const src = resolve(import.meta.dirname, '../../src');
const read = (rel) => readFileSync(join(src, rel), 'utf8');
const tokens = read('ui/tokens.css');

/** A length token of tokens.css, in px. */
function token(name) {
  const m = new RegExp(`${name}:\\s*(\\d+)px;`).exec(tokens);
  if (!m) throw new Error(`no ${name} in tokens.css`);
  return Number(m[1]);
}

/** The max-width of every @media query in a stylesheet, in px. */
function mediaMaxWidths(css) {
  return [...css.matchAll(/@media\s*\(max-width:\s*(\d+)px\)/g)].map((m) => Number(m[1]));
}

describe("StageLayout's breakpoint", () => {
  // The floating layout holds while the nav rail, the overlay's inset on each side, two side
  // columns and a gap on each side of the least free stage the framing works with fit across.
  const nav = token('--nav-width');
  const inset = token('--space-5');
  const column = token('--side-panel-width');
  const need = nav + 2 * (inset + column + STAGE_INSET_GAP) + FREE_VIEWPORT_MIN;

  it('is the width two columns and the least free stage need: 1064 px', () => {
    expect([nav, inset, column, STAGE_INSET_GAP, FREE_VIEWPORT_MIN]).toEqual([
      80, 20, 360, 12, 200,
    ]);
    expect(need).toBe(1064);
  });

  it('stacks the slots below it, and only there; the resident view and the top bar follow it', () => {
    expect(mediaMaxWidths(read('pages/StageLayout.module.css'))).toEqual([need - 1]);
    expect(mediaMaxWidths(read('pages/resident/ResidentPage.module.css'))).toEqual([need - 1]);
    // The top bar's other query is the phone's (navBreakpoint.test.mjs).
    expect(mediaMaxWidths(read('app/TopBar.module.css'))).toEqual([need - 1, 599]);
  });

  it('scrolls the whole stage below it, the slots at their full height, between the bars', () => {
    const stack = mediaBlock(read('pages/StageLayout.module.css'), `(max-width: ${need - 1}px)`);
    // One scroll, the stage's: the slots take their full height under the scene (#261: in an area
    // of their own they had what the scene left them).
    expect(ruleOf(stack, '.stage')).toMatch(/overflow-y: auto;/);
    expect(ruleOf(stack, '.overlay')).toMatch(/flex: none;/);
    expect(ruleOf(stack, '.overlay')).not.toMatch(/overflow/);
    // It ends above the playback bar; under the top bar, which hides what passes under it.
    expect(ruleOf(stack, '.stage[data-playback]')).toMatch(/bottom: var\(--stage-bottom\);/);
    // The scene keeps the top of the stage: at least half of it, flexing no smaller.
    expect(ruleOf(stack, '.scene')).toMatch(/flex: 1 0 auto;/);
    expect(ruleOf(stack, '.scene')).toMatch(
      /min-height: max\(calc\(var\(--stage-top\) \+ 240px\), 50%\);/,
    );
    const bar = ruleOf(
      mediaBlock(read('app/TopBar.module.css'), `(max-width: ${need - 1}px)`),
      '.floating',
    );
    expect(bar).toMatch(/background: var\(--page\);/);
    expect(bar).toMatch(/pointer-events: auto;/);
  });

  it('never lays three columns side by side below it', () => {
    const across = need - 1 - nav - 2 * inset;
    expect(3 * column + 2 * token('--space-3')).toBeGreaterThan(across);
    expect(2 * column + token('--space-3')).toBeLessThanOrEqual(across);
  });
});
