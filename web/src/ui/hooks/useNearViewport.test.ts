// @vitest-environment jsdom
import { act, createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { NEAR_MARGIN, useNearViewport } from './useNearViewport';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

/** IntersectionObservers made, so the test can say when their element comes near. */
const observers: { cb: IntersectionObserverCallback; margin?: string; disconnected: boolean }[] =
  [];
class FakeObserver {
  private readonly rec;
  constructor(cb: IntersectionObserverCallback, opts?: IntersectionObserverInit) {
    this.rec = { cb, margin: opts?.rootMargin, disconnected: false };
    observers.push(this.rec);
  }
  observe() {}
  disconnect() {
    this.rec.disconnected = true;
  }
}
(globalThis as { IntersectionObserver?: unknown }).IntersectionObserver = FakeObserver;

/** A stage that mounts its content only when near the viewport (when `watch`). */
function Stage({ watch }: { watch: boolean }) {
  const [ref, near] = useNearViewport<HTMLDivElement>(watch);
  return createElement('div', { ref, id: 'stage' }, near ? 'mounted' : 'waiting');
}

const container = document.createElement('div');
document.body.append(container);
const root = createRoot(container);
const said = () => document.getElementById('stage')?.textContent;

afterEach(() => {
  act(() => root.render(null));
  observers.length = 0;
});

describe('useNearViewport', () => {
  it('mounts at once when not asked to wait', () => {
    act(() => root.render(createElement(Stage, { watch: false })));
    expect(said()).toBe('mounted');
    expect(observers).toHaveLength(0);
  });

  it('waits until the element comes near, then stays mounted', () => {
    act(() => root.render(createElement(Stage, { watch: true })));
    expect(said()).toBe('waiting');
    const o = observers[0];
    expect(o?.margin).toBe(NEAR_MARGIN);
    act(() => o?.cb([{ isIntersecting: false } as IntersectionObserverEntry], {} as never));
    expect(said()).toBe('waiting');
    act(() => o?.cb([{ isIntersecting: true } as IntersectionObserverEntry], {} as never));
    expect(said()).toBe('mounted');
    expect(o?.disconnected).toBe(true);
  });
});
