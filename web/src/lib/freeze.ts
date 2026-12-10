/**
 * Read-only in fact, not just by agreement: data shared across mounts (a
 * cached recording, a memoised layout) is deep-frozen in dev and test
 * builds, so an in-place write anywhere throws where it happens (ES modules
 * run in strict mode) instead of quietly changing every other reader's copy.
 * Production builds leave it as it is, at no cost.
 */

/** Objects frozen with everything under them, by deepFreeze (skipped when met again). */
const frozenDeep = new WeakSet<object>();

/**
 * Freeze `value` and every object and array reachable from its own enumerable
 * properties. Typed arrays and DataViews are left writable (they cannot be
 * frozen). Shared and cyclic structure is visited once. Returns `value`.
 */
export function deepFreeze<T>(value: T): T {
  const stack: unknown[] = [value];
  while (stack.length > 0) {
    const v = stack.pop();
    if (typeof v !== 'object' || v === null || frozenDeep.has(v) || ArrayBuffer.isView(v)) continue;
    frozenDeep.add(v);
    Object.freeze(v);
    if (Array.isArray(v)) {
      for (let i = 0; i < v.length; i += 1) stack.push(v[i]);
    } else {
      for (const key of Object.keys(v)) stack.push((v as Record<string, unknown>)[key]);
    }
  }
  return value;
}

/** `value`, deep-frozen in dev and test builds (deepFreeze); as it is in production. */
export function devFreeze<T>(value: T): T {
  return import.meta.env.DEV ? deepFreeze(value) : value;
}
