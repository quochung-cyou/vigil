/**
 * The layout probe's rules, for tools/probe_layout.mjs: text on a page that is clipped, overflows
 * or is squeezed, SVG text shortened to fit, outside its box or touching another, an SVG wider
 * than its box, HTML text a script shortened, and boxes that scroll down and also sideways or in
 * too small a window.
 * `measureLayout` and `measureCovered` run inside the page (page.evaluate); everything else is pure, tested in
 * probeLayout.test.mjs (no browser: tools/browsers/gl_guard.py keeps browsers out of vitest).
 *
 * What counts, on each text-bearing element (one with a non-blank text node of its own, HTML or
 * SVG, visible: it has a box, `visibility: visible`, no `opacity: 0` on it or an ancestor; form
 * controls and visually-hidden text left out), with the text's own extent (its text nodes'
 * rects) and a tolerance of 1 px:
 *   clipped       its own overflow-x or overflow-y is hidden or clip, and its content is wider
 *                 (scrollWidth > clientWidth) or taller on that axis
 *   ellipsis      the same across, with text-overflow: ellipsis (the rest shown as "…")
 *   line-clamp    -webkit-line-clamp set, and the content taller than the box
 *   cut by X      the text reaches outside X, a box that clips it (overflow hidden or clip, an SVG's
 *                 default) on its containing-block chain, before the first box that scrolls on
 *                 that axis (whose content can be scrolled to)
 *   past the viewport   the text reaches past the viewport's left or right edge
 *   shortened     SVG text that ends in "…" (or "..."): SVG text neither wraps nor shortens itself,
 *                 so an ellipsis at its end is the page's own cut (#260: the wiring diagram's
 *                 "Safety re…" for "Safety relay"). And HTML text that ends in "…" (or "...") while
 *                 the page holds it in full beside it: in its title or aria-label, or in an element
 *                 its parent holds, shown or not (a caption a hover opens), that begins with the
 *                 same words and goes on. A script cut it (CSS's own cut is the ellipsis above;
 *                 #263: the system stage's 3D labels, cut at 26 characters). HTML text that ends
 *                 in "…" with nothing fuller beside it ("Loading…") is not judged
 *   outside X     SVG text that reaches past X, the shape drawn behind it as its box: in the group
 *                 that holds the text, a painted rect, circle, ellipse or polygon before it whose box
 *                 the text's middle line crosses (the one it overlaps most; X's box for a circle, an
 *                 ellipse or a polygon). Text over no such shape (an axis label, a label beside its
 *                 mark) is not judged
 *   touching      SVG text beside another text of the same SVG on its row (their extents overlap
 *                 down by half the shorter one's height or more) less than a word space from it
 *                 across, or running into it: the advance of a space in the font of the one whose
 *                 space is the smaller, at its size on screen (canvas measureText). A heuristic, no
 *                 standard names a least gap between two labels: closer than a word space, they
 *                 read as one. The lines and runs of one text element are one label; each pair is
 *                 judged once, on the one first in the page. Labels drawn turned (slanted column
 *                 headers) are measured along their own line and at a right angle to it. Two drawn
 *                 in different directions are on no row together; they touch when their boxes
 *                 cross by more than the tolerance (a slanted header through an upright label)
 *   squeezed      the text wraps into a column a word or two wide: 4 lines or more of fewer than
 *                 2 words each on average (a heuristic, no standard names a narrowest line; #256:
 *                 the top bar's scenario line beside the clock on a phone, a word a line). Lines
 *                 of the text's own breaks (white-space pre and the like) and SVG text are left out
 *   page wider than the viewport   once per page: the page itself scrolls sideways
 *   scrolls down and sideways   once per box: a box whose content scrolls down (overflow-y auto or
 *                 scroll, the content taller than it) is also wider than it, and its overflow-x
 *                 scrolls (CSS makes a visible one auto): what lies past its side edge is out of
 *                 view, and a list that scrolls down does not ask to be scrolled sideways. The cut
 *                 rule stops at a box that scrolls, so this is the rule that sees it. A strip that
 *                 scrolls only sideways (as tall as its content) is not one
 *   small scroll box   once per box, at any width: a box that scrolls down shows less than a
 *                 third of its content (the content three times its height or more) in a window
 *                 under 60 % of the viewport's height. Both are heuristics, no standard names a
 *                 least scroll window; they sit in the gaps of the site's own boxes (#261). The
 *                 stage pages' stacked slots, each set in an area of its own under the scene,
 *                 showed 2 to 25 % of their content (4.0 to 51 times their height) in 17 to 49 %
 *                 of the viewport, at 390 and 600 px: the care home's 156 px of 2347 on a phone,
 *                 the hardware page's 448 of 7568 at 600 px. Every other box on the site that
 *                 scrolls down is 72 % of the viewport tall or more, and scrolls by design: a
 *                 stage page's own scroll where its slots stack (72 to 100 %), the floating side
 *                 columns (77 to 91 %), a page's main column (81 to 94 %). 60 % lies between the
 *                 two. A box that shows a third of what it holds or more is read in at most three
 *                 of its windows
 *   wider than X  once per SVG: an SVG in the flow (not placed absolutely; the outermost, not one
 *                 inside another) whose box reaches past the content box of X, the first box on
 *                 its containing-block chain it passes, up to the first that clips or scrolls
 *                 across. Not when X scrolls across by design: its own CSS (its style attribute, or
 *                 a rule that selects it) sets its overflow-x to auto or scroll, as a strip holding
 *                 a wide chart does; CSS also turns a visible overflow-x to auto beside an
 *                 overflow-y that scrolls, and such a box was not made to scroll sideways
 *   covered by X  an opaque box of X, or text of X, lies over the text where the visitor would
 *                 see it, and scrolling cannot move it out from under (measureCovered says how)
 * An element is counted once, under the first kind that applies (covered last); the kinds a
 * box has (the page's, a scroll box's two, an SVG's) are keyed by the box.
 */
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

/** The id of every layout finding (docs/audit/2026-11-12/ROUTING.md). */
export const LAYOUT_ID = 'SITE-02';

/** The desktop viewport: the one the claims probe loads every page at. */
export const DESKTOP = { width: 1600, height: 1000 };

/** The height of the narrow viewport too. */
export const HEIGHT = DESKTOP.height;

/**
 * A sticker's pairing link, as a phone's camera opens it (the onboarding QR tests' room node,
 * claimQr.test.ts): the pairing page's own view of a sticker, beside the bare link's.
 */
export const STICKER_ROUTE = '/pair?serial=VRN-D0001&code=ABCD-EFGH-JKMN-PQRS&kind=RoomNode';

/**
 * The system page's levels below the apartment it opens on, as `/system?focus=<level>` (FocusId in
 * src/data/system/systemFocus.ts): each frames a device, a board or a chip and labels its parts
 * in 3D, which the page at rest does not show.
 */
export function systemViews(srcDir) {
  const ts = readFileSync(join(srcDir, 'data/system/systemFocus.ts'), 'utf8');
  const m = /export type FocusId =([^;]+);/.exec(ts);
  if (!m) throw new Error('no FocusId in data/system/systemFocus.ts');
  return [...m[1].matchAll(/'([a-z/-]+)'/g)]
    .map((x) => x[1])
    .filter((id) => id !== 'apartment')
    .map((id) => `/system?focus=${id}`);
}

/**
 * A phone in portrait: the narrow end of the compact width class (below 600 px, developer.android.com
 * "Use window size classes"; the app shell's phone bar, app/NavRail.module.css), where every page is
 * measured. 390 x 664 CSS px is Playwright 1.65's "iPhone 14" descriptor (playwright-core: screen
 * 390 x 844, viewport 390 x 664, deviceScaleFactor 3); Apple's iPhone 14 Tech Specs
 * (support.apple.com/en-us/111850) give its display as 2532 by 1170 pixels, 1170 / 3 = 390 CSS px
 * across.
 */
export const PHONE = { width: 390, height: 664 };

/**
 * The widths every page is measured at: the desktop's and a phone's (the narrow end of the layout
 * below the site's narrowest breakpoint, the phone bar's 600 px), and the narrowest width the site's
 * CSS names (`narrow`, narrowestBreakpoint's) too when it is narrower than a phone's: a layout
 * there, below any phone we measure.
 */
export function baseWidths(narrow) {
  const out = [DESKTOP.width, PHONE.width];
  if (narrow && narrow.width < PHONE.width) out.push(narrow.width);
  return out;
}

/** The viewport a width is measured in: the phone's height at the phone's width, else HEIGHT. */
export function viewportOf(width) {
  return { width, height: width === PHONE.width ? PHONE.height : HEIGHT };
}

