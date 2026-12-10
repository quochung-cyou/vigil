// @vitest-environment jsdom
import { act, createElement, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { useAttributeReady } from './useAttributeReady';

// React's act() outside a test library.
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

/**
 * A page that shows a placeholder first and its stage (the watched element)
 * only when its button is pressed, as the care home did before its stage
 * shell; the stage's canvas wrapper carries the marker from the start when
 * `marked`. It writes what the hook says into #ready.
 */
function Page({ marked }: { marked: boolean }) {
  const [show, setShow] = useState(false);
  const [ref, ready] = useAttributeReady<HTMLDivElement>('data-scene-ready');
  const stage = show
    ? createElement(
        'div',
        { ref },
        createElement('div', {
          id: 'canvas-wrap',
          'data-scene-ready': marked ? 'true' : undefined,
        }),
      )
    : createElement('p', null, 'Loading');
  return createElement(
    'main',
    null,
    createElement('button', { id: 'show', onClick: () => setShow(true) }),
    createElement('output', { id: 'ready' }, ready ? 'ready' : 'waiting'),
    stage,
  );
}

const container = document.createElement('div');
document.body.append(container);
const root = createRoot(container);
const said = () => document.getElementById('ready')?.textContent;
const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

afterEach(() => act(() => root.render(null)));

describe('useAttributeReady', () => {
  it('watches an element that mounts after the first render', async () => {
    act(() => root.render(createElement(Page, { marked: false })));
    act(() => document.getElementById('show')?.click());
    await settle();
    expect(said()).toBe('waiting');
    // The scene marks itself later (SceneCanvas sets the attribute after its first frames).
    document.getElementById('canvas-wrap')?.setAttribute('data-scene-ready', 'true');
    await settle();
    expect(said()).toBe('ready');
  });

  it('is ready at once when the late element already carries the marker', async () => {
    act(() => root.render(createElement(Page, { marked: true })));
    await settle();
    expect(said()).toBe('waiting');
    act(() => document.getElementById('show')?.click());
    await settle();
    expect(said()).toBe('ready');
  });
});
