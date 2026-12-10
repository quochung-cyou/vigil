/**
 * A stylesheet's blocks as text, for the tests that pin what a breakpoint does
 * (navBreakpoint.test.mjs, stageBreakpoint.test.mjs): they read the CSS here, as a test under src
 * reads a stylesheet as an empty string.
 */

/** The body of a stylesheet's `@media <condition> { ... }` block ('' if it has none). */
export function mediaBlock(css, condition) {
  const start = css.indexOf(`@media ${condition} {`);
  if (start < 0) return '';
  let depth = 0;
  for (let i = css.indexOf('{', start); i < css.length; i += 1) {
    if (css[i] === '{') depth += 1;
    else if (css[i] === '}' && --depth === 0) return css.slice(css.indexOf('{', start) + 1, i);
  }
  return '';
}

/** The declarations of `selector`'s rule in a block ('' if it has none). */
export function ruleOf(block, selector) {
  const literal = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const m = new RegExp(`(?:^|\\n)\\s*${literal} \\{([^}]*)\\}`).exec(block);
  return m ? m[1] : '';
}
