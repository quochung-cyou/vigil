/**
 * The shared material library. One instance per canvas (see
 * MaterialsProvider); components never create their own standard materials,
 * so the GPU compiles each shader variant once and colours stay consistent.
 */
import { Color, DoubleSide, MeshPhysicalMaterial, MeshStandardMaterial, SRGBColorSpace } from 'three';
import { DOOR_LEAF_MATERIAL } from '@/data/contract';
import { GLOW, PALETTE } from './palette';

function standard(color: string, roughness: number, metalness = 0): MeshStandardMaterial {
  return new MeshStandardMaterial({ color, roughness, metalness });
}

function glowing(color: string, intensity: number): MeshStandardMaterial {
  return new MeshStandardMaterial({
    color: '#000000',
    emissive: new Color(color),
    emissiveIntensity: intensity,
    toneMapped: false,
  });
}

export function createMaterials() {
  return {
    wall: standard(PALETTE.wall, 0.92),
    wallCap: standard(PALETTE.wallCap, 0.8),
    slab: standard(PALETTE.slab, 0.95),
    slabEdge: standard(PALETTE.slabEdge, 0.9),
    corridor: standard(PALETTE.corridor, 0.8),
    oak: standard(PALETTE.oak, 0.62),
    oakDark: standard(PALETTE.oakDark, 0.6),
    offWhite: standard(PALETTE.offWhite, 0.7),
    linen: standard(PALETTE.linen, 0.95),
    blanket: standard(PALETTE.blanket, 0.96),
    fabric: standard(PALETTE.fabric, 0.97),
    fabricDark: standard(PALETTE.fabricDark, 0.95),
    metal: standard(PALETTE.metal, 0.35, 0.8),
    darkMetal: standard(PALETTE.darkMetal, 0.45, 0.6),
    chrome: standard(PALETTE.chrome, 0.15, 1),
    rubber: standard(PALETTE.rubber, 0.85),
    ceramic: new MeshPhysicalMaterial({
      color: PALETTE.ceramic,
      roughness: 0.25,
      clearcoat: 0.6,
      clearcoatRoughness: 0.2,
    }),
    glass: new MeshPhysicalMaterial({
      color: PALETTE.glass,
      roughness: 0.05,
      transmission: 0,
      transparent: true,
      opacity: 0.32,
      // The night sky seen through the pane: a faint cool glow.
      emissive: new Color(PALETTE.moonlight),
      emissiveIntensity: 0.22,
      side: DoubleSide,
      depthWrite: false,
    }),
    /** A wall mirror reads as a pale, slightly reflective panel (there is no room to reflect). */
    mirror: new MeshPhysicalMaterial({
      color: '#aebac4',
      roughness: 0.18,
      metalness: 0.35,
      clearcoat: 1,
      clearcoatRoughness: 0.1,
    }),
    leaf: standard(PALETTE.leaf, 0.8),
    leafDark: standard(PALETTE.leafDark, 0.85),
    pot: standard(PALETTE.pot, 0.9),
    lampShade: new MeshStandardMaterial({
      color: PALETTE.lampShade,
      roughness: 0.9,
      emissive: new Color(PALETTE.lampGlow),
      emissiveIntensity: 0.05,
      side: DoubleSide,
    }),
    robotShell: new MeshPhysicalMaterial({
      color: PALETTE.robotShell,
      roughness: 0.55,
      clearcoat: 0.25,
      clearcoatRoughness: 0.6,
    }),
    robotBumper: standard(PALETTE.robotBumper, 0.9),
    robotFace: standard(PALETTE.robotFace, 0.6),
    robotEye: glowing(PALETTE.robotEye, GLOW.medium),
    dockLed: glowing(PALETTE.amber, GLOW.medium),
    robotNeck: standard(PALETTE.robotNeck, 0.42, 0.35),
    robotLens: new MeshPhysicalMaterial({
      color: PALETTE.robotLens,
      roughness: 0.08,
      metalness: 0.2,
      clearcoat: 1,
    }),
    robotSensor: standard(PALETTE.robotSensor, 0.5, 0.2),
    robotEstop: standard(PALETTE.robotEstop, 0.45),
    pedestal: standard(PALETTE.pedestal, 0.82, 0.05),
    pcb: standard(PALETTE.pcb, 0.7, 0.1),
    pcbTrace: standard(PALETTE.pcbTrace, 0.35, 0.85),
    chip: standard(PALETTE.chip, 0.45, 0.3),
    /** Every door leaf: the scene manifest's door material, its look as the manifest gives it. */
    doorWood: fromScene(DOOR_LEAF_MATERIAL.pbr),
  };
}

/**
 * A scene manifest material's look (assets/scene/manifest.json `pbr`, its
 * base colour sRGB-encoded), as the Rust wrote it for the website
 * (contract/generated/doorLeafMaterial.json).
 */
function fromScene(pbr: { baseColor: number[]; roughness: number; metallic: number }): MeshStandardMaterial {
  const [r = 0, g = 0, b = 0] = pbr.baseColor;
  return new MeshStandardMaterial({
    color: new Color().setRGB(r, g, b, SRGBColorSpace),
    roughness: pbr.roughness,
    metalness: pbr.metallic,
  });
}

export type MaterialLibrary = ReturnType<typeof createMaterials>;

export function disposeMaterials(library: MaterialLibrary): void {
  for (const material of Object.values(library)) material.dispose();
}
