/**
 * Every robot dimension, from the hardware export's RobotGeometry (vigil-hw
 * `RobotDesign`, the same source as the URDF, the MJCF and the simulator).
 * The 3D model, the hardware drawing and the exploded view all read from
 * here.
 *
 * Heights are metres above the floor; the base centre is at the origin.
 * Only purely visual proportions that the design does not fix (neck tube
 * radii, eye size, light-ring tube) are fractions of design dimensions, and
 * named.
 */
import type { RobotGeometry } from '@/data/contract';

/** Telescoping neck: tube radii as fractions of the head radius, outermost first (styling). */
export const NECK_TUBE_RADII = [0.5, 0.41, 0.32] as const;
/** Each neck tube overlaps the next by this much when extended (styling). */
export const NECK_OVERLAP_M = 0.03;

export interface NeckTube {
  readonly radius: number;
  readonly bottom: number;
  readonly top: number;
}

export interface CliffSensor {
  /** Mount on the shell and the floor spot of its beam, robot frame [x, y]. */
  readonly mount: readonly [number, number];
  readonly spot: readonly [number, number];
  readonly height: number;
}

export interface RobotDimensions {
  readonly baseRadius: number;
  readonly baseHeight: number;
  /** Top of the cylindrical body, where the dome starts. */
  readonly bodyTop: number;
  readonly domeRise: number;
  /** Sphere radius whose cap forms the dome. */
  readonly domeSphereRadius: number;
  readonly bumper: {
    readonly bottom: number;
    readonly top: number;
    readonly radius: number;
    readonly segments: number;
  };
  readonly ring: { readonly z: number; readonly radius: number; readonly tube: number };
  readonly wheel: { readonly radius: number; readonly width: number; readonly track: number };
  readonly casters: {
    readonly radius: number;
    readonly at: readonly (readonly [number, number])[];
  };
  readonly cliff: readonly CliffSensor[];
  readonly estop: readonly [number, number];
  readonly head: {
    /** Horizontal radius (half the head diameter). */
    readonly radius: number;
    readonly height: number;
    readonly eyeSpacing: number;
    readonly eyeRadius: number;
    readonly shutterRadius: number;
  };
  readonly neckMax: number;
  readonly neckMin: number;
}

export function robotDimensions(g: RobotGeometry): RobotDimensions {
  const baseRadius = g.baseRadiusM;
  const domeRise = g.domeRiseM;
  const headDiameter = 2 * g.headRadiusM;
  // Sphere through the rim (r = baseRadius) with rise h: R = (r² + h²) / 2h.
  const domeSphereRadius = (baseRadius ** 2 + domeRise ** 2) / (2 * domeRise);
  return {
    baseRadius,
    baseHeight: g.baseHeightM,
    bodyTop: g.baseHeightM - domeRise,
    domeRise,
    domeSphereRadius,
    bumper: {
      bottom: g.bumperZ0M,
      top: g.bumperZ1M,
      radius: g.bumperRadiusM,
      segments: g.bumperSegments,
    },
    ring: {
      z: g.baseHeightM - domeRise,
      radius: baseRadius * 0.995,
      tube: Math.max(0.004, baseRadius * 0.02),
    },
    wheel: { radius: g.wheelRadiusM, width: g.wheelWidthM, track: g.wheelOffsetM },
    casters: { radius: g.casterRadiusM, at: g.casters.map((c) => [c[0], c[1]] as const) },
    cliff: g.cliffSensors.map((m, i) => ({
      mount: [m[0], m[1]] as const,
      spot: [g.cliffSpots[i]?.[0] ?? m[0], g.cliffSpots[i]?.[1] ?? m[1]] as const,
      height: g.cliffHeightM,
    })),
    estop: [g.estop[0], g.estop[1]],
    head: {
      radius: g.headRadiusM,
      height: g.headHeightM,
      eyeSpacing: headDiameter * 0.34,
      eyeRadius: headDiameter * 0.06,
      shutterRadius: headDiameter * 0.075,
    },
    neckMax: g.neckMaxM,
    neckMin: 0,
  };
}

/** Height of the head centre for a neck extension (clamped to the design range). */
export function headCenterZ(dims: RobotDimensions, neckM: number): number {
  const neck = Math.min(dims.neckMax, Math.max(dims.neckMin, neckM));
  return dims.baseHeight + neck + dims.head.height / 2;
}

/** Overall height of the robot for a neck extension. */
export function overallHeight(dims: RobotDimensions, neckM: number): number {
  return headCenterZ(dims, neckM) + dims.head.height / 2;
}

/**
 * The visible telescoping tubes for a neck extension: each tube carries a
 * third of the extension plus an overlap; nothing shows when retracted.
 */
export function neckTubes(dims: RobotDimensions, neckM: number): NeckTube[] {
  const neck = Math.min(dims.neckMax, Math.max(dims.neckMin, neckM));
  if (neck <= 1e-4) return [];
  const step = neck / NECK_TUBE_RADII.length;
  return NECK_TUBE_RADII.map((fraction, i) => ({
    radius: dims.head.radius * fraction,
    bottom:
      dims.baseHeight -
      (i === 0 ? dims.domeRise * 0.5 : 0) +
      i * step -
      (i > 0 ? NECK_OVERLAP_M : 0),
    top: dims.baseHeight + (i + 1) * step,
  }));
}
