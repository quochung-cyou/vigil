/**
 * The System page's materials, created once per canvas: the electronics
 * (solder mask in the boards' real colours, gold, nickel lids, silicon,
 * epoxy packages, connector steel, white plastic housings) and the software
 * drawn on it (process blocks by evidence, the cores, message glow).
 * Everything else comes from the shared library (materials/materials.ts).
 */
import { useEffect, useMemo } from 'react';
import {
  Color,
  DoubleSide,
  LineBasicMaterial,
  MeshBasicMaterial,
  MeshPhysicalMaterial,
  MeshStandardMaterial,
  type Material,
} from 'three';
import { PALETTE } from '@/scene/materials/palette';

/** Solder-mask colours of the real boards: Pi 5 green, LaunchPad red, the radar and pendant boards black. */
const MASK = { green: '#1d5b3d', red: '#8e1f24', black: '#131416' } as const;

/** Process colours: a measured QNX process glows violet, the gateway amber (it forwards every call). */
export const PROCESS_COLOR = PALETTE.system.process;
export const GATEWAY_COLOR = PALETTE.system.hub;
/** Radio links: Wi-Fi cyan, the 869 MHz E-Call link green (staff/alarm colour). */
export const WIFI_COLOR = PALETTE.radar;
export const ECALL_COLOR = PALETTE.staff;

function physical(color: string, roughness: number, metalness: number, clearcoat = 0) {
  return new MeshPhysicalMaterial({ color, roughness, metalness, clearcoat, clearcoatRoughness: 0.3 });
}

function glow(color: string, intensity: number): MeshStandardMaterial {
  return new MeshStandardMaterial({
    color: '#0d0c12',
    emissive: new Color(color),
    emissiveIntensity: intensity,
    roughness: 0.4,
    toneMapped: false,
  });
}

function build() {
  return {
    mask: {
      green: physical(MASK.green, 0.42, 0.05, 0.7),
      red: physical(MASK.red, 0.42, 0.05, 0.7),
      black: physical(MASK.black, 0.4, 0.05, 0.7),
    },
    gold: physical('#d6a64d', 0.3, 0.7, 0.3),
    copperTrace: new MeshStandardMaterial({
      color: '#c08a3e',
      emissive: new Color('#c08a3e'),
      emissiveIntensity: 0.25,
      roughness: 0.35,
      metalness: 0.9,
    }),
    hole: new MeshBasicMaterial({ color: '#050505' }),
    lid: physical('#c3c6cb', 0.34, 0.6, 0.3),
    substrate: physical('#2f4a3a', 0.5, 0.1, 0.4),
    epoxy: physical('#151518', 0.55, 0.05, 0.25),
    steel: physical('#c9ccd1', 0.32, 0.55, 0.2),
    darkPlastic: physical('#16171a', 0.6, 0),
    whitePlastic: physical('#ece7de', 0.45, 0, 0.3),
    /** The enclosures seen from inside when opened: frosted, see-through. */
    housing: new MeshPhysicalMaterial({
      color: '#efeae2',
      roughness: 0.55,
      transparent: true,
      opacity: 0.28,
      side: DoubleSide,
      depthWrite: false,
    }),
    lens: new MeshPhysicalMaterial({ color: '#f3f1ea', roughness: 0.5, transmission: 0, clearcoat: 0.4 }),
    glassLens: physical('#0b0d14', 0.05, 0.2, 1),
    ledDome: new MeshPhysicalMaterial({
      color: '#d9e4ff',
      roughness: 0.05,
      transparent: true,
      opacity: 0.55,
      clearcoat: 1,
    }),
    /** IR emitter die: 850 nm is invisible; drawn as a faint deep red so it reads as an emitter. */
    ledDie: glow('#ff3a2f', 0.9),
    die: physical('#3a4256', 0.2, 0.5, 0.8),
    core: glow('#5f73c9', 0.18),
    coreBusy: glow('#7f8fff', 0.4),
    process: glow(PROCESS_COLOR, 0.75),
    gateway: glow(GATEWAY_COLOR, 0.8),
    unmeasured: new MeshBasicMaterial({
      color: new Color(PROCESS_COLOR).multiplyScalar(0.9),
      transparent: true,
      opacity: 0.18,
      depthWrite: false,
    }),
    unmeasuredEdge: new LineBasicMaterial({ color: PROCESS_COLOR, transparent: true, opacity: 0.85 }),
    plannedEdge: new LineBasicMaterial({ color: PROCESS_COLOR, transparent: true, opacity: 0.3 }),
    cable: physical('#2a2b2f', 0.7, 0),
    ribbon: physical('#c9b48a', 0.5, 0.1),
    particle: new MeshBasicMaterial({ toneMapped: false }),
  };
}

export type SystemMaterials = ReturnType<typeof build>;

function dispose(m: SystemMaterials): void {
  const all: Material[] = [];
  for (const v of Object.values(m)) {
    if (v && typeof v === 'object' && 'dispose' in v) all.push(v);
    else if (v && typeof v === 'object') all.push(...(Object.values(v) as Material[]));
  }
  for (const x of all) x.dispose();
}

/** The page's materials for this canvas (disposed with it). */
export function useSystemMaterials(): SystemMaterials {
  const materials = useMemo(() => build(), []);
  useEffect(() => () => dispose(materials), [materials]);
  return materials;
}
