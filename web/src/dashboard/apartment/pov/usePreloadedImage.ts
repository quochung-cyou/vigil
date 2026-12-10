import { useEffect, useState } from 'react';

/**
 * The newest image URL that has finished loading and decoding. While the
 * next image decodes the previous one stays on screen, so an <img> that
 * follows playback never flashes blank.
 */
export function usePreloadedImage(src: string): string | null {
  const [shown, setShown] = useState<string | null>(null);
  useEffect(() => {
    if (!src) return undefined;
    let cancelled = false;
    const image = new Image();
    image.src = src;
    image
      .decode()
      .catch(() => undefined)
      .then(() => {
        if (!cancelled) setShown(src);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [src]);
  return shown;
}
