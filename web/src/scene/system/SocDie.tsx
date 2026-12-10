/**
 * The software on a SoC: its CPU cores as tiles on the die (a logical
 * floorplan [D]) and each process as a block on the cores it is pinned to.
 * Its look says its state (componentState): a process that ran on QNX is a
 * solid glowing block, its footprint by memory and its height by CPU share
 * (QNX in QEMU); one built but run on Linux only is a bright outline; one
 * still planned is a faint outline. The device spec's components that no
 * process carries float as outlines above the die, in the same three looks.
 */
import { useEffect, useMemo } from 'react';
import { BoxGeometry, EdgesGeometry, type Group } from 'three';
import type { ComponentState } from '@/data/system/componentState';
import { coreTiles, socLayout, type ProcessBlock } from '@/data/system/socLayout';
import type { ComputeId, SocProcess, Unhosted } from '@/data/system/systemModel';
import { UNIT_BOX } from '@/scene/materials/geometries';
import { plannedKey, processKey } from './anchors';
import { useSystemView } from './systemViewStore';
import type { SystemMaterials } from './useSystemMaterials';

/** Height of an outline block and how high the row of uncarried components floats, metres [D]. */
const GHOST_H = 0.0012;
const UNHOSTED_LIFT = 0.006;

const EDGES = new EdgesGeometry(new BoxGeometry(1, 1, 1));

export interface SocDieProps {
  computer: ComputeId;
  /** Die size, metres. */
  width: number;
  depth: number;
  cores: number;
  processes: readonly SocProcess[];
  /** Device-spec components no process carries (outlines above the die). */
  unhosted: readonly Unhosted[];
  maxMemoryK: number;
  materials: SystemMaterials;
  /** Exposes each block's group so labels and flows can find it. */
  register: (key: string, group: Group | null) => void;
}

/** An outline block: bright for built (Linux only), faint for planned. */
function Outline({ side, state, materials }: { side: number; state: ComponentState; materials: SystemMaterials }) {
  return (
    <>
      <mesh
        geometry={UNIT_BOX}
        material={materials.unmeasured}
        position={[0, 0, GHOST_H / 2]}
        scale={[side, side, GHOST_H]}
        visible={state === 'linux'}
      />
      <lineSegments
        geometry={EDGES}
        material={state === 'linux' ? materials.unmeasuredEdge : materials.plannedEdge}
        position={[0, 0, GHOST_H / 2]}
        scale={[side, side, GHOST_H]}
      />
    </>
  );
}

function Block({
  block,
  computer,
  materials,
  register,
}: {
  block: ProcessBlock;
  computer: ComputeId;
  materials: SystemMaterials;
  register: SocDieProps['register'];
}) {
  const key = processKey(computer, block.process.id);
  const setHovered = useSystemView((s) => s.setHovered);
  const hovered = useSystemView((s) => s.hovered === key);
  const onQnx = block.process.state === 'qnx';
  const base = block.process.id === 'gateway' ? materials.gateway : materials.process;
  const material = useMemo(() => (onQnx ? base.clone() : null), [base, onQnx]);
  useEffect(() => () => material?.dispose(), [material]);
  useEffect(() => {
    if (material) material.emissiveIntensity = base.emissiveIntensity * (hovered ? 1.8 : 1);
  }, [material, base, hovered]);
  const s = block.side;
  return (
    <group
      ref={(g) => register(key, g)}
      position={[block.at[0], block.at[1], 0]}
      onPointerOver={(e) => {
        e.stopPropagation();
        setHovered(key);
      }}
      onPointerOut={() => setHovered(null)}
    >
      {material ? (
        <mesh geometry={UNIT_BOX} material={material} position={[0, 0, block.height / 2]} scale={[s, s, block.height]} />
      ) : (
        <Outline side={s} state={block.process.state} materials={materials} />
      )}
    </group>
  );
}

function UnhostedRow({
  items,
  width,
  depth,
  materials,
  computer,
  register,
}: {
  items: readonly Unhosted[];
  width: number;
  depth: number;
  materials: SystemMaterials;
  computer: ComputeId;
  register: SocDieProps['register'];
}) {
  const setHovered = useSystemView((s) => s.setHovered);
  if (items.length === 0) return null;
  const slot = width / items.length;
  const s = Math.min(slot * 0.7, depth * 0.16);
  return (
    <group position={[0, -depth / 2 - s, UNHOSTED_LIFT]}>
      {items.map((u, i) => (
        <group
          key={u.name}
          ref={(g) => register(plannedKey(computer, u.name), g)}
          position={[-width / 2 + slot * (i + 0.5), 0, 0]}
          onPointerOver={(e) => {
            e.stopPropagation();
            setHovered(plannedKey(computer, u.name));
          }}
          onPointerOut={() => setHovered(null)}
        >
          <Outline side={s} state={u.state} materials={materials} />
        </group>
      ))}
    </group>
  );
}

export function SocDie(props: SocDieProps) {
  const { width, depth, cores, processes, materials } = props;
  const tiles = useMemo(() => coreTiles(width, depth, cores), [width, depth, cores]);
  const layout = useMemo(
    () => socLayout(width, depth, cores, processes, props.maxMemoryK),
    [width, depth, cores, processes, props.maxMemoryK],
  );
  const busy = useMemo(
    () => new Set(processes.filter((p) => p.state === 'qnx').flatMap((p) => p.cpus ?? tiles.map((t) => t.index))),
    [processes, tiles],
  );
  return (
    <group>
      {tiles.map((t) => (
        <mesh
          key={t.index}
          geometry={UNIT_BOX}
          material={busy.has(t.index) ? materials.coreBusy : materials.core}
          position={[t.at[0], t.at[1], 0.00002]}
          scale={[t.size[0], t.size[1], 0.00004]}
        />
      ))}
      {layout.blocks.map((b) => (
        <Block
          key={b.process.id}
          block={b}
          computer={props.computer}
          materials={materials}
          register={props.register}
        />
      ))}
      <UnhostedRow
        items={props.unhosted}
        width={width}
        depth={depth}
        materials={materials}
        computer={props.computer}
        register={props.register}
      />
    </group>
  );
}
