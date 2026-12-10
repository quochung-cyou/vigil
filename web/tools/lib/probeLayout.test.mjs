import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  baseWidths,
  cssModuleLocal,
  DESKTOP,
  keyText,
  layoutFinding,
  layoutKey,
  mediaWidths,
  narrowestBreakpoint,
  ownWidths,
  pageIdentity,
  PHONE,
  sampleHits,
  stableFindings,
  STICKER_ROUTE,
  summaryLine,
  systemViews,
  viewportOf,
  whereOf,
} from './probeLayout.mjs';

const web = resolve(import.meta.dirname, '../..');

const clipped = {
  kind: 'clipped',
  tag: 'span',
  cls: '_value_1i6c7_12 big',
  owner: null,
  text: '  Latency 12.5 ms\n on the product path ',
  axis: 'x',
  need: 206,
  have: 120,
  overflow: 'hidden',
};

describe('layout probe rules', () => {
  it('names an element by its CSS module local name, and an unnamed one by its owner', () => {
    expect(cssModuleLocal('_legend_1i6c7_1')).toBe('legend');
    expect(cssModuleLocal('plain')).toBe('plain');
    expect(whereOf(clipped)).toBe('span.value');
    expect(whereOf({ tag: 'text', cls: '', owner: { tag: 'svg', cls: '_chart_a1b2c_6' } })).toBe(
      'svg.chart text',
    );
    expect(whereOf({ tag: 'b', cls: '', owner: null })).toBe('b');
  });

  it('keys a hit by its route, width, kind, element and text, digits as #', () => {
    expect(keyText('Apartment 12   at 03:14')).toBe('Apartment ## at ##:##');
    expect(keyText('x'.repeat(60))).toBe(`${'x'.repeat(48)}…`);
    expect(layoutKey('/system', 760, clipped)).toBe(
      '/system@760: clipped: span.value "Latency ##.# ms on the product path"',
    );
    const cut = {
      ...clipped,
      kind: 'cut',
      axis: 'y',
      side: 'bottom',
      px: 18,
      ancestor: { tag: 'div', cls: '_card_a1b2c_4' },
    };
    expect(layoutKey('/', 1600, cut)).toBe(
      '/@1600: cut by div.card: span.value "Latency ##.# ms on the product path"',
    );
    expect(layoutKey('/', 760, { kind: 'page', need: 900, viewport: 760 })).toBe(
      '/@760: page wider than the viewport',
    );
  });

  it('says what it measured, for every kind', () => {
    const at = (hit, count) => layoutFinding('/r', 760, hit, count).message;
    expect(at(clipped)).toBe(
      'clipped at 760 px: span.value "Latency 12.5 ms on the product path": the text needs 206 px across, its box has 120 px (overflow-x: hidden)',
    );
    expect(at({ ...clipped, kind: 'ellipsis' }, 3)).toBe(
      'ellipsis at 760 px: span.value "Latency 12.5 ms on the product path": the text needs 206 px across, its box has 120 px and ends it with "…" (3 elements)',
    );
    expect(
      at({ ...clipped, kind: 'line-clamp', axis: 'y', need: 80, have: 40, clamp: '2' }),
    ).toMatch(/the text needs 80 px down, its box has 40 px \(-webkit-line-clamp: 2\)$/);
    const cut = {
      ...clipped,
      kind: 'cut',
      axis: 'y',
      side: 'bottom',
      px: 18,
      overflow: 'hidden',
      ancestor: { tag: 'div', cls: '_card_a1b2c_4' },
    };
    expect(at(cut)).toMatch(
      /^cut by div\.card at 760 px: .*: the text reaches 18 px past its bottom edge \(overflow-y: hidden\)$/,
    );
    expect(at({ ...clipped, kind: 'past', axis: 'x', from: 708, to: 939, viewport: 760 })).toMatch(
      /^past the viewport at 760 px: .*: the text spans 708 to 939 px across a 760 px viewport$/,
    );
    const squeezed = { ...clipped, kind: 'squeezed', lines: 15, words: 26, have: 58 };
    expect(at(squeezed)).toBe(
      'squeezed at 760 px: span.value "Latency 12.5 ms on the product path": the text wraps to 15 lines of 26 words in all, 58 px across',
    );
    expect(layoutKey('/t', 390, squeezed)).toBe(
      '/t@390: squeezed: span.value "Latency ##.# ms on the product path"',
    );
    const shortened = {
      kind: 'shortened',
      tag: 'text',
      cls: '_label_x1y2z_9',
      owner: null,
      text: 'Safety re…',
    };
    expect(at(shortened)).toBe(
      'shortened at 760 px: text.label "Safety re…": the text ends in "…", and SVG text neither wraps nor shortens itself: the page cut it',
    );
    expect(layoutKey('/hardware', 390, shortened)).toBe(
      '/hardware@390: shortened: text.label "Safety re…"',
    );
    const label = {
      kind: 'shortened',
      tag: 'span',
      cls: '_title_p4q5r_55',
      owner: null,
      text: 'Raspberry Pi 5 main compu…',
      full: "Raspberry Pi 5 main computer: the robot's QNX target",
      where: { tag: 'span', cls: '_caption_p4q5r_62' },
    };
    expect(at(label)).toBe(
      'shortened at 760 px: span.title "Raspberry Pi 5 main compu…": the text ends in "…", and the page holds it in full in span.caption: "Raspberry Pi 5 main computer: the robot\'s QNX target"',
    );
    expect(layoutKey('/system?focus=robot', 1600, label)).toBe(
      '/system?focus=robot@1600: shortened: span.title "Raspberry Pi # main compu…"',
    );
    expect(at({ ...label, where: { attr: 'title' } })).toMatch(
      /and the page holds it in full in its title: "Raspberry Pi 5 main computer/,
    );
    const outside = {
      kind: 'outside',
      tag: 'tspan',
      cls: '',
      owner: { tag: 'text', cls: '_label_x1y2z_9' },
      text: 'Camera deserializer (bay)',
      box: { tag: 'rect', cls: '_box_x1y2z_4' },
      side: 'right',
      px: 31,
      need: [122, 12],
      have: [60, 30],
    };
    expect(at(outside)).toBe(
      'outside rect.box at 760 px: text.label tspan "Camera deserializer (bay)": the text is 122 by 12 px, its box 60 by 30 px, and it reaches 31 px past the box\'s right edge',
    );
    expect(layoutKey('/hardware', 1600, outside)).toBe(
      '/hardware@1600: outside rect.box: text.label tspan "Camera deserializer (bay)"',
    );
    const slots = {
      kind: 'small-scroll',
      tag: 'div',
      cls: '_overlay_k3j2h_40',
      owner: null,
      text: '',
      have: 156,
      need: 2347,
      viewport: 664,
    };
    expect(at(slots)).toBe(
      "small scroll box at 760 px: div.overlay: it shows 156 px of its 2347 px of content (15.0 times its height), 23 % of the 664 px viewport's height",
    );
    expect(layoutKey('/', 390, slots)).toBe('/@390: small scroll box: div.overlay');
    const touching = {
      kind: 'touching',
      tag: 'text',
      cls: '',
      owner: { tag: 'svg', cls: '_chart_m3n4p_2' },
      text: '10.0 µs',
      other: { tag: 'text', cls: '', owner: { tag: 'svg', cls: '_chart_m3n4p_2' }, text: '100 µs' },
      gap: 1.25,
      space: 2.6,
    };
    expect(at(touching)).toBe(
      'touching at 760 px: svg.chart text "10.0 µs": the text lies 1.3 px from svg.chart text "100 µs" on its row, under a word space in its font (2.6 px)',
    );
    expect(at({ ...touching, gap: -4 })).toBe(
      'touching at 760 px: svg.chart text "10.0 µs": the text runs 4.0 px into svg.chart text "100 µs" on its row (a word space in its font is 2.6 px)',
    );
    expect(layoutKey('/perception', 390, touching)).toBe(
      '/perception@390: touching: svg.chart text "##.# µs"',
    );
    // Drawn in two directions: a slanted label through an upright one.
    expect(at({ ...touching, crosses: 11.96 })).toBe(
      'touching at 760 px: svg.chart text "10.0 µs": the text crosses svg.chart text "100 µs", drawn in another direction, by 12.0 px',
    );
    const wider = {
      kind: 'wider',
      tag: 'svg',
      cls: '_svg_w7x8y_1',
      owner: null,
      text: '',
      box: { tag: 'section', cls: '_panel_q1w2e_1' },
      side: 'right',
      px: 8,
      need: 326,
      have: 318,
    };
    expect(at(wider)).toBe(
      "wider than section.panel at 760 px: svg.svg: the SVG is 326 px across, the content box of section.panel 318 px, and it reaches 8 px past that box's right edge",
    );
    expect(layoutKey('/hardware', 390, wider)).toBe(
      '/hardware@390: wider than section.panel: svg.svg',
    );
    expect(at({ kind: 'page', need: 938, viewport: 760 })).toBe(
      'page wider than the viewport at 760 px: the page is 938 px wide in a 760 px viewport',
    );
    expect(layoutFinding('/r', 760, clipped)).toMatchObject({ id: 'SITE-02', check: 'layout' });
  });

  it('counts a hit only when every sample has it, with the last sample message and count', () => {
    const loader = { ...clipped, text: 'Opening the Demo home' };
    const wider = { ...clipped, need: 210 };
    const got = stableFindings('/r', 1600, [
      [clipped, loader],
      [wider, wider],
    ]);
    expect(got.map((f) => f.key)).toEqual([
      '/r@1600: clipped: span.value "Latency ##.# ms on the product path"',
    ]);
    expect(got[0].message).toMatch(/needs 210 px across.*\(2 elements\)$/);
    expect(stableFindings('/r', 1600, [])).toEqual([]);
  });

  it('takes a page by its path, the resident view lens, a sticker and a system level as pages of their own', () => {
    expect(pageIdentity('#/t/demo/s/home-1?t=137')).toBe('/t/demo/s/home-1');
    expect(pageIdentity('#/resident/r-1?t=3&lens=family')).toBe('/resident/r-1?lens=family');
    expect(pageIdentity(`#${STICKER_ROUTE}`)).toBe('/pair?serial=VRN-D0001');
    expect(pageIdentity('#/pair')).toBe('/pair');
    expect(pageIdentity('')).toBe('/');
    // The page writes the level back into the address, the slash escaped.
    expect(pageIdentity('#/system?focus=robot%2Fboard')).toBe('/system?focus=robot/board');
  });

  it("measures each of the system page's levels below the apartment, where its parts are labelled", () => {
    expect(systemViews(join(web, 'src'))).toEqual([
      '/system?focus=room-node',
      '/system?focus=room-node/board',
      '/system?focus=room-node/soc',
      '/system?focus=ceiling-radar',
      '/system?focus=robot',
      '/system?focus=robot/board',
      '/system?focus=robot/soc',
      '/system?focus=robot/safety',
      '/system?focus=pendant',
    ]);
  });

  it('reads the narrowest width from the media queries', () => {
    expect(
      mediaWidths(
        '@media (max-width: 1100px) {} @media (min-width: 600px) and (max-width: 900px) {}',
      ),
    ).toEqual([1100, 600, 900]);
    expect(
      mediaWidths('@media (prefers-reduced-motion: reduce) {} .a { max-width: 300px }'),
    ).toEqual([]);
    const src = mkdtempSync(join(tmpdir(), 'layout-css-'));
    mkdirSync(join(src, 'pages'));
    writeFileSync(
      join(src, 'pages/a.module.css'),
      '@media (max-width: 900px) { .a { color: red } }',
    );
    writeFileSync(join(src, 'b.css'), '@media (min-width: 480px) { .b { color: red } }');
    expect(narrowestBreakpoint(src)).toEqual({ width: 480, file: 'b.css' });
  });

  it("measures every page at a phone's width, and at a narrower breakpoint were there one", () => {
    expect(baseWidths({ width: 599, file: 'app/AppShell.module.css' })).toEqual([1600, 390]);
    expect(baseWidths({ width: 359, file: 'a.css' })).toEqual([1600, 390, 359]);
    expect(baseWidths(null)).toEqual([1600, 390]);
  });

  it("reads the site's own narrowest breakpoint: 599 px, the app shell's phone bar, above a phone", () => {
    const narrow = narrowestBreakpoint(join(web, 'src'));
    expect(narrow).toEqual({ width: 599, file: 'app/AppShell.module.css' });
    expect(baseWidths(narrow)).toEqual([DESKTOP.width, PHONE.width]);
  });

  it('keys and says a box that scrolls down and sideways by the box', () => {
    const box = {
      kind: 'sideways',
      tag: 'div',
      cls: '_overlay_k2j4h_40',
      owner: { tag: 'div', cls: '_stage_k2j4h_1' },
      text: '',
      need: 812,
      have: 720,
      tall: 1400,
      height: 600,
      overflow: ['auto', 'auto'],
      far: { tag: 'span', cls: '_bubble_d3v1c_24', owner: null, px: 92 },
      past: 2,
      first: {
        tag: 'li',
        cls: '',
        owner: { tag: 'ul', cls: '_rules_w1r3d_40' },
        text: 'Fuse  first',
      },
    };
    expect(layoutKey('/hardware', 760, box)).toBe(
      '/hardware@760: scrolls down and sideways: div.overlay',
    );
    const head =
      'scrolls down and sideways at 760 px: div.overlay: its content is 812 px across in its 720 px and 1400 px down in its 600 px (overflow-x: auto, overflow-y: auto)';
    expect(layoutFinding('/hardware', 760, box).message).toBe(
      `${head}; past its right edge: the farthest span.bubble by 92 px, and 2 element(s) with text, the first ul.rules li "Fuse first"`,
    );
    expect(layoutFinding('/hardware', 760, { ...box, past: 0, first: null }).message).toBe(
      `${head}; past its right edge: the farthest span.bubble by 92 px`,
    );
    expect(
      layoutFinding('/hardware', 760, { ...box, far: null, past: 0, first: null }).message,
    ).toBe(head);
  });

  it('keys and says a covered hit by the covering branch and the box that paints', () => {
    const covered = {
      ...clipped,
      kind: 'covered',
      by: { tag: 'aside', cls: '_right_x1y2z_9' },
      box: { tag: 'section', cls: '_panel_q1w2e_3 glass' },
      covered: 2,
      seen: 6,
      at: [400, 318],
      paint: 'rgba(24, 23, 21, 0.88)',
    };
    expect(layoutKey('/hardware', 760, covered)).toBe(
      '/hardware@760: covered by aside.right: span.value "Latency ##.# ms on the product path"',
    );
    expect(layoutFinding('/hardware', 760, covered).message).toBe(
      'covered by aside.right at 760 px: span.value "Latency 12.5 ms on the product path": 2 of 6 points of the text lie under section.panel (rgba(24, 23, 21, 0.88)), the first at 400, 318',
    );
  });

  it('counts an element once: its layout hit, else its covered hit', () => {
    const cover = { ...clipped, kind: 'covered' };
    const other = { ...cover, text: 'Another line' };
    expect(sampleHits([clipped], [cover, other])).toEqual([clipped, other]);
    expect(sampleHits([], [cover])).toEqual([cover]);
  });

  it("measures a phone's width at a phone's height, every other width at the desktop's", () => {
    expect(PHONE).toEqual({ width: 390, height: 664 });
    expect(viewportOf(390)).toEqual({ width: 390, height: 664 });
    expect(viewportOf(760)).toEqual({ width: 760, height: 1000 });
    expect(viewportOf(1600)).toEqual(DESKTOP);
  });

  it('ends with one summary line, naming the phone pages', () => {
    expect(summaryLine(12, 2, [1600, 760], 'swiftshader')).toBe(
      'layout: 12 finding(s) over 2 page(s) at 1600 and 760 px (swiftshader)',
    );
    expect(summaryLine(3, 30, [1600, 760], 'swiftshader', ['/pair'])).toBe(
      'layout: 3 finding(s) over 30 page(s) at 1600 and 760 px, and 390 px for /pair (swiftshader)',
    );
    expect(summaryLine(0, 12, [1600, 760], 'swiftshader', [], [[1064, 1]])).toBe(
      "layout: 0 finding(s) over 12 page(s) at 1600 and 760 px, and 1064 px on 1 page where a page's CSS switches layout (swiftshader)",
    );
    expect(
      summaryLine(
        0,
        12,
        [1600, 760],
        'swiftshader',
        ['/pair'],
        [
          [1101, 4],
          [1064, 6],
          [761, 2],
        ],
      ),
    ).toBe(
      "layout: 0 finding(s) over 12 page(s) at 1600 and 760 px, 1101 px on 4 pages, 1064 px on 6 pages and 761 px on 2 pages where a page's CSS switches layout, and 390 px for /pair (swiftshader)",
    );
    // The page-widths not ready on their second load (#265): counted, not measured.
    expect(summaryLine(0, 0, [1600], 'swiftshader', [], [], { count: 1, ms: 4000 })).toBe(
      'layout: 0 finding(s) over 0 page(s) at 1600 px (swiftshader); 1 page-width not measured: not ready after 4000 ms',
    );
    expect(summaryLine(2, 20, [1600], 'swiftshader', [], [], { count: 2, ms: 240000 })).toMatch(
      /; 2 page-widths not measured: not ready after 240000 ms$/,
    );
    // The bubbles and menus hidden at rest, and how many opened (#259); none: not said.
    const opened = { marked: 16, opened: 14 };
    expect(summaryLine(4, 2, [1600], 'swiftshader', [], [], null, opened)).toBe(
      'layout: 4 finding(s) over 2 page(s) at 1600 px (swiftshader); 14 of 16 bubble(s) and menu(s) opened',
    );
    expect(summaryLine(4, 2, [1600], 'swiftshader', [], [], { count: 1, ms: 4000 }, opened)).toBe(
      'layout: 4 finding(s) over 2 page(s) at 1600 px (swiftshader); 14 of 16 bubble(s) and menu(s) opened; 1 page-width not measured: not ready after 4000 ms',
    );
    expect(summaryLine(0, 1, [1600], 'swiftshader', [], [], null, { marked: 0, opened: 0 })).toBe(
      'layout: 0 finding(s) over 1 page(s) at 1600 px (swiftshader)',
    );
  });

  it('keys a hit in an open bubble or menu with its control, and says how it was opened', () => {
    const open = {
      how: 'click',
      control: { tag: 'button', cls: '_current_k3j4h_2' },
      label: 'Organisation: Demo 2',
    };
    expect(layoutKey('/', 390, { ...clipped, open })).toBe(
      '/@390 with button.current "Organisation: Demo #" open: clipped: span.value "Latency ##.# ms on the product path"',
    );
    expect(layoutFinding('/', 390, { ...clipped, open }).message).toBe(
      'clipped at 390 px, after clicking button.current "Organisation: Demo 2": span.value "Latency 12.5 ms on the product path": the text needs 206 px across, its box has 120 px (overflow-x: hidden)',
    );
    const hover = {
      ...open,
      how: 'hover',
      control: { tag: 'span', cls: '_anchor_t0o1p_1' },
      label: 'p95',
    };
    expect(layoutFinding('/', 760, { ...clipped, open: hover }).message).toMatch(
      /^clipped at 760 px, hovering span\.anchor "p95": span\.value /,
    );
    const unopened = {
      kind: 'unopened',
      tag: 'span',
      cls: '_trigger_b5n6m_1',
      text: 'False alert',
      how: 'hover',
      ms: 3000,
      why: 'its bubble stayed hidden',
    };
    expect(layoutFinding('/alarms', 1600, unopened)).toMatchObject({
      key: '/alarms@1600: did not open: span.trigger "False alert"',
      message:
        'did not open at 1600 px: span.trigger "False alert": hovered, it showed no bubble within 3000 ms (its bubble stayed hidden)',
    });
    const menu = {
      ...unopened,
      tag: 'button',
      how: 'click',
      why: 'its button stayed aria-expanded="false"',
    };
    expect(layoutFinding('/', 390, menu).message).toMatch(
      /: clicked, it showed no menu within 3000 ms \(its button stayed aria-expanded="false"\)$/,
    );
  });

  it("measures each layout a page's own width queries switch to at its narrow end", () => {
    expect(
      ownWidths([
        '(max-width: 1063px)',
        '(min-width: 1100px)',
        '(min-width: 600px) and (max-width: 900px)',
        '(prefers-reduced-motion: reduce)',
        'screen and (max-width: 1063px)',
      ]),
    ).toEqual([1100, 1064, 901, 600]);
    expect(ownWidths(['(max-width: 759.98px)', '(min-width: 47.5px)'])).toEqual([760, 48]);
    expect(ownWidths([])).toEqual([]);
  });

  it("measures the stage pages' floating side columns at their narrowest, 1064 px", () => {
    const css = readFileSync(join(web, 'src/pages/StageLayout.module.css'), 'utf8');
    const conditions = [...css.matchAll(/@media\s*([^{]+?)\s*\{/g)].map((m) => m[1]);
    expect(ownWidths(conditions)).toEqual([1064]);
  });
});
