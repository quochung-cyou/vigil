/**
 * Scene colours. Warm off-white and oak for the architecture, matte warm
 * white for the robot, and the AI overlay accents (violet detections, blue
 * resident point cloud, green staff, amber robot light ≥ 590 nm).
 * Overlay colours used with bloom are given with an intensity multiplier.
 */
export const PALETTE = {
  background: { inner: '#1b1612', outer: '#070605' },
  slab: '#211d19',
  slabEdge: '#2b2621',
  corridor: '#3b3631',
  wall: '#e9e3d9',
  wallCap: '#4a4038',
  floor: { oak: '#b08a62', vinyl: '#a9a59c', tile: '#cfccc4', grout: '#9c988f' },
  oak: '#b7895c',
  oakDark: '#8a6443',
  offWhite: '#ece6dc',
  linen: '#e7e1d6',
  blanket: '#8f9aa6',
  fabric: '#a79a87',
  fabricDark: '#6e665c',
  metal: '#b9bcc0',
  darkMetal: '#3a3b3e',
  chrome: '#d9dcdf',
  rubber: '#1d1d1f',
  ceramic: '#f3f1ec',
  glass: '#9fb7c9',
  leaf: '#5f7d55',
  leafDark: '#3f5a3b',
  pot: '#6b5d52',
  lampShade: '#f2e6cf',
  lampGlow: '#ffc98a',
  robotShell: '#ebe5dc',
  robotBumper: '#5b544d',
  robotFace: '#24211f',
  robotEye: '#ffe7c4',
  robotNeck: '#cdc8c0',
  robotLens: '#0b0c10',
  robotSensor: '#1b1c1f',
  /** Emergency stop mushroom button (signal red). */
  robotEstop: '#c8302c',
  pedestal: '#110e0c',
  pcb: '#0e1513',
  pcbTrace: '#b98b4a',
  chip: '#17181b',
  system: {
    process: '#9b7bff',
    hub: '#ffaa2b',
    sensor: '#5aa2ff',
    cloud: '#e9e4ff',
    app: '#3ecf8e',
    link: '#6f5fae',
  },

  moonlight: '#9db7ff',
  keyLight: '#ffd6a6',
  fill: '#3b4a6b',
  ground: '#1a120c',

  amber: '#ffaa2b',
  detection: '#9b7bff',
  resident: '#5aa2ff',
  staff: '#3ecf8e',
  visitor: '#c3c2b7',
  sensor: '#8fb8ff',
  radar: '#7fd8ff',
  lidar: '#ff6b8f',
  // KeepOut: no layout or map carries one yet (the cloud refuses it until the robot enforces it, N-32).
  zone: {
    BedExit: '#9b7bff',
    BathroomDoor: '#7fb2ff',
    ApartmentExit: '#c3c2b7',
    KeepOut: '#ff8f5e',
  },
  alarm: { critical: '#ff4d4d', warning: '#ffbf3a', serious: '#ff8f5e', good: '#3ccf6a' },
} as const;

/** Emissive multipliers above 1 push a colour past the bloom threshold. */
export const GLOW = {
  subtle: 1.4,
  medium: 2.4,
  strong: 4,
} as const;