/** Characters of an element's text kept in a key; digits there are written as `#`. */
export const KEY_TEXT = 48;

/** A CSS module class as vite builds it (`_value_1i6c7_12`) gives its local name (`value`). */
export function cssModuleLocal(cls) {
  const m = /^_([A-Za-z][A-Za-z0-9]*)_[0-9a-z]{5}_\d+$/.exec(cls);
  return m ? m[1] : cls;
}

/** An element as a key names it: `tag.class` (its first class's local name), or `tag`. */
export function elementName(el) {
  const first = (el.cls ?? '').split(/\s+/).find(Boolean);
  return first ? `${el.tag}.${cssModuleLocal(first)}` : el.tag;
}

/** Where a hit is: the element's name, or its nearest named owner's and its tag. */
export function whereOf(hit) {
  if ((hit.cls ?? '').trim() || !hit.owner) return elementName(hit);
  return `${elementName(hit.owner)} ${hit.tag}`;
}

/** Whitespace collapsed. */
export function plainText(text) {
  return text.replace(/\s+/g, ' ').trim();
}

/** An element's text as its key holds it: whitespace collapsed, cut at KEY_TEXT, digits as `#`. */
export function keyText(text) {
  const t = plainText(text);
  const cut = t.length > KEY_TEXT ? `${t.slice(0, KEY_TEXT)}…` : t;
  return cut.replace(/\d/g, '#');
}

/** The text a message quotes: whitespace collapsed, cut at 80 characters. */
export function quoteText(text) {
  const t = plainText(text);
  return t.length > 80 ? `${t.slice(0, 80)}…` : t;
}

/** The kind as the key and the message say it. */
export function kindLabel(hit) {
  if (hit.kind === 'cut') return `cut by ${elementName(hit.ancestor)}`;
  if (hit.kind === 'covered') return `covered by ${elementName(hit.by)}`;
  if (hit.kind === 'outside') return `outside ${elementName(hit.box)}`;
  if (hit.kind === 'wider') return `wider than ${elementName(hit.box)}`;
  return KIND_LABELS[hit.kind];
}

const KIND_LABELS = {
  clipped: 'clipped',
  ellipsis: 'ellipsis',
  'line-clamp': 'line-clamp',
  past: 'past the viewport',
  shortened: 'shortened',
  touching: 'touching',
  squeezed: 'squeezed',
  page: 'page wider than the viewport',
  sideways: 'scrolls down and sideways',
  'small-scroll': 'small scroll box',
  unopened: 'did not open',
};

/** The kinds that are a box's (named by the box, no text in the key), not an element's text. */
const BOX_KINDS = new Set(['page', 'sideways', 'small-scroll', 'wider']);

const AXIS = { x: 'across', y: 'down' };

/** What a hit measured, in words. */
export function detailOf(hit) {
  switch (hit.kind) {
    case 'clipped':
      return `the text needs ${hit.need} px ${AXIS[hit.axis]}, its box has ${hit.have} px (overflow-${hit.axis}: ${hit.overflow})`;
    case 'ellipsis':
      return `the text needs ${hit.need} px across, its box has ${hit.have} px and ends it with "…"`;
    case 'line-clamp':
      return `the text needs ${hit.need} px down, its box has ${hit.have} px (-webkit-line-clamp: ${hit.clamp})`;
    case 'cut':
      return `the text reaches ${hit.px} px past its ${hit.side} edge (overflow-${hit.axis}: ${hit.overflow})`;
    case 'past':
      return `the text spans ${hit.from} to ${hit.to} px ${AXIS[hit.axis]} a ${hit.viewport} px viewport`;
    case 'shortened':
      if (hit.full) {
        const where = hit.where.attr ? `its ${hit.where.attr}` : elementName(hit.where);
        return `the text ends in "…", and the page holds it in full in ${where}: "${quoteText(hit.full)}"`;
      }
      return 'the text ends in "…", and SVG text neither wraps nor shortens itself: the page cut it';
    case 'outside':
      return `the text is ${hit.need[0]} by ${hit.need[1]} px, its box ${hit.have[0]} by ${hit.have[1]} px, and it reaches ${hit.px} px past the box's ${hit.side} edge`;
    case 'touching': {
      const other = `${whereOf(hit.other)} "${quoteText(hit.other.text)}"`;
      if (hit.crosses !== undefined)
        return `the text crosses ${other}, drawn in another direction, by ${hit.crosses.toFixed(1)} px`;
      const space = `a word space in its font is ${hit.space.toFixed(1)} px`;
      return hit.gap < 0
        ? `the text runs ${(-hit.gap).toFixed(1)} px into ${other} on its row (${space})`
        : `the text lies ${hit.gap.toFixed(1)} px from ${other} on its row, under a word space in its font (${hit.space.toFixed(1)} px)`;
    }
    case 'wider':
      return `the SVG is ${hit.need} px across, the content box of ${elementName(hit.box)} ${hit.have} px, and it reaches ${hit.px} px past that box's ${hit.side} edge`;
    case 'squeezed':
      return `the text wraps to ${hit.lines} lines of ${hit.words} words in all, ${hit.have} px across`;
    case 'page':
      return `the page is ${hit.need} px wide in a ${hit.viewport} px viewport`;
    case 'sideways': {
      const far = hit.far ? `the farthest ${whereOf(hit.far)} by ${hit.far.px} px` : '';
      const text = hit.first
        ? `${hit.past} element(s) with text, the first ${whereOf(hit.first)} "${quoteText(hit.first.text)}"`
        : '';
      const past = [far, text].filter(Boolean).join(', and ');
      return `its content is ${hit.need} px across in its ${hit.have} px and ${hit.tall} px down in its ${hit.height} px (overflow-x: ${hit.overflow[0]}, overflow-y: ${hit.overflow[1]})${past ? `; past its right edge: ${past}` : ''}`;
    }
    case 'small-scroll':
      return `it shows ${hit.have} px of its ${hit.need} px of content (${(hit.need / hit.have).toFixed(1)} times its height), ${Math.round((100 * hit.have) / hit.viewport)} % of the ${hit.viewport} px viewport's height`;
    case 'covered':
      return `${hit.covered} of ${hit.seen} points of the text lie under ${elementName(hit.box)} (${hit.paint}), the first at ${hit.at[0]}, ${hit.at[1]}`;
    case 'unopened':
      return `${hit.how === 'hover' ? 'hovered' : 'clicked'}, it showed no ${hit.how === 'hover' ? 'bubble' : 'menu'} within ${hit.ms} ms (${hit.why})`;
    default:
      throw new Error(`unknown layout kind ${hit.kind}`);
  }
}

/**
 * Where a hit was measured beyond its route and width: with the bubble or menu a control opens
 * (`hit.open`: {how: 'hover' | 'click', control: {tag, cls}, label}), in a key (`forKey`: the label
 * as keyText writes it) or a message.
 */
function openedBy(hit, forKey) {
  if (!hit.open) return '';
  const { how, control, label } = hit.open;
  const name = `${elementName(control)} "${forKey ? keyText(label) : quoteText(label)}"`;
  return forKey
    ? ` with ${name} open`
    : `, ${how === 'hover' ? 'hovering' : 'after clicking'} ${name}`;
}

/** The ratchet's key of a hit on `route` at `width`. */
export function layoutKey(route, width, hit) {
  const at = `${route}@${width}${openedBy(hit, true)}`;
  if (hit.kind === 'page') return `${at}: ${kindLabel(hit)}`;
  if (BOX_KINDS.has(hit.kind)) return `${at}: ${kindLabel(hit)}: ${whereOf(hit)}`;
  return `${at}: ${kindLabel(hit)}: ${whereOf(hit)} "${keyText(hit.text)}"`;
}

/** One hit as a finding for tools/provenance/check.py ratchet (`count`: elements with its key). */
export function layoutFinding(route, width, hit, count = 1) {
  const what =
    hit.kind === 'page'
      ? ''
      : BOX_KINDS.has(hit.kind)
        ? ` ${whereOf(hit)}:`
        : ` ${whereOf(hit)} "${quoteText(hit.text)}":`;
  const times = count > 1 ? ` (${count} elements)` : '';
  return {
    id: LAYOUT_ID,
    check: 'layout',
    key: layoutKey(route, width, hit),
    message: `${kindLabel(hit)} at ${width} px${openedBy(hit, false)}:${what} ${detailOf(hit)}${times}`,
  };
}

/**
 * The findings of one page at one width from its samples (each `measureLayout`'s hits): a key
 * counts only when every sample has it, so a loader or a transition on screen for one sample is
 * none; the message is the last sample's.
 */
