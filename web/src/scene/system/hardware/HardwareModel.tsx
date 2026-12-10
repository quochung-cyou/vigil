/**
 * The one hardware loader of the System page: it draws each part of a device
 * (data/system/systemHardware) as its node of the hardware CAD, the device
 * GLBs the Hardware page draws (geometry and materials shared, nothing drawn
 * from the page's own numbers).
 *
 * A top-level part renders a clone of its CAD node, features included. A
 * feature part (a chip, connector or header) has no body of its own: it is a
 * frame on its parent's top face for anchors, labels and the software on a
 * SoC's die, and the pointer over its node in the clone resolves to it. A
 * top-level part the stage opens hides (a housing while its device is open,
 * the device's other parts while one board is framed); a SoC's lid hides
 * while the chip is open, so the die the CAD draws under it shows.
 *
 * Parts are drawn in the world-style frame (x, y, z up) of their parent;
 * the caller puts the tree inside a group that maps it onto three.js.
 */
import type { ThreeEvent } from '@react-three/fiber';
import { useEffect, useMemo, useRef, type ReactNode } from 'react';
import { Euler, Mesh, Matrix4, Quaternion, Vector3, type Object3D } from 'three';
import { allParts, cadNode, meshesIn, type Part } from '@/data/system/systemHardware';
import { partLocalMatrix } from '@/data/system/systemPlacement';

export interface PartEvents {
  /** Hover/click target id for a part (null: not interactive). */
  idOf?: (part: Part) => string | null;
  /** Anchor key of a part: an object at its top-face centre is registered under it (cables, traces). */
  anchorOf?: (part: Part) => string;
  register?: (key: string, anchor: Object3D | null) => void;
  onHover?: (id: string | null) => void;
  onSelect?: (id: string) => void;
}

export interface HardwareModelProps extends PartEvents {
  parts: readonly Part[];
  /** Per CAD device id, its parsed GLB (hardwareStore's inside). */
  scenes: Readonly<Record<string, Object3D>>;
  /** Extra content inside a part's frame: on a SoC's die, else on its top face. */
  inside?: (part: Part) => ReactNode;
  /** Per-part override: how far a housing or a SoC's lid is open, 0 … 1 (open hides it). */
  opened?: (part: Part) => number;
}

/**
 * Shown or hidden. A hidden mesh leaves layer 0, which the cameras, the shadow cameras and the
 * pointer's raycaster all test, so a lifted lid neither draws nor catches the die's hovers.
 */
function show(meshes: readonly Mesh[], shown: boolean) {
  for (const m of meshes) {
    m.visible = shown;
    if (shown) m.layers.enable(0);
    else m.layers.disable(0);
  }
}

function allMeshes(o: Object3D): Mesh[] {
  const out: Mesh[] = [];
  o.traverse((x) => {
    if (x instanceof Mesh) out.push(x as Mesh);
  });
  return out;
}

/** A top-level part's CAD node at its envelope centre, its features' pointers resolved to their parts. */
function CadBody({ part, props, open }: { part: Part; props: HardwareModelProps; open: number }) {
  const scene = props.scenes[part.cad.device];
  const clone = useMemo(() => {
    if (!scene) throw new Error(`the hardware CAD has no GLB for ${part.cad.device}`);
    const copy = cadNode(scene, part.cad.node).clone(true);
    copy.traverse((o) => {
      if (o instanceof Mesh) {
        o.castShadow = true;
        o.receiveShadow = true;
      }
    });
    return copy;
  }, [scene, part.cad.device, part.cad.node]);
  const features = useMemo(() => new Map(allParts(part.children ?? []).map((c) => [c.cad.node, c])), [part]);
  const lids = useMemo(
    () =>
      [...features.values()]
        .filter((c) => c.kind === 'soc')
        .map((c) => ({ part: c, meshes: meshesIn(cadNode(clone, c.cad.node), 'lid') })),
    [features, clone],
  );
  const everything = useMemo(() => allMeshes(clone), [clone]);
  const lidOpen = lids.map((l) => (props.opened?.(l.part) ?? 0) > 0);
  // A top-level part the stage opens is lifted away: a housing while its device is open, the
  // device's other parts (the Pi's cooler over its SoC) while one of its boards is framed.
  const lifted = open > 0;
  useEffect(() => {
    show(everything, !lifted);
    lids.forEach((l, i) => {
      if (!lifted) show(l.meshes, !lidOpen[i]);
    });
  });
  const resolve = (o: Object3D | null): Part => {
    for (let x = o; x && x !== clone; x = x.parent) {
      const hit = features.get(String(x.userData.name ?? ''));
      if (hit) return hit;
    }
    return part;
  };
  const hovered = useRef<string | null>(null);
  const hover = (e: ThreeEvent<PointerEvent>) => {
    e.stopPropagation();
    const id = props.idOf?.(resolve(e.object)) ?? null;
    if (id === hovered.current) return;
    hovered.current = id;
    props.onHover?.(id);
  };
  return (
    <group
      position={[0, 0, part.size[2] / 2]}
      onPointerOver={props.onHover ? hover : undefined}
      onPointerMove={props.onHover ? hover : undefined}
      onPointerOut={
        props.onHover
          ? () => {
              hovered.current = null;
              props.onHover?.(null);
            }
          : undefined
      }
      onClick={(e) => {
        e.stopPropagation();
        const id = props.idOf?.(resolve(e.object));
        if (id) props.onSelect?.(id);
      }}
    >
      <primitive object={clone} />
    </group>
  );
}

const scratch = { m: new Matrix4(), p: new Vector3(), q: new Quaternion(), s: new Vector3() };

/** Position and rotation of a part in its parent (from its bottom-face centre and rpy). */
function usePlacement(part: Part): { position: [number, number, number]; rotation: Euler } {
  return useMemo(() => {
    partLocalMatrix(part, scratch.m).decompose(scratch.p, scratch.q, scratch.s);
    return {
      position: [scratch.p.x, scratch.p.y, scratch.p.z] as [number, number, number],
      rotation: new Euler().setFromQuaternion(scratch.q),
    };
  }, [part]);
}

function PartNode({ part, props, top }: { part: Part; props: HardwareModelProps; top: boolean }) {
  const { position, rotation } = usePlacement(part);
  const open = props.opened?.(part) ?? 0;
  const inside = props.inside?.(part);
  return (
    <group position={position} rotation={rotation}>
      {top ? <CadBody part={part} props={props} open={open} /> : null}
      {inside ? (
        part.die ? (
          // The software on the die shows while the lid is off.
          <group position={[part.die.centre[0], part.die.centre[1], part.die.topM]} visible={open > 0}>
            {inside}
          </group>
        ) : (
          <group position={[0, 0, part.size[2]]}>{inside}</group>
        )
      ) : null}
      {props.anchorOf && props.register ? (
        <group
          position={[0, 0, part.size[2]]}
          ref={(g) => {
            const key = props.anchorOf?.(part);
            if (key) props.register?.(key, g);
          }}
        />
      ) : null}
      {part.children ? (
        <group position={[0, 0, part.size[2]]}>
          {part.children.map((c) => (
            <PartNode key={c.id} part={c} props={props} top={false} />
          ))}
        </group>
      ) : null}
    </group>
  );
}

export function HardwareModel(props: HardwareModelProps) {
  return (
    <>
      {props.parts.map((p) => (
        <PartNode key={p.id} part={p} props={props} top />
      ))}
    </>
  );
}
