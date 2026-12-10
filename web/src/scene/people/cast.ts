/**
 * The cast: everyone who appears anywhere in the frames a feed holds. The
 * scene mounts one figure per cast member up front (materials compiled once
 * at load) and each figure hides itself while its person is absent, instead
 * of mounting when someone walks in (a shader compile and allocations
 * mid-playback).
 */
import type { Role, WorldFrame } from '@/data/contract';

export interface CastMember {
  id: string;
  role: Role;
}

/** Everyone in `frames`, sorted by id, with the role of their first appearance. */
export function castOf(frames: readonly WorldFrame[]): CastMember[] {
  const seen = new Map<string, Role>();
  for (const f of frames) for (const p of f.people) if (!seen.has(p.id)) seen.set(p.id, p.role);
  return [...seen.entries()]
    .map(([id, role]) => ({ id, role }))
    .sort((a, b) => a.id.localeCompare(b.id));
}

/** Stable string form of a cast (selector output: re-render only when the cast changes). */
export function castKey(cast: readonly CastMember[]): string {
  return cast.map((c) => `${c.id}|${c.role}`).join(',');
}

export function parseCastKey(key: string): CastMember[] {
  if (!key) return [];
  return key.split(',').map((entry) => {
    const [id = '', role = 'Unknown'] = entry.split('|');
    return { id, role: role as Role };
  });
}
