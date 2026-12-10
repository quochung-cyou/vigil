/**
 * Capture what the viewer actually sees: the compositor's frames through the
 * DevTools screencast (JPEG), tagged with the scenario phase, then the mean
 * luma of the scene area of each frame, measured in a separate page.
 */

/**
 * Scene area inside the 1600×1000 twin layout that no glass panel covers
 * (fractions of the viewport): left of the 390 px right column, below the
 * view controls, above the playback bar.
 */
export const SCENE_REGION = { x0: 0.18, x1: 0.66, y0: 0.16, y1: 0.82 };

/** Start the screencast. `phaseOf()` names the phase each frame belongs to. */
export async function startCapture(cdp, phaseOf, { maxWidth = 480, maxHeight = 300 } = {}) {
  const captures = [];
  const onFrame = (f) => {
    captures.push({ phase: phaseOf(), wallMs: Date.now(), data: f.data });
    cdp.send('Page.screencastFrameAck', { sessionId: f.sessionId }).catch(() => {});
  };
  cdp.on('Page.screencastFrame', onFrame);
  await cdp.send('Page.startScreencast', {
    format: 'jpeg',
    quality: 70,
    maxWidth,
    maxHeight,
    everyNthFrame: 1,
  });
  return {
    captures,
    stop: async () => {
      await cdp.send('Page.stopScreencast').catch(() => {});
      cdp.off('Page.screencastFrame', onFrame);
    },
  };
}

/** Set `luma` (0-255, Rec. 709 weights) on each capture, over `region`. */
export async function measureLuma(browser, captures, region = SCENE_REGION) {
  const page = await browser.newPage();
  try {
    for (let i = 0; i < captures.length; i += 40) {
      const batch = captures.slice(i, i + 40);
      const lumas = await page.evaluate(
        async ({ items, r }) => {
          const out = [];
          for (const b64 of items) {
            const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
            const bmp = await createImageBitmap(new Blob([bytes], { type: 'image/jpeg' }));
            const x = Math.floor(r.x0 * bmp.width);
            const y = Math.floor(r.y0 * bmp.height);
            const w = Math.max(1, Math.floor((r.x1 - r.x0) * bmp.width));
            const h = Math.max(1, Math.floor((r.y1 - r.y0) * bmp.height));
            const canvas = new OffscreenCanvas(w, h);
            const g = canvas.getContext('2d');
            g.drawImage(bmp, -x, -y);
            const d = g.getImageData(0, 0, w, h).data;
            let s = 0;
            for (let k = 0; k < d.length; k += 4)
              s += 0.2126 * d[k] + 0.7152 * d[k + 1] + 0.0722 * d[k + 2];
            out.push(s / (d.length / 4));
          }
          return out;
        },
        { items: batch.map((c) => c.data), r: region },
      );
      batch.forEach((c, j) => {
        c.luma = lumas[j];
      });
    }
  } finally {
    await page.close();
  }
}
