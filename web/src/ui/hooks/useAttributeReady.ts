import { useCallback, useEffect, useState } from 'react';

/**
 * True once any descendant of the element given the returned ref carries
 * `attribute="value"` (e.g. a canvas marking `data-scene-ready="true"`),
 * so a page can report itself ready only after its 3D scene is on screen.
 *
 * The ref is a callback: the observer attaches when the element mounts,
 * whenever that is. (An effect on a ref object ran only on mount, so an
 * element that appeared after a first render without it, the care home's
 * stage under its old loading placeholder, was never watched and the page
 * never said it was ready.)
 */
export function useAttributeReady<T extends HTMLElement>(
  attribute: string,
  value = 'true',
): [(element: T | null) => void, boolean] {
  const [root, setRoot] = useState<T | null>(null);
  const [ready, setReady] = useState(false);
  const ref = useCallback((element: T | null) => setRoot(element), []);
  useEffect(() => {
    if (!root || ready) return undefined;
    const selector = `[${attribute}="${value}"]`;
    const observer = new MutationObserver(() => check());
    const check = () => {
      if (!root.querySelector(selector)) return;
      setReady(true);
      observer.disconnect();
    };
    observer.observe(root, {
      subtree: true,
      attributes: true,
      attributeFilter: [attribute],
      childList: true,
    });
    // Already marked when it mounted: no mutation will say so.
    queueMicrotask(check);
    return () => observer.disconnect();
  }, [root, attribute, value, ready]);
  return [ref, ready];
}
