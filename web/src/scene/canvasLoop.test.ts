import { describe, expect, it } from 'vitest';
import { canvasLoop } from './canvasLoop';

describe('canvasLoop', () => {
  it('an always canvas renders every frame and is judged by the quality monitor', () => {
    expect(canvasLoop('always', false, false)).toEqual({ frameloop: 'always', monitor: true });
    expect(canvasLoop('always', false, true)).toEqual({ frameloop: 'always', monitor: true });
  });

  it('a demand canvas renders continuously until ready, then only when invalidated', () => {
    expect(canvasLoop('demand', false, false).frameloop).toBe('always');
    expect(canvasLoop('demand', false, true).frameloop).toBe('demand');
  });

  it('never lets sparse on-demand frames step the page quality down', () => {
    expect(canvasLoop('demand', false, false).monitor).toBe(false);
    expect(canvasLoop('demand', false, true).monitor).toBe(false);
  });

  it('renders nothing while the GPU warm-up runs, then loops as asked', () => {
    expect(canvasLoop('always', false, false, true).frameloop).toBe('never');
    expect(canvasLoop('demand', true, false, true).frameloop).toBe('never');
    expect(canvasLoop('always', false, false, false).frameloop).toBe('always');
  });

  it('still mode (captures) stops the loop once ready, whatever the canvas asks', () => {
    expect(canvasLoop('always', true, false)).toEqual({ frameloop: 'always', monitor: false });
    expect(canvasLoop('always', true, true)).toEqual({ frameloop: 'demand', monitor: false });
  });
});