export function stableFindings(route, width, samples) {
  if (!samples.length) return [];
  const keyed = samples.map((hits) => {
    const m = new Map();
    for (const h of hits) {
      const k = layoutKey(route, width, h);
      const e = m.get(k);
      m.set(k, { hit: e?.hit ?? h, count: (e?.count ?? 0) + 1 });
    }
    return m;
  });
  const last = keyed.at(-1);
  return [...last.entries()]
    .filter(([k]) => keyed.every((m) => m.has(k)))
    .map(([, { hit, count }]) => layoutFinding(route, width, hit, count))
    .sort((a, b) => (a.key < b.key ? -1 : a.key > b.key ? 1 : 0));
}

/**
 * The query parameters that make another view of one path: the resident view's lens, a sticker,
 * the system page's level.
 */
const VIEW_PARAMS = ['lens', 'serial', 'focus'];

/**
 * The page a route showed once it settled, from its location hash: the path, and the parameters
 * that show another view of it (VIEW_PARAMS: the resident view's lens, the pairing page's
 * sticker, the system page's level). Two routes with one page are measured once.
 */
export function pageIdentity(hash) {
  const [path, query = ''] = hash.replace(/^#/, '').split('?');
  const q = new URLSearchParams(query);
  const kept = VIEW_PARAMS.filter((k) => q.get(k)).map((k) => `${k}=${q.get(k)}`);
  return `${path || '/'}${kept.length ? `?${kept.join('&')}` : ''}`;
}

/** The px of every `@media (max-width|min-width: Npx)` in `css`. */
export function mediaWidths(css) {
  const out = [];
  for (const m of css.matchAll(/@media[^{]*/g)) {
    for (const w of m[0].matchAll(/\((?:max|min)-width:\s*(\d+(?:\.\d+)?)px\s*\)/g))
      out.push(Number(w[1]));
  }
  return out;
}

/** Every .css file under `dir`, as [path relative to it, text]. */
export function cssFiles(dir, rel = '') {
  const out = [];
  for (const e of readdirSync(join(dir, rel), { withFileTypes: true })) {
    const p = rel ? `${rel}/${e.name}` : e.name;
    if (e.isDirectory()) out.push(...cssFiles(dir, p));
    else if (e.name.endsWith('.css')) out.push([p, readFileSync(join(dir, p), 'utf8')]);
  }
  return out.sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
}

/**
 * The narrowest width the site's own CSS names: the smallest px of any media query's max-width or
 * min-width under `srcDir` (web/src), and the file that names it; null when none does.
 */
export function narrowestBreakpoint(srcDir) {
  let best = null;
  for (const [file, css] of cssFiles(srcDir)) {
    for (const w of mediaWidths(css)) if (!best || w < best.width) best = { width: w, file };
  }
  return best;
}

/**
 * The narrowest width of each layout a page's own width queries switch it to (`conditions`, the
 * media conditions measureMedia found on it): a max-width N's wider layout holds from N + 1 px, a
 * min-width N's from N px. Text runs out of room at the narrow end of a layout, so each is measured
 * there (the narrow side of a query is at the base widths' narrowest). Descending, each once.
 */
export function ownWidths(conditions) {
  const out = new Set();
  for (const c of conditions) {
    for (const m of c.matchAll(/\((max|min)-width:\s*(\d+(?:\.\d+)?)px\s*\)/g))
      out.add(m[1] === 'max' ? Math.floor(Number(m[2])) + 1 : Math.ceil(Number(m[2])));
  }
  return [...out].sort((a, b) => b - a);
}

/**
 * Runs inside the page: the conditions of its own width queries, each `@media` rule with a
 * max-width or min-width (in any stylesheet the page has loaded, inside other group rules too)
 * whose style rules select an element of the page. An element in the page's DOM counts whether it
 * shows now or not (a query that shows a menu only below a width is the page's), and a selector's
 * state (`:hover`, `::before`) is dropped for the match. A bundle's CSS holds other pages' rules
 * too: those select nothing here. Sorted, each once.
 */
export function measureMedia() {
  const STATE = /::?[a-zA-Z-]+(\((?:[^()]|\([^()]*\))*\))?/g;
  const matches = (selector) => {
    for (const s of [selector, selector.replace(STATE, '')]) {
      try {
        if (s.trim() && document.querySelector(s)) return true;
      } catch {
        // not a selector once its state is dropped (`:is(...)` alone): try the next
      }
    }
    return false;
  };
  const selects = (rules) =>
    [...rules].some((r) =>
      r.selectorText !== undefined
        ? matches(r.selectorText)
        : r.cssRules
          ? selects(r.cssRules)
          : false,
    );
  const used = new Set();
  const walk = (rules) => {
    for (const r of rules) {
      if (
        r instanceof CSSMediaRule &&
        /\((?:max|min)-width:/.test(r.media.mediaText) &&
        selects(r.cssRules)
      )
        used.add(r.media.mediaText);
      if (r.cssRules) walk(r.cssRules);
    }
  };
  for (const sheet of document.styleSheets) {
    let rules;
    try {
      rules = sheet.cssRules;
    } catch {
      continue; // another origin's sheet: not the site's CSS
    }
    walk(rules);
  }
  return [...used].sort();
}

/**
 * One sample's hits: measureLayout's, then measureCovered's for the elements measureLayout did not
 * count (an element is counted under one kind: a line cut by its box and also covered is cut).
 */
export function sampleHits(layout, covered) {
  const counted = new Set(layout.map((h) => `${h.tag}\u0000${h.cls}\u0000${h.text}`));
  return [
    ...layout,
    ...covered.filter((h) => !counted.has(`${h.tag}\u0000${h.cls}\u0000${h.text}`)),
  ];
}

/**
 * The summary line the probe ends with (`phone`: routes also measured at PHONE.width when the
 * base widths leave it out, --phone-routes; `own`:
 * [width, pages] for each width pages were also measured at for their own CSS, ownWidths;
 * `unready`: {count, ms} of the page-widths not ready on their second load, not measured;
 * `openings`: {marked, opened}, the bubbles and menus hidden at rest over all page-widths and how
 * many of them the probe opened, #259).
 */
export function summaryLine(
  findings,
  pages,
  widths,
  mode,
  phone = [],
  own = [],
  unready = null,
  openings = null,
) {
  const at = [`${widths.join(' and ')} px`];
  if (own.length) {
    const each = own.map(([w, n]) => `${w} px on ${n} page${n === 1 ? '' : 's'}`);
    const words = each.length < 2 ? each[0] : `${each.slice(0, -1).join(', ')} and ${each.at(-1)}`;
    at.push(`${words} where a page's CSS switches layout`);
  }
  if (phone.length) at.push(`${PHONE.width} px for ${phone.join(', ')}`);
  const list = at.length < 2 ? at[0] : `${at.slice(0, -1).join(', ')}, and ${at.at(-1)}`;
  let line = `layout: ${findings} finding(s) over ${pages} page(s) at ${list} (${mode})`;
  if (openings?.marked)
    line += `; ${openings.opened} of ${openings.marked} bubble(s) and menu(s) opened`;
  if (!unready) return line;
  const n = unready.count;
  return `${line}; ${n} page-width${n === 1 ? '' : 's'} not measured: not ready after ${unready.ms} ms`;
}

/**
 * Runs inside the page: the hits of the page as it is now (see the header). Self-contained, as
 * page.evaluate needs; `options`: the tolerance in px, or {tolerance, scope}, `scope` a selector
 * whose element (an open bubble or menu, #259) and its descendants are the only ones judged, the
 * page's own width then left to the page at rest. Each hit names its element ({tag, cls, owner,
 * text}; a box's kinds, the box with no text) and what was measured; the probe's node side turns
 * hits into keys and messages.
 */
export function measureLayout(options = 1) {
  const { tolerance = 1, scope = null } =
    typeof options === 'number' ? { tolerance: options } : options;
  const tol = tolerance;
  // The elements judged: the page's, or the scope's and its own.
  const root = scope ? document.querySelector(scope) : document.body;
  if (!root) return [];
  const within = (sel) =>
    scope
      ? [root, ...root.querySelectorAll(sel)].filter((e) => e.matches(sel))
      : [...root.querySelectorAll(sel)];
  // squeezed: this many lines or more, of fewer than this many words each on average.
  const SQUEEZE_LINES = 4;
  const SQUEEZE_WORDS = 2;
  // small scroll box: visible under this share of the viewport's height, content this many times
  // as tall or more (the header says why).
  const SMALL_SCROLL_SHARE = 3 / 5;
  const SMALL_SCROLL_TIMES = 3;
  const page = document.documentElement;
  const vw = page.clientWidth;
  const vh = page.clientHeight;
  const SKIP = new Set([
    'INPUT',
    'TEXTAREA',
    'SELECT',
    'OPTION',
    'SCRIPT',
    'STYLE',
    'NOSCRIPT',
    'TEMPLATE',
  ]);
  const clips = (v) => v === 'hidden' || v === 'clip';
  const scrolls = (v) => v === 'auto' || v === 'scroll';
  const css = (el) => getComputedStyle(el);
  const tagOf = (el) => el.tagName.toLowerCase();
  const named = (el) => ({ tag: tagOf(el), cls: el.getAttribute('class') ?? '' });
  const ownText = (el) =>
    [...el.childNodes]
      .filter((n) => n.nodeType === Node.TEXT_NODE && n.textContent.trim())
      .map((n) => n.textContent)
      .join(' ');
  const textRect = (el) => {
    let r = null;
    for (const n of el.childNodes) {
      if (n.nodeType !== Node.TEXT_NODE || !n.textContent.trim()) continue;
      const range = document.createRange();
      range.selectNodeContents(n);
      for (const q of range.getClientRects()) {
        if (q.width <= 0 && q.height <= 0) continue;
        r = r
          ? {
              left: Math.min(r.left, q.left),
              top: Math.min(r.top, q.top),
              right: Math.max(r.right, q.right),
              bottom: Math.max(r.bottom, q.bottom),
            }
          : { left: q.left, top: q.top, right: q.right, bottom: q.bottom };
      }
    }
    if (r) return r;
    const b = el.getBoundingClientRect();
    return { left: b.left, top: b.top, right: b.right, bottom: b.bottom };
  };
  const tiny = (el) => {
    const b = el.getBoundingClientRect();
    return b.width <= 1 || b.height <= 1;
  };
  const transparent = (el) => {
    for (let a = el; a && a.nodeType === Node.ELEMENT_NODE; a = a.parentElement) {
      if (css(a).opacity === '0') return true;
    }
    return false;
  };
  // A box that positions a fixed or absolute descendant besides a positioned one.
  const holdsPositioned = (s) =>
    s.transform !== 'none' ||
    s.perspective !== 'none' ||
    s.filter !== 'none' ||
    /paint|layout|strict|content/.test(s.contain);
  // The box `el` is laid out in, whose overflow can clip it (null: the viewport).
  const containingBlock = (el) => {
    if (el instanceof SVGElement && !(el instanceof SVGSVGElement)) return el.parentElement;
    const pos = css(el).position;
    let a = el.parentElement;
    if (pos === 'fixed') {
      while (a && a !== document.documentElement && !holdsPositioned(css(a))) a = a.parentElement;
      return a === document.documentElement ? null : a;
    }
    if (pos === 'absolute') {
      while (a && a !== document.documentElement) {
        const s = css(a);
        if (s.position !== 'static' || holdsPositioned(s)) break;
        a = a.parentElement;
      }
    }
    return a === document.documentElement || a === document.body ? null : a;
  };
  // The box in viewport px inside the borders of `a` (its padding box).
  const paddingBox = (a) => {
    const b = a.getBoundingClientRect();
    const left = b.left + a.clientLeft;
    const top = b.top + a.clientTop;
    const w = a.clientWidth || b.width;
    const h = a.clientHeight || b.height;
    return { left, top, right: left + w, bottom: top + h };
  };
  // The page scrolls down to text below the viewport, unless it is as tall as the viewport or
  // its overflow (the root's, or the body's, propagated to the viewport) clips.
  const pageScrollsDown =
    page.scrollHeight > vh + tol &&
    !clips(css(page).overflowY) &&
    !clips(css(document.body).overflowY);
  // The shape drawn behind SVG text as its box (`r`: the text's extent): in the group that holds
  // the text, a painted rect, circle, ellipse or polygon before it whose box the text's middle line
  // crosses (its vertical middle inside the box, the text overlapping it across), the one the text
  // overlaps most; null when none is (an axis label, a label beside its mark).
  const SHAPES = new Set(['rect', 'circle', 'ellipse', 'polygon']);
  const svgBoxOf = (el, r) => {
    const text = el.closest('text');
    const group = text?.parentElement;
    if (!group) return null;
    const my = (r.top + r.bottom) / 2;
    let best = null;
    let most = 0;
    for (const c of group.children) {
      if (c === text) break;
      if (!SHAPES.has(tagOf(c))) continue;
      const cs = css(c);
      if (cs.visibility !== 'visible' || (cs.fill === 'none' && cs.stroke === 'none')) continue;
      const b = c.getBoundingClientRect();
      if (my < b.top || my > b.bottom) continue;
      const across = Math.min(r.right, b.right) - Math.max(r.left, b.left);
      const down = Math.min(r.bottom, b.bottom) - Math.max(r.top, b.top);
      if (across > 0 && across * down > most) {
        best = c;
        most = across * down;
      }
    }
    return best;
  };
  const hits = [];
  // The nearest ancestor with a class: where an element without one is.
  const ownerOf = (el) => {
    for (let a = el.parentElement; a; a = a.parentElement)
      if ((a.getAttribute('class') ?? '').trim()) return named(a);
    return null;
  };
  // The elements a hit names: the touching rule below does not judge them again.
  const found = new Set();
  const add = (el, hit) => {
    found.add(el);
    hits.push({ ...named(el), owner: ownerOf(el), text: ownText(el), ...hit });
  };
  // The SVG text the walk below sees (visible, with text of its own) and its extent, for the
  // touching rule.
  const labels = [];
  // HTML text's full form beside it when the text ends in an ellipsis (`stem`: the text before
  // it): its title or aria-label, or the text of an element its parent holds, shown or not, that
  // begins with the stem, goes on, and is not cut itself; null when the page holds none.
  const CUT_END = /\s*(…|\.\.\.)$/;
  const flat = (t) => (t ?? '').replace(/\s+/g, ' ').trim();
  const fullTextOf = (el, stem) => {
    const fuller = (t) => t.length > stem.length && t.startsWith(stem) && !CUT_END.test(t);
    for (const attr of ['title', 'aria-label']) {
      const t = flat(el.getAttribute(attr));
      if (fuller(t)) return { text: t, where: { attr } };
    }
    for (const c of el.parentElement?.children ?? []) {
      const t = flat(c.textContent);
      if (c !== el && fuller(t)) return { text: t, where: named(c) };
    }
    return null;
  };
  for (const el of within('*')) {
    if (SKIP.has(el.tagName) || !ownText(el).trim()) continue;
    const s = css(el);
    if (s.visibility !== 'visible' || el.getClientRects().length === 0 || transparent(el)) continue;
    if (tiny(el) || s.clip.startsWith('rect')) continue;
    // Its own box: overflow applies to block-level and inline-block boxes, not to inline ones.
    if (el instanceof HTMLElement && s.display !== 'inline') {
      const clamp = s.webkitLineClamp && s.webkitLineClamp !== 'none' ? s.webkitLineClamp : null;
      if (clamp && el.scrollHeight > el.clientHeight + tol) {
        add(el, {
          kind: 'line-clamp',
          axis: 'y',
          need: el.scrollHeight,
          have: el.clientHeight,
          clamp,
        });
        continue;
      }
      if (clips(s.overflowX) && el.scrollWidth > el.clientWidth + tol) {
        const kind = s.textOverflow === 'ellipsis' ? 'ellipsis' : 'clipped';
        add(el, {
          kind,
          axis: 'x',
          need: el.scrollWidth,
          have: el.clientWidth,
          overflow: s.overflowX,
        });
        continue;
      }
      if (clips(s.overflowY) && el.scrollHeight > el.clientHeight + tol) {
        add(el, {
          kind: 'clipped',
          axis: 'y',
          need: el.scrollHeight,
          have: el.clientHeight,
          overflow: s.overflowY,
        });
        continue;
      }
    }
    // The boxes that clip it, axis by axis, up to the first that scrolls on that axis.
    const r = textRect(el);
    const open = { x: true, y: true };
    let cut = null;
    let srOnly = false;
    let last = el;
    for (let a = containingBlock(el); a && (open.x || open.y) && !cut; a = containingBlock(a)) {
      last = a;
      const as = css(a);
      if (tiny(a) && (clips(as.overflowX) || clips(as.overflowY))) {
        srOnly = true;
        break;
      }
      const box = paddingBox(a);
      for (const axis of ['x', 'y']) {
        if (!open[axis]) continue;
        const o = axis === 'x' ? as.overflowX : as.overflowY;
        if (scrolls(o)) {
          open[axis] = false;
          continue;
        }
        if (!clips(o)) continue;
        const [lo, hi] =
          axis === 'x'
            ? [box.left - r.left, r.right - box.right]
            : [box.top - r.top, r.bottom - box.bottom];
        const px = Math.max(lo, hi);
        if (px > tol) {
          const side = axis === 'x' ? (hi >= lo ? 'right' : 'left') : hi >= lo ? 'bottom' : 'top';
          cut = { kind: 'cut', axis, side, px: Math.ceil(px), overflow: o, ancestor: named(a) };
          break;
        }
      }
    }
    if (srOnly) continue;
    if (el instanceof SVGElement) labels.push({ el, r });
    if (cut) {
      add(el, cut);
      continue;
    }
    // The viewport: across always (past it the page scrolls sideways, or cuts the text); down
    // when nothing scrolls the text into view (a fixed box, or a page that does not scroll).
    const fixed =
      (last instanceof HTMLElement || last instanceof SVGSVGElement) &&
      css(last).position === 'fixed';
    if (open.x && (r.right > vw + tol || r.left < -tol)) {
      add(el, {
        kind: 'past',
        axis: 'x',
        from: Math.floor(r.left),
        to: Math.ceil(r.right),
        viewport: vw,
      });
      continue;
    }
    if (open.y && (r.top < -tol || (r.bottom > vh + tol && (fixed || !pageScrollsDown)))) {
      add(el, {
        kind: 'past',
        axis: 'y',
        from: Math.floor(r.top),
        to: Math.ceil(r.bottom),
        viewport: vh,
      });
      continue;
    }
    // HTML text a script cut short: it ends in an ellipsis and the page holds it in full beside it
    // (fullTextOf). Text that ends in one with nothing fuller beside it ("Loading…") is not judged.
    if (el instanceof HTMLElement) {
      const own = flat(ownText(el));
      const stem = own.replace(CUT_END, '');
      const full = stem !== own && /[\p{L}\p{N}]/u.test(stem) ? fullTextOf(el, stem) : null;
      if (full) {
        add(el, { kind: 'shortened', full: full.text, where: full.where });
        continue;
      }
    }
    // SVG text, which neither wraps nor shortens itself: ending in an ellipsis, the page cut it to
    // fit; reaching past the shape drawn behind it as its box, it overflows that box.
    if (el instanceof SVGElement) {
      if (/(…|\.\.\.)$/.test(ownText(el).trim())) {
        add(el, { kind: 'shortened' });
        continue;
      }
      const box = svgBoxOf(el, r);
      if (box) {
        const b = box.getBoundingClientRect();
        const past = {
          left: b.left - r.left,
          right: r.right - b.right,
          top: b.top - r.top,
          bottom: r.bottom - b.bottom,
        };
        const side = Object.keys(past).reduce((a, k) => (past[k] > past[a] ? k : a));
        if (past[side] > tol) {
          add(el, {
            kind: 'outside',
            box: named(box),
            side,
            px: Math.ceil(past[side]),
            need: [Math.ceil(r.right - r.left), Math.ceil(r.bottom - r.top)],
            have: [Math.round(b.width), Math.round(b.height)],
          });
          continue;
        }
      }
    }
    // Its own text wrapped into a column a word or two wide: SQUEEZE_LINES lines or more of fewer
    // than SQUEEZE_WORDS words each on average (lines its own breaks make, white-space pre and the
    // like, and SVG text, which does not wrap, are left out).
    if (el instanceof HTMLElement && !/pre|break-spaces/.test(s.whiteSpace)) {
      const tops = [];
      for (const n of el.childNodes) {
        if (n.nodeType !== Node.TEXT_NODE || !n.textContent.trim()) continue;
        const range = document.createRange();
        range.selectNodeContents(n);
        for (const q of range.getClientRects()) {
          if (q.width <= 0 || tops.some((t) => Math.abs(t - q.top) <= 2)) continue;
          tops.push(q.top);
        }
      }
      const words = ownText(el).trim().split(/\s+/).length;
      if (tops.length >= SQUEEZE_LINES && words / tops.length < SQUEEZE_WORDS) {
        add(el, {
          kind: 'squeezed',
          lines: tops.length,
          words,
          have: Math.ceil(r.right - r.left),
        });
      }
    }
  }
  // SVG labels that touch: two texts of one SVG (not lines of one text element) side by side on a
  // row, their extents overlapping down by half the shorter one's height or more, less than a word
  // space apart across (the advance of a space in the font of the one with the smaller space, at
  // its size on screen), or running into each other. A heuristic: closer than a word space, two
  // labels read as one. Each pair once, on the one first in the page, with its nearest; an element
  // a rule above found is not judged again. Across and down are along a turned label's own line
  // (turnOf: the perception page's slanted matrix headers, whose boxes on screen overlap); two in
  // different directions touch only where they cross (crossing).
  const outerSvg = (el) => {
    let s = el.ownerSVGElement;
    while (s?.ownerSVGElement) s = s.ownerSVGElement;
    return s;
  };
  let pen = null;
  const spaces = new Map();
  const spaceOf = (el) => {
    if (spaces.has(el)) return spaces.get(el);
    const s = css(el);
    pen ??= document.createElement('canvas').getContext('2d');
    pen.font = `${s.fontStyle} ${s.fontWeight} ${s.fontSize} ${s.fontFamily}`;
    const m = el.getScreenCTM();
    const px = pen.measureText(' ').width * (m ? Math.hypot(m.a, m.b) : 1);
    spaces.set(el, px);
    return px;
  };
  // A label drawn turned (a slanted column header): the direction of its line on screen and its
  // corners there (its box in its own units through its CTM), as its extent on screen is a box
  // around the slant and overlaps its neighbours' though the words lie a column apart. An upright
  // label keeps its extent.
  const turnOf = (el) => {
    const m = el.getScreenCTM?.();
    const len = m ? Math.hypot(m.a, m.b) : 0;
    if (!len || (m.a > 0 && Math.abs(m.b) / len < 1e-3)) return null;
    const b = el.getBBox();
    const at = (x, y) => [m.a * x + m.c * y + m.e, m.b * x + m.d * y + m.f];
    const pts = [
      at(b.x, b.y),
      at(b.x + b.width, b.y),
      at(b.x, b.y + b.height),
      at(b.x + b.width, b.y + b.height),
    ];
    return { u: [m.a / len, m.b / len], pts };
  };
  // A label's extent measured along `u` (across) and at a right angle to it (down).
  const alongLine = (l, u) => {
    const { left, top, right, bottom } = l.r;
    const pts = l.turn?.pts ?? [
      [left, top],
      [right, top],
      [left, bottom],
      [right, bottom],
    ];
    const span = (d) => {
      const p = pts.map(([x, y]) => x * d[0] + y * d[1]);
      return [Math.min(...p), Math.max(...p)];
    };
    const [l0, l1] = span(u);
    const [t0, t1] = span([-u[1], u[0]]);
    return { left: l0, right: l1, top: t0, bottom: t1 };
  };
  for (const l of labels) {
    l.svg = outerSvg(l.el);
    l.text = l.el.closest('text');
    l.turn = turnOf(l.el);
  }
  // How far two labels drawn in different directions cross, in px: the least overlap of their
  // boxes (turned rectangles) along the directions of their edges; two convex shapes overlap only
  // where they do along every one of these (the separating axis theorem). 0 when they do not.
  const crossing = (a, b) => {
    let depth = Infinity;
    for (const u of [a.turn?.u ?? [1, 0], b.turn?.u ?? [1, 0]]) {
      for (const d of [u, [-u[1], u[0]]]) {
        const [p, q] = [alongLine(a, d), alongLine(b, d)];
        const over = Math.min(p.right, q.right) - Math.max(p.left, q.left);
        if (over <= 0) return 0;
        depth = Math.min(depth, over);
      }
    }
    return depth;
  };
  for (let i = 0; i < labels.length; i += 1) {
    const a = labels[i];
    if (found.has(a.el)) continue;
    let near = null;
    let cross = null;
    for (let j = i + 1; j < labels.length; j += 1) {
      const b = labels[j];
      if (b.svg !== a.svg || b.text === a.text) continue;
      let [ra, rb] = [a.r, b.r];
      if (a.turn || b.turn) {
        // Turned: measured along the line of the first. Two drawn in different directions are on
        // no row together, and must not cross (a slanted header through an upright label).
        const u = a.turn?.u ?? [1, 0];
        const ub = b.turn?.u ?? [1, 0];
        if (u[0] * ub[0] + u[1] * ub[1] < 0.9999) {
          const depth = crossing(a, b);
          if (depth > tol && depth > (cross?.depth ?? 0)) cross = { b, depth };
          continue;
        }
        [ra, rb] = [alongLine(a, u), alongLine(b, u)];
      }
      const down = Math.min(ra.bottom, rb.bottom) - Math.max(ra.top, rb.top);
      if (down < Math.min(ra.bottom - ra.top, rb.bottom - rb.top) / 2) continue;
      const gap = Math.max(ra.left, rb.left) - Math.min(ra.right, rb.right);
      if (near && gap >= near.gap) continue;
      const space = Math.min(spaceOf(a.el), spaceOf(b.el));
      if (gap < space) near = { b, gap, space };
    }
    if (near) {
      const b = near.b.el;
      add(a.el, {
        kind: 'touching',
        other: { ...named(b), owner: ownerOf(b), text: ownText(b) },
        gap: near.gap,
        space: near.space,
      });
    } else if (cross) {
      const b = cross.b.el;
      add(a.el, {
        kind: 'touching',
        other: { ...named(b), owner: ownerOf(b), text: ownText(b) },
        crosses: cross.depth,
      });
    }
  }
  // An SVG wider than the box that lays it out: an SVG in the flow (position static, relative or
  // sticky; the outermost, not one inside another) whose box reaches past the content box of a box
  // on its containing-block chain, up to the first that clips or scrolls across; the first such
  // box is named. Not when that box scrolls across by design: its own CSS (its style attribute,
  // or a rule that selects it, in a media query that holds) sets its overflow-x to auto or scroll,
  // as a strip holding a wide chart does. CSS also turns a visible overflow-x to auto beside an
  // overflow-y that scrolls, and such a box was not made to scroll sideways.
  const scrollsAcross = (style) => scrolls(style.getPropertyValue('overflow-x'));
  const declaresScrollX = (el) => {
    if (scrollsAcross(el.style)) return true;
    const walk = (rules) => {
      for (const rule of rules) {
        if (rule instanceof CSSStyleRule) {
          if (!scrollsAcross(rule.style)) continue;
          try {
            if (el.matches(rule.selectorText)) return true;
          } catch {
            // A selector matches() does not take (a pseudo-element's) selects no element.
          }
        } else if (rule instanceof CSSMediaRule) {
          if (matchMedia(rule.conditionText).matches && walk(rule.cssRules)) return true;
        } else if (rule instanceof CSSSupportsRule) {
          if (CSS.supports(rule.conditionText) && walk(rule.cssRules)) return true;
        } else if (rule.cssRules && walk(rule.cssRules)) return true;
      }
      return false;
    };
    for (const sheet of document.styleSheets) {
      let rules;
      try {
        rules = sheet.cssRules;
      } catch {
        continue; // another origin's sheet, which the page cannot read
      }
      if (walk(rules)) return true;
    }
    return false;
  };
  for (const svg of within('svg')) {
    if (svg.ownerSVGElement) continue;
    const s = css(svg);
    if (s.position === 'absolute' || s.position === 'fixed') continue;
    if (s.visibility !== 'visible' || svg.getClientRects().length === 0 || transparent(svg))
      continue;
    if (tiny(svg)) continue;
    const b = svg.getBoundingClientRect();
    for (let a = containingBlock(svg); a; a = containingBlock(a)) {
      const as = css(a);
      if (as.display === 'inline' || as.display === 'contents') continue;
      const p = paddingBox(a);
      const left = p.left + parseFloat(as.paddingLeft);
      const right = p.right - parseFloat(as.paddingRight);
      const past = { right: b.right - right, left: left - b.left };
      const side = past.right >= past.left ? 'right' : 'left';
      const across = scrolls(as.overflowX);
      if (past[side] > tol && !(across && declaresScrollX(a))) {
        hits.push({
          kind: 'wider',
          ...named(svg),
          owner: ownerOf(svg),
          text: '',
          box: named(a),
          side,
          px: Math.ceil(past[side]),
          need: Math.round(b.width),
          have: Math.round(right - left),
        });
        break;
      }
      if (across || clips(as.overflowX)) break;
    }
  }
  if (!scope && page.scrollWidth > page.clientWidth + tol) {
    hits.push({
      kind: 'page',
      tag: 'html',
      cls: '',
      owner: null,
      text: '',
      need: page.scrollWidth,
      viewport: page.clientWidth,
    });
  }
  // A box that scrolls down and also sideways, once per box, as the page itself is: its overflow-y
  // scrolls and so does its overflow-x (CSS makes a visible overflow-x auto beside a scrolling
  // overflow-y), its content is taller than it and wider. The walk above stops at a box that scrolls
  // on an axis (its content can be scrolled to), so what lies past its side edge was never judged;
  // a visitor scrolls such a list down, and nothing asks them to scroll it sideways. A strip that
  // scrolls only sideways (its content as tall as it) is not one.
  for (const el of within('*')) {
    if (!(el instanceof HTMLElement) || SKIP.has(el.tagName)) continue;
    const s = css(el);
    if (!scrolls(s.overflowY) || !scrolls(s.overflowX)) continue;
    if (el.scrollHeight <= el.clientHeight + tol || el.scrollWidth <= el.clientWidth + tol)
      continue;
    if (s.visibility !== 'visible' || el.getClientRects().length === 0 || transparent(el)) continue;
    if (tiny(el)) continue;
    // What scrolling it sideways reveals, past its right edge as it rests (a left-to-right page
    // shows a box's left end): the element that reaches farthest (by its text where it has some),
    // and how many elements' own text lie there, and the first. A descendant inside a box of its
    // own that clips or scrolls across does not reach this one's edge.
    const box = paddingBox(el);
    const contained = (t) => {
      for (let a = t.parentElement; a && a !== el; a = a.parentElement)
        if (css(a).overflowX !== 'visible') return true;
      return false;
    };
    let far = null;
    let count = 0;
    let first = null;
    for (const t of el.querySelectorAll('*')) {
      if (SKIP.has(t.tagName) || css(t).visibility !== 'visible') continue;
      if (t.getClientRects().length === 0 || contained(t)) continue;
      const text = ownText(t).trim() ? ownText(t) : '';
      const right = Math.max(t.getBoundingClientRect().right, text ? textRect(t).right : -Infinity);
      const px = right - box.right;
      if (px > tol && (!far || px > far.px)) far = { ...named(t), owner: ownerOf(t), px };
      if (text && textRect(t).right > box.right + tol) {
        count += 1;
        first ??= { ...named(t), owner: ownerOf(t), text };
      }
    }
    hits.push({
      kind: 'sideways',
      ...named(el),
      owner: ownerOf(el),
      text: '',
      need: el.scrollWidth,
      have: el.clientWidth,
      tall: el.scrollHeight,
      height: el.clientHeight,
      overflow: [s.overflowX, s.overflowY],
      far: far ? { ...far, px: Math.ceil(far.px) } : null,
      past: count,
      first,
    });
  }
  // A box that scrolls down in a window too small for what it holds, once per box: its visible
  // height under SMALL_SCROLL_SHARE of the viewport's while its content is SMALL_SCROLL_TIMES as
  // tall or more. The page itself is not a box here (the root and the body are not walked).
  for (const el of within('*')) {
    if (!(el instanceof HTMLElement) || SKIP.has(el.tagName)) continue;
    const s = css(el);
    if (!scrolls(s.overflowY) || el.clientHeight <= 0) continue;
    if (el.clientHeight >= SMALL_SCROLL_SHARE * vh) continue;
    if (el.scrollHeight < SMALL_SCROLL_TIMES * el.clientHeight) continue;
    if (s.visibility !== 'visible' || el.getClientRects().length === 0 || transparent(el)) continue;
    if (tiny(el)) continue;
    hits.push({
      kind: 'small-scroll',
      ...named(el),
      owner: ownerOf(el),
      text: '',
      have: el.clientHeight,
      need: el.scrollHeight,
      viewport: vh,
    });
  }
  return hits;
}

/**
 * Runs inside the page, beside measureLayout: text covered by another box (the probe keeps an
 * element's covered hit only when measureLayout has none for it). For each text-bearing element,
 * the visible part of each line box of its own text (clipped to the viewport and to every box on its
 * containing-block chain whose overflow is not visible) is sampled at 3 points across its middle,
 * at most 3 lines. A point is covered when, in the page's own hit test there
 * (document.elementsFromPoint: topmost first, as the visitor's pointer meets them), a box that
 * hides it comes before the element, neither an ancestor nor a descendant of it, at an effective
 * opacity of at least a half: an opaque box (a background colour at least half opaque, a backdrop
 * filter, an image (url) background, or an img, video or canvas), or another element's own text
 * drawn at that point (words over words, whatever the box behind them). A point whose stack
 * reaches an ancestor first (the element takes no pointer: pointer-events none) is not judged. A
 * covered point does not count when the visitor can scroll the line out from under the box: its
 * nearest scrolling ancestor holds the text but not the box (for the page: the box is fixed to
 * the viewport), and has the room to move the line clear of the box's top or bottom, into a part
 * of its own visible height the box leaves free that is at least half of it (a bar along its
 * edge; a panel over most of a scrolling column still counts). Each hit names the box's branch
 * (the box, or its ancestor just below the one it shares with the element). `options` as
 * measureLayout's: the tolerance, or {tolerance, scope}.
 */
export function measureCovered(options = 1) {
  const { tolerance = 1, scope = null } =
    typeof options === 'number' ? { tolerance: options } : options;
  const tol = tolerance;
  const root = scope ? document.querySelector(scope) : document.body;
  if (!root) return [];
  const page = document.documentElement;
  const vw = page.clientWidth;
  const vh = page.clientHeight;
  const SKIP = new Set([
    'INPUT',
    'TEXTAREA',
    'SELECT',
    'OPTION',
    'SCRIPT',
    'STYLE',
    'NOSCRIPT',
    'TEMPLATE',
  ]);
  const css = (el) => getComputedStyle(el);
  const tagOf = (el) => el.tagName.toLowerCase();
  const named = (el) => ({ tag: tagOf(el), cls: el.getAttribute('class') ?? '' });
  const ownText = (el) =>
    [...el.childNodes]
      .filter((n) => n.nodeType === Node.TEXT_NODE && n.textContent.trim())
      .map((n) => n.textContent)
      .join(' ');
  const lineRects = (el) => {
    const out = [];
    for (const n of el.childNodes) {
      if (n.nodeType !== Node.TEXT_NODE || !n.textContent.trim()) continue;
      const range = document.createRange();
      range.selectNodeContents(n);
      for (const q of range.getClientRects()) if (q.width > 0 && q.height > 0) out.push(q);
    }
    return out;
  };
  const opacity = (el) => {
    let o = 1;
    for (let a = el; a && a.nodeType === Node.ELEMENT_NODE; a = a.parentElement) {
      o *= Number(css(a).opacity);
    }
    return o;
  };
  const alpha = (color) => {
    const m = /rgba?\(([^)]*)\)/.exec(color);
    if (!m) return color === 'transparent' ? 0 : 1;
    const parts = m[1].split(/[\s,/]+/).filter(Boolean);
    return parts.length > 3 ? Number(parts[3]) : 1;
  };
  const MEDIA = new Set(['IMG', 'VIDEO', 'CANVAS']);
  const opaque = (el) => {
    const s = css(el);
    if (s.visibility !== 'visible' || opacity(el) < 0.5) return false;
    return (
      MEDIA.has(el.tagName) ||
      alpha(s.backgroundColor) >= 0.5 ||
      (s.backdropFilter && s.backdropFilter !== 'none') ||
      /url\(/.test(s.backgroundImage)
    );
  };
  // Another element's own text drawn at the point (a transparent box whose words lie over these).
  const textAt = (t, x, y) =>
    !SKIP.has(t.tagName) &&
    css(t).visibility === 'visible' &&
    opacity(t) >= 0.5 &&
    lineRects(t).some(
      (q) => x > q.left + tol && x < q.right - tol && y > q.top + tol && y < q.bottom - tol,
    );
  const clips = (v) => v !== 'visible';
  const holdsPositioned = (s) =>
    s.transform !== 'none' ||
    s.perspective !== 'none' ||
    s.filter !== 'none' ||
    /paint|layout|strict|content/.test(s.contain);
  const containingBlock = (el) => {
    if (el instanceof SVGElement && !(el instanceof SVGSVGElement)) return el.parentElement;
    const pos = css(el).position;
    let a = el.parentElement;
    if (pos === 'fixed') {
      while (a && a !== document.documentElement && !holdsPositioned(css(a))) a = a.parentElement;
      return a === document.documentElement ? null : a;
    }
    if (pos === 'absolute') {
      while (a && a !== document.documentElement) {
        const s = css(a);
        if (s.position !== 'static' || holdsPositioned(s)) break;
        a = a.parentElement;
      }
    }
    return a === document.documentElement || a === document.body ? null : a;
  };
  const paddingBox = (a) => {
    const b = a.getBoundingClientRect();
    const left = b.left + a.clientLeft;
    const top = b.top + a.clientTop;
    return {
      left,
      top,
      right: left + (a.clientWidth || b.width),
      bottom: top + (a.clientHeight || b.height),
    };
  };
  // A rect cut to the viewport and every clipping box around the element.
  const clipped = (el, q) => {
    let r = {
      left: Math.max(0, q.left),
      top: Math.max(0, q.top),
      right: Math.min(vw, q.right),
      bottom: Math.min(vh, q.bottom),
    };
    for (let a = containingBlock(el); a; a = containingBlock(a)) {
      const s = css(a);
      const box = paddingBox(a);
      if (clips(s.overflowX))
        r = { ...r, left: Math.max(r.left, box.left), right: Math.min(r.right, box.right) };
      if (clips(s.overflowY))
        r = { ...r, top: Math.max(r.top, box.top), bottom: Math.min(r.bottom, box.bottom) };
    }
    return r;
  };
  // The visible part of a rect (at least 4 px either way), or null.
  const visible = (el, q) => {
    const r = clipped(el, q);
    return r.right - r.left >= 4 && r.bottom - r.top >= 4 ? r : null;
  };
  // The nearest ancestor that scrolls the element down (or the page), with its visible band.
  const scroller = (el) => {
    for (let a = el.parentElement; a && a !== document.body && a !== page; a = a.parentElement) {
      const o = css(a).overflowY;
      if ((o === 'auto' || o === 'scroll') && a.scrollHeight > a.clientHeight + tol) {
        const b = paddingBox(a);
        return {
          el: a,
          top: b.top,
          bottom: b.bottom,
          down: a.scrollTop,
          up: a.scrollHeight - a.clientHeight - a.scrollTop,
        };
      }
    }
    const s = document.scrollingElement ?? page;
    if (
      s.scrollHeight > vh + tol &&
      css(page).overflowY !== 'hidden' &&
      css(document.body).overflowY !== 'hidden'
    ) {
      return {
        el: null,
        top: 0,
        bottom: vh,
        down: s.scrollTop,
        up: s.scrollHeight - vh - s.scrollTop,
      };
    }
    return null;
  };
  // Does the box move with the scroller's content: inside the scroll box (or the page), and not
  // fixed to the viewport on the way (itself or an ancestor below the scroller position: fixed)?
  const scrollsWith = (sc, box) => {
    const top = sc.el ?? page;
    if (!top.contains(box)) return false;
    for (let a = box; a && a !== top; a = a.parentElement)
      if (css(a).position === 'fixed') return false;
    return true;
  };
  // Can scrolling move the line [top, bottom] clear of the box, into a part of the scroller's
  // band the box leaves free that is at least half the band (a bar at its edge, not a panel
  // over most of it: there the visitor would read the box's lines one at a time)?
  const scrollsClear = (line, box, sc) => {
    const lo = -sc.up;
    const hi = sc.down;
    const half = (sc.bottom - sc.top) / 2;
    const above = [
      Math.max(sc.top - line.top, lo),
      Math.min(box.top - line.bottom, sc.bottom - line.bottom, hi),
    ];
    const below = [
      Math.max(box.bottom - line.top, sc.top - line.top, lo),
      Math.min(sc.bottom - line.bottom, hi),
    ];
    return (
      (box.top - sc.top >= half && above[0] <= above[1]) ||
      (sc.bottom - box.bottom >= half && below[0] <= below[1])
    );
  };
  // The cover's branch: the cover, or its ancestor just below the one it shares with `el`.
  const branch = (cover, el) => {
    let b = cover;
    while (b.parentElement && !b.parentElement.contains(el)) b = b.parentElement;
    return b;
  };
  const hits = [];
  for (const el of scope ? [root, ...root.querySelectorAll('*')] : root.querySelectorAll('*')) {
    if (SKIP.has(el.tagName) || !ownText(el).trim()) continue;
    const s = css(el);
    if (s.visibility !== 'visible' || el.getClientRects().length === 0 || opacity(el) === 0)
      continue;
    const lines = lineRects(el).slice(0, 3);
    let seen = 0;
    let covered = 0;
    let first = null;
    for (const q of lines) {
      const r = visible(el, q);
      if (!r) continue;
      const y = (r.top + r.bottom) / 2;
      for (const f of [0.15, 0.5, 0.85]) {
        const x = r.left + (r.right - r.left) * f;
        let cover = null;
        let judged = false;
        for (const t of document.elementsFromPoint(x, y)) {
          if (t === el || el.contains(t)) {
            judged = true;
            break;
          }
          if (t.contains(el)) break;
          if (!cover && (opaque(t) || textAt(t, x, y))) cover = t;
        }
        if (!judged) continue;
        seen += 1;
        if (!cover) continue;
        const sc = scroller(el);
        // The cover as far as it is seen (a panel cut by its own scrolling column).
        const box = clipped(cover, cover.getBoundingClientRect());
        if (sc && !scrollsWith(sc, cover) && scrollsClear(q, box, sc)) continue;
        covered += 1;
        first ??= { cover, x: Math.round(x), y: Math.round(y) };
      }
    }
    if (!covered) continue;
    let owner = null;
    for (let a = el.parentElement; a && !owner; a = a.parentElement)
      if ((a.getAttribute('class') ?? '').trim()) owner = named(a);
    const cs = css(first.cover);
    hits.push({
      ...named(el),
      owner,
      text: ownText(el),
      kind: 'covered',
      by: named(branch(first.cover, el)),
      box: named(first.cover),
      covered,
      seen,
      at: [first.x, first.y],
      paint: !opaque(first.cover)
        ? 'its own text'
        : MEDIA.has(first.cover.tagName)
          ? `its ${tagOf(first.cover)} content`
          : alpha(cs.backgroundColor) >= 0.5
            ? cs.backgroundColor
            : cs.backdropFilter && cs.backdropFilter !== 'none'
              ? `backdrop-filter ${cs.backdropFilter}`
              : 'a background image',
    });
  }
  return hits;
}

/**
 * Runs inside the page (#259): the bubbles and menus the page at rest does not show, each with
 * the control that opens it, marked for the probe to open one at a time (`data-layout-open` on
 * the control, the same number as `data-layout-shut` on a bubble). Self-contained.
 * - A bubble: an element of role tooltip not shown now (no box, not visible, or at opacity 0 on
 *   it or an ancestor), opened by hovering the element whose aria-describedby names it, else its
 *   parent (the hint or anchor that holds it). One shown at rest is measured with the page.
 * - A menu: a button with aria-expanded="false" and aria-haspopup or aria-controls, opened by a
 *   click; what it opens is the element its aria-controls names once open (openedScope).
 * A control the visitor cannot reach (no box, not visible, transparent) is left out. Each comes
 * with its label: its aria-label, else its own text outside the bubble, else a descendant's
 * aria-label, else, for a bubble's control with nothing of its own to read (a playback bar's
 * tick), the bubble's text.
 */
export function markOpenings() {
  const css = (el) => getComputedStyle(el);
  const named = (el) => ({ tag: el.tagName.toLowerCase(), cls: el.getAttribute('class') ?? '' });
  const flat = (t) => (t ?? '').replace(/\s+/g, ' ').trim();
  const shown = (el) => {
    if (el.getClientRects().length === 0 || css(el).visibility !== 'visible') return false;
    for (let a = el; a && a.nodeType === Node.ELEMENT_NODE; a = a.parentElement)
      if (css(a).opacity === '0') return false;
    return true;
  };
  const labelOf = (el, tip) => {
    const aria = flat(el.getAttribute('aria-label'));
    if (aria) return aria;
    let text = '';
    const walk = (node) => {
      for (const c of node.childNodes) {
        if (c === tip) continue;
        if (c.nodeType === Node.TEXT_NODE) text += ` ${c.textContent}`;
        else if (c.nodeType === Node.ELEMENT_NODE) walk(c);
      }
    };
    walk(el);
    if (flat(text)) return flat(text);
    for (const d of el.querySelectorAll('[aria-label]'))
      if (!tip?.contains(d)) return flat(d.getAttribute('aria-label'));
    return '';
  };
  const out = [];
  let n = 0;
  for (const tip of document.querySelectorAll('[role="tooltip"]')) {
    if (shown(tip)) continue;
    const by = tip.id
      ? document.querySelector(`[aria-describedby~="${CSS.escape(tip.id)}"]`)
      : null;
    const control = by ?? tip.parentElement;
    if (!control || control === document.body || !shown(control)) continue;
    n += 1;
    control.setAttribute('data-layout-open', String(n));
    tip.setAttribute('data-layout-shut', String(n));
    const label = labelOf(control, tip) || flat(tip.textContent);
    out.push({ n, how: 'hover', control: { ...named(control), label } });
  }
  for (const button of document.querySelectorAll('button[aria-expanded="false"]')) {
    if (!button.hasAttribute('aria-haspopup') && !button.hasAttribute('aria-controls')) continue;
    if (!shown(button)) continue;
    n += 1;
    button.setAttribute('data-layout-open', String(n));
    out.push({ n, how: 'click', control: { ...named(button), label: labelOf(button, null) } });
  }
  return out;
}

/**
 * Runs inside the page, polled after the probe opens `opening` (markOpenings'): the selector of
 * what it opened once it is open and settled, else null. A bubble is open when it is shown and
 * no transition or animation of its own runs (its fade, and any delay before it, are over); a menu when
 * its button says aria-expanded="true" and the element its aria-controls names is shown, marked
 * then with the opening's number.
 */
export function openedScope(opening) {
  const css = (el) => getComputedStyle(el);
  const shown = (el) => {
    if (el.getClientRects().length === 0 || css(el).visibility !== 'visible') return false;
    for (let a = el; a && a.nodeType === Node.ELEMENT_NODE; a = a.parentElement)
      if (css(a).opacity === '0') return false;
    return true;
  };
  // Its own transitions and animations over, save one that loops for ever (a spinner).
  const settled = (el) =>
    el
      .getAnimations()
      .every(
        (a) => a.playState !== 'running' || a.effect?.getComputedTiming().iterations === Infinity,
      );
  const mark = `[data-layout-shut="${opening.n}"]`;
  if (opening.how === 'hover') {
    const tip = document.querySelector(mark);
    return tip && shown(tip) && settled(tip) ? mark : null;
  }
  const button = document.querySelector(`[data-layout-open="${opening.n}"]`);
  if (button?.getAttribute('aria-expanded') !== 'true') return null;
  const id = button.getAttribute('aria-controls');
  const menu = id ? document.getElementById(id) : null;
  if (!menu || !shown(menu) || !settled(menu)) return null;
  menu.setAttribute('data-layout-shut', String(opening.n));
  return mark;
}

/**
 * Runs inside the page, once `opening` has not opened in time (openedScope stayed null): why, in
 * words, for its finding (did not open); for a bubble, what the pointer lay on (`opening.at`, the
 * point the probe moved it to) where that is not its control. Self-contained.
 */
export function whyNotOpened(opening) {
  const css = (el) => getComputedStyle(el);
  const shown = (el) => {
    if (el.getClientRects().length === 0 || css(el).visibility !== 'visible') return false;
    for (let a = el; a && a.nodeType === Node.ELEMENT_NODE; a = a.parentElement)
      if (css(a).opacity === '0') return false;
    return true;
  };
  const control = document.querySelector(`[data-layout-open="${opening.n}"]`);
  if (!control) return 'its control left the page';
  if (opening.how === 'hover') {
    const tip = document.querySelector(`[data-layout-shut="${opening.n}"]`);
    if (!tip) return 'its bubble left the page';
    if (shown(tip)) return 'its bubble was still moving';
    const on = opening.at ? document.elementFromPoint(opening.at[0], opening.at[1]) : null;
    if (!on || control.contains(on)) return 'its bubble stayed hidden';
    const cls = (on.getAttribute('class') ?? '').split(/\s+/)[0];
    const local = /^_(.+)_[a-z0-9]{5}_\d+$/i.exec(cls)?.[1] ?? cls;
    const name = `${on.tagName.toLowerCase()}${local ? `.${local}` : ''}`;
    const [x, y] = opening.at.map((v) => Math.round(v));
    return `its bubble stayed hidden, the pointer at ${x}, ${y} on ${name}`;
  }
  if (control.getAttribute('aria-expanded') !== 'true')
    return 'its button stayed aria-expanded="false"';
  const id = control.getAttribute('aria-controls');
  const menu = id ? document.getElementById(id) : null;
  if (!menu) return 'its button names no element it opened (aria-controls)';
  return shown(menu) ? 'what it opened was still moving' : 'what it opened stayed hidden';
}
