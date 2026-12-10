/**
 * The app shell's phone breakpoint: below 600 px the nav rail is a bar across the top with a menu
 * (src/app/NavRail.module.css) and the top bar's clock and status a row under its title
 * (src/app/TopBar.module.css). 600 px is the compact width class's upper bound
 * (developer.android.com, "Use window size classes": compact width < 600dp, "99.96% of phones in
 * portrait"; the navigation rail from there). Here, beside the layout probe that measures both
 * layouts, because a test under src reads a stylesheet as an empty string.
 */
import { readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { mediaBlock, ruleOf } from './cssBlocks.mjs';
import { baseWidths, cssFiles, narrowestBreakpoint, ownWidths, PHONE } from './probeLayout.mjs';

const src = resolve(import.meta.dirname, '../../src');
const read = (rel) => readFileSync(join(src, rel), 'utf8');

/** The compact width class's upper bound, in CSS px. */
const COMPACT_BELOW = 600;

/** The width conditions of every @media query in a stylesheet. */
function widthQueries(css) {
  return [...css.matchAll(/@media\s*([^{]*?(?:max|min)-width[^{]*?)\s*\{/g)].map((m) => m[1]);
}

/** A length token of tokens.css, in px. */
function token(name) {
  const m = new RegExp(`${name}:\\s*(\\d+)px;`).exec(read('ui/tokens.css'));
  if (!m) throw new Error(`no ${name} in tokens.css`);
  return Number(m[1]);
}

describe("the app shell's phone breakpoint", () => {
  const query = `(max-width: ${COMPACT_BELOW - 1}px)`;
  const copies = [
    'app/AppShell.module.css',
    'app/NavRail.module.css',
    'app/OrgSwitcher.module.css',
    'app/TopBar.module.css',
  ];
  const phone = (f) => mediaBlock(read(f), query);

  it('is the same query in the shell, the rail, the switcher and the top bar, and nowhere else', () => {
    // The top bar's other query is StageLayout's (stageBreakpoint.test.mjs).
    const others = { 'app/TopBar.module.css': ['(max-width: 1063px)'] };
    for (const f of copies) expect(widthQueries(read(f)), f).toEqual([...(others[f] ?? []), query]);
    const holders = cssFiles(src)
      .filter(([, css]) => widthQueries(css).includes(query))
      .map(([f]) => f);
    expect(holders).toEqual(copies);
  });

  it("measures every page at a phone's width, in the bar layout, and the rail's at 600 px", () => {
    expect(PHONE.width).toBeLessThan(COMPACT_BELOW);
    // The bar's breakpoint is the narrowest the CSS names, above a phone's width: the probe's
    // widths for every page are the desktop's and the phone's, and, as the query selects the rail
    // on every page, the narrow end of the rail's layout.
    const narrow = narrowestBreakpoint(src);
    expect(narrow).toEqual({ width: COMPACT_BELOW - 1, file: 'app/AppShell.module.css' });
    expect(baseWidths(narrow)).toEqual([1600, PHONE.width]);
    expect(ownWidths([query])).toEqual([COMPACT_BELOW]);
  });

  // 44 px: WCAG 2.2's 2.5.5 Target Size (Enhanced), 44 by 44 CSS px.
  it('holds a 44 px touch target for the brand, the menu button and each item, inside the bar', () => {
    expect(token('--nav-bar-height')).toBe(56);
    expect(token('--nav-bar-height')).toBeGreaterThan(44);
    const rail = phone('app/NavRail.module.css');
    for (const s of ['.brand', '.menuButton', '.link'])
      expect(ruleOf(rail, s), s).toMatch(/min-height: 44px;/);
    expect(ruleOf(phone('app/OrgSwitcher.module.css'), '.current')).toMatch(/min-height: 44px;/);
  });

  it("puts the top bar's clock and status on a row under the title, which takes the full width", () => {
    const bar = phone('app/TopBar.module.css');
    expect(ruleOf(bar, '.bar')).toMatch(/flex-wrap: wrap;/);
    expect(ruleOf(bar, '.titles')).toMatch(/flex: 1 1 100%;/);
    expect(ruleOf(bar, '.title')).toMatch(/white-space: normal;/);
    expect(ruleOf(bar, '.right')).toMatch(/flex-wrap: wrap;/);
  });
});
