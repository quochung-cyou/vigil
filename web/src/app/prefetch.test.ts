import { describe, expect, it } from 'vitest';
import type { RouteObject } from 'react-router';
import { prefetchCode, prefetchPage, registerDataPrefetch, registerRoutes } from './prefetch';

describe('prefetch', () => {
  it('starts each matched route’s code once, and again after a failure', async () => {
    const calls: string[] = [];
    let failSystem = true;
    const lazy = (name: string) => () => {
      calls.push(name);
      if (name === 'system' && failSystem) return Promise.reject(new Error('offline'));
      return Promise.resolve({});
    };
    const table: RouteObject[] = [
      { path: 'resident/:id?', lazy: lazy('resident') },
      { path: 'system', lazy: lazy('system') },
    ];
    registerRoutes([{ path: '/', children: table }]);
    prefetchCode('/resident/resident-1?lens=family');
    prefetchCode('/resident/resident-2');
    expect(calls).toEqual(['resident']);
    prefetchCode('/system');
    await Promise.resolve();
    await Promise.resolve();
    failSystem = false;
    prefetchCode('/system');
    expect(calls).toEqual(['resident', 'system', 'system']);
    prefetchCode('/nowhere');
    expect(calls).toHaveLength(3);
  });

  it('starts the data a page opens on, for every registered prefetcher', () => {
    registerRoutes([]);
    const seen: string[] = [];
    registerDataPrefetch((path) => seen.push(path));
    prefetchPage('/t/demo/s/site-1');
    expect(seen).toEqual(['/t/demo/s/site-1']);
  });
});
