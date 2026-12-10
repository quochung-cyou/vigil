/**
 * Colours of the measured point clouds [D]. One cool, depth-shaded tone
 * for the room (what the sensor measured reads as one material, its holes
 * where it cannot see stay dark), and a warm accent for the points the
 * product segmented as a person, so a measured person never looks like the
 * simulated body (indigo-violet in points mode). With class colours, the
 * furniture classes get distinct hues on neutral structure.
 */

export type CloudColors = 'depth' | 'classes';

/** The room's tone (periwinkle blue-grey) [D]. */
export const ROOM_TONE = '#8fa2dc';
/** A measured person (warm vermilion) [D]. */
export const MEASURED_PERSON = '#ff6a3d';

/** Class colours by class name, for the class view [D]; unknown classes are neutral. */
const CLASS_COLOR: Readonly<Record<string, string>> = {
  floor: '#9aa2b1',
  wall: '#b8bfcb',
  other: '#8e949e',
  bed: '#56c2ae',
  chair: '#b98ad8',
  furniture: '#d2ad78',
  obstacle: '#d2ad78',
  walker: '#e2cf6a',
  robot: '#e9e3d8',
  person: MEASURED_PERSON,
};
export const UNKNOWN_CLASS = '#9aa0a6';

/** Up to this many classes per cloud (the shader's colour table) [D]. */
export const MAX_CLASSES = 16;

export function classColor(name: string): string {
  return CLASS_COLOR[name] ?? UNKNOWN_CLASS;
}

/** Index of the person class in a cloud's class names, or −1. */
export function personClass(classNames: readonly string[]): number {
  return classNames.indexOf('person');
}
