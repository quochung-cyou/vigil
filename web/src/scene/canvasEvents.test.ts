import { describe, expect, it, vi } from 'vitest';
import type { RootState } from '@react-three/fiber';
import { canvasEvents } from './canvasEvents';

type Store = Parameters<typeof canvasEvents>[0];

/** The slice of R3F's store its pointer-event manager reads when it connects. */
function fakeStore() {
  const set = vi.fn();
  let handlers: Record<string, unknown> = {};
  const store = {
    getState: () => ({ set, events: { handlers, disconnect: undefined } }) as unknown as RootState,
  } as unknown as Store;
  return { store, set, setHandlers: (h: Record<string, unknown>) => (handlers = h) };
}

describe('canvasEvents', () => {
  it('skips connecting when the canvas container is already gone', () => {
    const { store, set } = fakeStore();
    const e = canvasEvents(store);
    expect(() => e.connect?.(null as unknown as HTMLElement)).not.toThrow();
    expect(set).not.toHaveBeenCalled();
  });

  it('connects every pointer handler to a live container', () => {
    const { store, set, setHandlers } = fakeStore();
    const e = canvasEvents(store);
    setHandlers(e.handlers ?? {});
    const addEventListener = vi.fn<(type: string) => void>();
    e.connect?.({ addEventListener } as unknown as HTMLElement);
    expect(set).toHaveBeenCalledOnce();
    expect(addEventListener.mock.calls.map((c) => c[0])).toContain('pointermove');
  });
});
