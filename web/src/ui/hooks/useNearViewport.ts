import { useCallback, useEffect, useState } from 'react';

/** How far outside the viewport an element counts as near, so it is ready when scrolled to [D]. */
export const NEAR_MARGIN = '300px';

/**
 * True once the element given the returned ref is within NEAR_MARGIN of the
 * viewport (IntersectionObserver, which also sees scroll containers' clips),
 * and from then on. With `watch` false it is true at once: nothing waits.
 */
export function useNearViewport<T extends Element>(
  watch: boolean,
): [(element: T | null) => void, boolean] {
  const [element, setElement] = useState<T | null>(null);
  const [near, setNear] = useState(!watch);
  const ref = useCallback((el: T | null) => setElement(el), []);
  useEffect(() => {
    if (near || !element) return undefined;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setNear(true);
          observer.disconnect();
        }
      },
      { rootMargin: NEAR_MARGIN },
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, [element, near]);
  return [ref, near];
}
