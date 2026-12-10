/**
 * Unit geometries shared by every primitive part (scaled per mesh), so a
 * scene with hundreds of boxes and cylinders uploads each shape once.
 */
import { BoxGeometry, CylinderGeometry, SphereGeometry } from 'three';

export const UNIT_BOX = new BoxGeometry(1, 1, 1);
/** Radius 1, height 1, along +y, centred. */
export const UNIT_CYLINDER = new CylinderGeometry(1, 1, 1, 28, 1);
export const UNIT_SPHERE = new SphereGeometry(1, 24, 16);
