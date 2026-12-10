import type { Activity } from './ringModel';

/** Glow colours of the activity arcs on the 3D day ring (scene colours, not chart series). */
export const ACTIVITY_COLOR: Record<Activity, string> = {
  asleep: '#4a6dff',
  inBed: '#8fb0ff',
  seated: '#e0a86a',
  moving: '#ffaa2b',
  bathroom: '#5fd0dc',
  floor: '#ff4d4d',
  away: '#7d7a74',
};
