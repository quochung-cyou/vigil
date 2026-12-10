/**
 * The hardware drawn from its CAD: every part of the device is its node in
 * the device GLB (tools/cad, built from the vigil-hw assembly export),
 * placed where the export puts it and moved by the explode and the neck; the
 * harness routed through the chassis, data and power flowing along it at
 * speeds set by each bus's rated rate and each cable's current; and every
 * sensor's field of view.
 *
 * One group maps the device frame (z up) to the scene. The GLB's geometry and
 * materials are shared by every placement (materials as the CAD palette made
 * them); parts are re-placed only when the neck or the explode moves; cables
 * are fixed-capacity fat lines rewritten in place, and the flow particles are
 * two instanced meshes: nothing allocates or compiles while it runs, and
 * every toggle only flips visibility.
 */
import { useFrame } from '@react-three/fiber';
import {
  createContext,
  useContext,
  useEffect,
  useMemo,
  useRef,
  type ReactNode,
  type RefObject,
} from 'react';
import {
  AdditiveBlending,
  BoxGeometry,
  BufferGeometry,
  Color,
  ConeGeometry,
  DoubleSide,
  EdgesGeometry,
  Euler,
  Float32BufferAttribute,
  Group,
  InstancedMesh,
  LineBasicMaterial,
  Matrix4,
  Mesh,
  MeshBasicMaterial,
  MeshStandardMaterial,
  Quaternion,
  RingGeometry,
  SphereGeometry,
  TorusGeometry,
  Vector3,
  type LineSegments,
  type Material,
  type Object3D,
} from 'three';
import type { AsmCable, AsmField, AsmPart, DeviceAssembly, LightMode } from '@/data/contract';
import {
  bodyOrigin,
  cumulativeLengths,
  explodeOffset,
  flowFor,
  pointAt,
  powerFlowFor,
  writeRoute,
  type V3,
} from '@/data/hardware/assembly';
import type { CadDevice } from '@/data/hardware/cad';
import { StageLabel } from '@/scene/labels/LabelLayer';
import { HarnessGeometry, sectionHalf } from './harnessMesh';
import { ringLevels } from '@/scene/robot/lightRingMath';
import { cadMaterials, partCaption } from './cadScene';

export interface AssemblyShow {
  parts: boolean;
  wiring: boolean;
  flow: boolean;
  fields: boolean;
}

export interface AssemblyLayerProps {
  device: DeviceAssembly;
  /** The device's GLB (one node per part, named by part id). */
  scene: Object3D;
  /** The device's CAD manifest entry (supply, print checks, files). */
  cad: CadDevice;
  /** Read every frame. */
  neck: () => number;
  explode: () => number;
  headLift: () => number;
  show: AssemblyShow;
  highlight: string | null;
  clashParts: ReadonlySet<string>;
  onHover: (partId: string | null) => void;
  /** The cable under the pointer (its id), and the one to single out. */
  onHoverCable?: (cableId: string | null) => void;
  highlightCable?: string | null;
  /** The light ring's mode (the robot's LED ring part follows it). */
  light: LightMode;
  /** Part labels (the exploded view). */
  labels: boolean;
  /** Lift of the device frame above the floor (the room node hangs at ceiling height). */
  liftM?: number;
}

/** How many parts get a label in the exploded view, largest first [D: keeps the view readable]. */
const LABELLED_PARTS = 12;
const LED_EMISSIVE = 2.4; // emissive intensity of the light ring at full level [D: reads under bloom]

// ----- shared geometry and materials ----------------------------------------

function useShared() {
  return useMemo(() => {
    const box = new BoxGeometry(1, 1, 1);
    const edges = new EdgesGeometry(box);
    box.dispose();
    const particle = new SphereGeometry(1, 10, 8);
    const highlight = new LineBasicMaterial({ color: '#7fe3ff', toneMapped: false });
    const clash = new LineBasicMaterial({ color: '#ff4a4a', toneMapped: false });
    const unitBox = new BoxGeometry(1, 1, 1);
    // A clip's band round its bundle: a torus about z, tube 0.22 of its radius.
    const torus = new TorusGeometry(1, 0.22, 6, 20);
    return { edges, particle, highlight, clash, box: unitBox, torus };
  }, []);
}

interface CadPlacement {
  part: AsmPart;
  /** Placed from the export each time the neck or the explode moves (matrix set directly). */
  group: Group;
  ref: RefObject<Object3D | null>;
}

/** One placement group per part, holding a clone of its GLB node (geometry and materials shared). */
function cadPlacements(parts: readonly AsmPart[], scene: Object3D): CadPlacement[] {
  return parts.map((part) => {
    const node = scene.getObjectByName(part.id);
    if (!node) throw new Error(`the CAD has no node for part ${part.id}`);
    const group = new Group();
    group.name = `part:${part.id}`;
    group.matrixAutoUpdate = false;
    // The node keeps its own transforms (gltfpack's dequantisation); the group carries the placement.
    const copy = node.clone(true);
    copy.traverse((o) => {
      if (o instanceof Mesh) {
        o.castShadow = true;
        o.receiveShadow = true;
      }
    });
    group.add(copy);
    return { part, group, ref: { current: group } };
  });
}

function volume(p: AsmPart): number {
  return p.sizeM[0] * p.sizeM[1] * p.sizeM[2];
}

// ----- fields of view ---------------------------------------------------------

const FIELD_COLOUR: Record<string, string> = {
  lidar_plane: '#ff5a4d',
  depth_fov: '#3fd2ff',
  head_camera_fov: '#b48cff',
  camera_fov: '#b48cff',
  head_radar_beam: '#ffb547',
  radar_beam: '#ffb547',
};

function fieldColour(f: AsmField): string {
  if (f.id.startsWith('cliff')) return '#2fe0a0';
  if (f.id.startsWith('irled')) return '#ff6a8b';
  return FIELD_COLOUR[f.id] ?? '#9fb3c8';
}

/** Display length of a field: its range, capped so the view stays compact. */
function displayLength(f: AsmField, floorM: number): number {
  const cap = f.kind === 'Plane' ? 1.2 : 1.0;
  const down = f.axis[2] < -0.5 ? Math.max(0.05, floorM) : Infinity;
  return Math.min(f.rangeM, cap, down);
}

function fieldGeometry(f: AsmField, floorM: number): BufferGeometry {
  const L = displayLength(f, floorM);
  const axis = new Vector3(...f.axis).normalize();
  const origin = new Vector3(...f.originM);
  if (f.kind === 'Plane') {
    const g = new RingGeometry(0.035, L, 96, 1);
    g.translate(origin.x, origin.y, origin.z);
    return g;
  }
  if (f.kind === 'Cone') {
    const r = L * Math.tan(((f.hFovDeg / 2) * Math.PI) / 180);
    const g = new ConeGeometry(r, L, 40, 1, true);
    // Cone apex at +y/2; move the apex to the origin and point the base along the axis.
    g.translate(0, -L / 2, 0);
    const q = new Quaternion().setFromUnitVectors(new Vector3(0, -1, 0), axis);
    g.applyQuaternion(q);
    g.translate(origin.x, origin.y, origin.z);
    return g;
  }
  // Frustum: apex at the origin, a rectangle at distance L.
  const up0 = Math.abs(axis.z) > 0.9 ? new Vector3(1, 0, 0) : new Vector3(0, 0, 1);
  const right = new Vector3().crossVectors(axis, up0).normalize();
  const up = new Vector3().crossVectors(right, axis).normalize();
  const hx = L * Math.tan(((f.hFovDeg / 2) * Math.PI) / 180);
  const hy = L * Math.tan(((f.vFovDeg / 2) * Math.PI) / 180);
  const c = origin.clone().addScaledVector(axis, L);
  const corners = [
    c.clone().addScaledVector(right, hx).addScaledVector(up, hy),
    c.clone().addScaledVector(right, -hx).addScaledVector(up, hy),
    c.clone().addScaledVector(right, -hx).addScaledVector(up, -hy),
    c.clone().addScaledVector(right, hx).addScaledVector(up, -hy),
  ];
  const pos: number[] = [];
  for (let i = 0; i < 4; i++) {
    const a = corners[i] as Vector3;
    const b = corners[(i + 1) % 4] as Vector3;
    pos.push(origin.x, origin.y, origin.z, a.x, a.y, a.z, b.x, b.y, b.z);
  }
  const g = new BufferGeometry();
  g.setAttribute('position', new Float32BufferAttribute(pos, 3));
  g.computeVertexNormals();
  return g;
}

function Fields({ device, floorM }: { device: DeviceAssembly; floorM: number }) {
  const items = useMemo(
    () =>
      device.fields.map((f) => ({
        f,
        geometry: fieldGeometry(f, floorM),
        material: new MeshBasicMaterial({
          color: new Color(fieldColour(f)),
          transparent: true,
          opacity: f.kind === 'Plane' ? 0.12 : 0.16,
          side: DoubleSide,
          depthWrite: false,
          blending: AdditiveBlending,
          toneMapped: false,
        }),
      })),
    [device, floorM],
  );
  useEffect(
    () => () => {
      for (const it of items) {
        it.geometry.dispose();
        it.material.dispose();
      }
    },
    [items],
  );
  return (
    <>
      {items.map(({ f, geometry, material }) => (
        <BodyMount key={f.id} body={f.body}>
          <mesh geometry={geometry} material={material} renderOrder={4} />
        </BodyMount>
      ))}
    </>
  );
}

// ----- bodies -----------------------------------------------------------------

type Register = (body: string, g: Group, on: boolean) => void;

const BodyContext = createContext<Register | null>(null);

/** Mounts children in a body's group (the layer moves the group each frame). */
function BodyMount({ body, children }: { body: string; children: ReactNode }) {
  const register = useContext(BodyContext);
  const ref = useRef<Group>(null);
  useEffect(() => {
    const g = ref.current;
    if (!register || !g) return;
    register(body, g, true);
    return () => register(body, g, false);
  }, [body, register]);
  return <group ref={ref}>{children}</group>;
}

// ----- the layer ---------------------------------------------------------------

/**
 * Below this change (m, or explode fraction) the damped neck and explode count
 * as settled, so the parts and the harness are not rewritten every frame while
 * the easing creeps toward its target. NaN (forced re-placement) always differs.
 */
const SETTLE = 1e-5;
const differs = (a: number, b: number) => !(Math.abs(a - b) <= SETTLE);

/** A flow bead rides on its cable: at least a third larger than the cable's section [D: visible outside the tube]. */
function bead(c: AsmCable, size: number): number {
  return Math.max(size, sectionHalf(c)[0] * 1.35);
}

const plugTmp = { x: new Vector3(), y: new Vector3(), z: new Vector3(), up: new Vector3(0, 0, 1) };

/**
 * Place a cable end's plug: its back on the route's end point, its body
 * along the route's last direction toward the part, `sizeM` = [length along
 * the cable, width, height], width horizontal where it can be.
 */
function placePlug(
  mesh: InstancedMesh,
  slot: number,
  pts: Float32Array,
  n: number,
  atStart: boolean,
  sizeM: readonly [number, number, number],
  m: Matrix4,
): void {
  if (n < 2) return;
  const i0 = atStart ? 0 : n - 1;
  const i1 = atStart ? 1 : n - 2;
  const { x, y, z, up } = plugTmp;
  x.set(
    (pts[i0 * 3] ?? 0) - (pts[i1 * 3] ?? 0),
    (pts[i0 * 3 + 1] ?? 0) - (pts[i1 * 3 + 1] ?? 0),
    (pts[i0 * 3 + 2] ?? 0) - (pts[i1 * 3 + 2] ?? 0),
  ).normalize();
  y.crossVectors(Math.abs(x.z) > 0.9 ? z.set(1, 0, 0) : up, x).normalize();
  z.crossVectors(x, y);
  m.makeBasis(x.multiplyScalar(sizeM[0]), y.multiplyScalar(sizeM[1]), z.multiplyScalar(sizeM[2]));
  const h = sizeM[0] / 2 / Math.max(1e-9, x.length());
  m.setPosition(
    (pts[i0 * 3] ?? 0) + x.x * h,
    (pts[i0 * 3 + 1] ?? 0) + x.y * h,
    (pts[i0 * 3 + 2] ?? 0) + x.z * h,
  );
  mesh.setMatrixAt(slot, m);
}

export function AssemblyLayer({
  device,
  scene,
  cad,
  neck,
  explode,
  headLift,
  show,
  highlight,
  clashParts,
  onHover,
  onHoverCable,
  highlightCable = null,
  light,
  labels,
  liftM = 0,
}: AssemblyLayerProps) {
  const s = useShared();
  useEffect(
    () => () => {
      s.edges.dispose();
      s.particle.dispose();
      s.highlight.dispose();
      s.clash.dispose();
      s.box.dispose();
      s.torus.dispose();
    },
    [s],
  );

  const parts = device.parts;
  const partById = useMemo(() => new Map(device.parts.map((p) => [p.id, p])), [device]);

  // Body groups, moved from the neck extension whenever it changes.
  const bodyGroups = useRef(new Map<string, Set<Group>>());
  const last = useRef({ neck: Number.NaN, k: Number.NaN, lift: Number.NaN });
  const register = useMemo<Register>(
    () => (body, g, on) => {
      let set = bodyGroups.current.get(body);
      if (!set) {
        set = new Set();
        bodyGroups.current.set(body, set);
      }
      if (on) set.add(g);
      else set.delete(g);
      last.current.neck = Number.NaN; // place the new group on the next frame
    },
    [],
  );

  // Parts: the CAD node of each, in a placement group; clash outlines ride part groups.
  const placements = useMemo(() => cadPlacements(parts, scene), [parts, scene]);
  const labelled = useMemo(
    () =>
      [...placements]
        .sort((a, b) => volume(b.part) - volume(a.part))
        .slice(0, LABELLED_PARTS)
        .map((p, i) => ({ ...p, priority: LABELLED_PARTS - i })),
    [placements],
  );
  // The light ring's emission follows the robot's light mode (one behaviour: lightRingMath).
  const leds = useMemo(
    () =>
      cadMaterials(scene, ['led']).filter(
        (m): m is MeshStandardMaterial => m instanceof MeshStandardMaterial,
      ),
    [scene],
  );
  const partMatrix = useMemo(() => new Map(parts.map((p) => [p.id, new Matrix4()])), [parts]);
  const partGroups = useRef(new Map<string, Group>());
  const highlightBox = useRef<LineSegments>(null);

  // Cables: one swept mesh at their real sections, cached route buffers, plugs, clips, grommets.
  const cables = device.cables;
  const routes = useMemo(
    () =>
      cables.map((c) => ({
        c,
        pts: new Float32Array(c.route.length * 3),
        cum: new Float32Array(c.route.length),
        n: 0,
        len: 0,
      })),
    [cables],
  );
  const harness = useMemo(() => new HarnessGeometry(cables), [cables]);
  const harnessMaterial = useMemo(
    () => new MeshStandardMaterial({ vertexColors: true, roughness: 0.55, metalness: 0.05 }),
    [],
  );
  const plugs = useMemo(() => {
    const m = new InstancedMesh(
      s.box,
      new MeshStandardMaterial({ color: '#2a2f37', roughness: 0.6, metalness: 0.1 }),
      Math.max(1, cables.length * 2),
    );
    m.frustumCulled = false;
    const col = new Color();
    cables.forEach((c, i) => {
      for (const [k, e] of [c.from, c.to].entries()) {
        col.set(
          e.plug.kind.startsWith('coax') ? '#b8a46a' : e.plug.afterRouting ? '#33383f' : '#1d2026',
        );
        m.setColorAt(i * 2 + k, col);
      }
    });
    m.count = cables.length * 2;
    return m;
  }, [s, cables]);
  const clipMeshes = useMemo(() => {
    const ring = new InstancedMesh(
      s.torus,
      new MeshStandardMaterial({ color: '#e6e0cf', roughness: 0.7 }),
      Math.max(1, device.clips.length + device.grommets.length),
    );
    const feet = new InstancedMesh(
      s.box,
      new MeshStandardMaterial({ color: '#d9d3c2', roughness: 0.8 }),
      Math.max(1, device.clips.length),
    );
    const m = new Matrix4();
    const z = new Vector3(0, 0, 1);
    const q = new Quaternion();
    const p = new Vector3();
    const sc = new Vector3();
    const col = new Color();
    let n = 0;
    let f = 0;
    for (const c of device.clips) {
      const r = c.bundleDiameterM / 2 + 0.0012;
      q.setFromUnitVectors(z, new Vector3(c.axis[0], c.axis[1], c.axis[2]).normalize());
      m.compose(p.set(c.posM[0], c.posM[1], c.posM[2]), q, sc.set(r, r, r * 1.6));
      ring.setMatrixAt(n, m);
      ring.setColorAt(n++, col.set('#e6e0cf'));
      if (c.mountNormal) {
        const nn = new Vector3(c.mountNormal[0], c.mountNormal[1], c.mountNormal[2]);
        q.setFromUnitVectors(z, nn);
        p.set(c.posM[0], c.posM[1], c.posM[2]).addScaledVector(nn, -(r + 0.001));
        m.compose(p, q, sc.set(0.01, 0.01, 0.002)); // tie mount 10 × 10 × 2 mm [D]
        feet.setMatrixAt(f++, m);
      }
    }
    for (const g of device.grommets) {
      const r = g.holeDiameterM / 2;
      q.setFromUnitVectors(z, new Vector3(g.axis[0], g.axis[1], g.axis[2]));
      m.compose(p.set(g.posM[0], g.posM[1], g.posM[2]), q, sc.set(r, r, r * 1.2));
      ring.setMatrixAt(n, m);
      ring.setColorAt(n++, col.set('#16181b'));
    }
    ring.count = n;
    feet.count = f;
    ring.frustumCulled = false;
    feet.frustumCulled = false;
    return { ring, feet };
  }, [s, device]);
  useEffect(
    () => () => {
      harness.dispose();
      harnessMaterial.dispose();
      (plugs.material as Material).dispose();
      plugs.dispose();
      (clipMeshes.ring.material as Material).dispose();
      (clipMeshes.feet.material as Material).dispose();
      clipMeshes.ring.dispose();
      clipMeshes.feet.dispose();
    },
    [harness, harnessMaterial, plugs, clipMeshes],
  );

  // Flow particles: one instanced mesh for data, one for power.
  const flows = useMemo(() => {
    const data: { route: number; phase: number; speed: number; scale: number }[] = [];
    const power: { route: number; phase: number; speed: number; scale: number }[] = [];
    cables.forEach((c, i) => {
      if (c.kind === 'Power') {
        const f = powerFlowFor(c.currentA);
        const count = f.known ? 4 : 2;
        for (let j = 0; j < count; j++)
          power.push({ route: i, phase: j / count, speed: f.speed, scale: bead(c, f.size) });
      } else {
        const f = flowFor(c.rateBps);
        for (let j = 0; j < f.count; j++)
          data.push({
            route: i,
            phase: j / f.count,
            speed: f.speed,
            scale: bead(c, f.known ? 0.0032 : 0.0022),
          });
      }
    });
    return { data, power };
  }, [cables]);
  const dataMesh = useMemo(() => {
    const m = new InstancedMesh(
      s.particle,
      new MeshBasicMaterial({ toneMapped: false }),
      Math.max(1, flows.data.length),
    );
    m.frustumCulled = false;
    const col = new Color();
    flows.data.forEach((p, i) =>
      m.setColorAt(i, col.set(cables[p.route]?.colour ?? '#ffffff').multiplyScalar(1.6)),
    );
    m.count = flows.data.length;
    return m;
  }, [s, flows, cables]);
  const powerMesh = useMemo(() => {
    const m = new InstancedMesh(
      s.particle,
      new MeshBasicMaterial({ color: '#ffd27a', toneMapped: false }),
      Math.max(1, flows.power.length),
    );
    m.frustumCulled = false;
    m.count = flows.power.length;
    return m;
  }, [s, flows]);
  useEffect(
    () => () => {
      (dataMesh.material as Material).dispose();
      (powerMesh.material as Material).dispose();
      dataMesh.dispose();
      powerMesh.dispose();
    },
    [dataMesh, powerMesh],
  );

  const tmp = useMemo(
    () => ({
      m: new Matrix4(),
      v: new Vector3(),
      q: new Quaternion(),
      sc: new Vector3(),
      one: new Vector3(1, 1, 1),
      p: [0, 0, 0] as V3,
      zero: [0, 0, 0] as V3,
    }),
    [],
  );
  const rotations = useMemo(
    () =>
      new Map(
        device.parts.map((p) => [p.id, new Euler(p.rpyRad[0], p.rpyRad[1], p.rpyRad[2], 'ZYX')]),
      ),
    [device],
  );

  useFrame(({ clock }) => {
    const nk = neck();
    const k = explode();
    const lift = headLift();
    const moved =
      differs(nk, last.current.neck) ||
      differs(k, last.current.k) ||
      differs(lift, last.current.lift);
    if (moved) {
      last.current = { neck: nk, k, lift };
      for (const [body, groups] of bodyGroups.current) {
        const o = bodyOrigin(device, body, nk);
        for (const g of groups) g.position.set(o[0], o[1], o[2]);
      }
      for (const [id, g] of partGroups.current) {
        const p = partById.get(id);
        if (!p) continue;
        const off = explodeOffset(device, p, k, lift);
        g.position.set(p.posM[0] + off[0], p.posM[1] + off[1], p.posM[2] + off[2]);
      }
      for (const p of parts) {
        const m = partMatrix.get(p.id);
        const rot = rotations.get(p.id);
        if (!m || !rot) continue;
        const o = bodyOrigin(device, p.body, nk);
        const off = explodeOffset(device, p, k, lift);
        tmp.v.set(o[0] + p.posM[0] + off[0], o[1] + p.posM[1] + off[1], o[2] + p.posM[2] + off[2]);
        m.compose(tmp.v, tmp.q.setFromEuler(rot), tmp.one);
      }
      for (const pl of placements) {
        const pm = partMatrix.get(pl.part.id);
        if (!pm) continue;
        pl.group.matrix.copy(pm);
        pl.group.matrixWorldNeedsUpdate = true;
      }
      routes.forEach((r, i) => {
        const fp = partById.get(r.c.from.part);
        const tp = partById.get(r.c.to.part);
        const a = fp ? explodeOffset(device, fp, k, lift) : tmp.zero;
        const b = tp ? explodeOffset(device, tp, k, lift) : tmp.zero;
        r.n = writeRoute(device, r.c, nk, a, b, lift, r.pts);
        r.len = cumulativeLengths(r.pts, r.n, r.cum);
        harness.write(i, r.pts, r.n);
        placePlug(plugs, i * 2, r.pts, r.n, true, r.c.from.plug.sizeM, tmp.m);
        placePlug(plugs, i * 2 + 1, r.pts, r.n, false, r.c.to.plug.sizeM, tmp.m);
      });
      harness.commit();
      plugs.instanceMatrix.needsUpdate = true;
      const hb = highlightBox.current;
      if (hb) {
        const p = highlight ? partById.get(highlight) : undefined;
        hb.visible = !!p;
        if (p) {
          const o = bodyOrigin(device, p.body, nk);
          const off = explodeOffset(device, p, k, lift);
          hb.position.set(
            o[0] + p.posM[0] + off[0],
            o[1] + p.posM[1] + off[1],
            o[2] + p.posM[2] + off[2],
          );
          hb.rotation.set(p.rpyRad[0], p.rpyRad[1], p.rpyRad[2], 'ZYX');
          hb.scale.set(
            p.sizeM[0] * 1.08 + 0.004,
            p.sizeM[1] * 1.08 + 0.004,
            p.sizeM[2] * 1.08 + 0.004,
          );
        }
      }
    }
    const t = clock.elapsedTime;
    if (leds.length > 0) {
      const level = ringLevels(light, t).ring * LED_EMISSIVE;
      for (const m of leds) m.emissiveIntensity = level;
    }
    if (!show.flow) return;
    const place = (mesh: InstancedMesh, list: typeof flows.data) => {
      list.forEach((p, i) => {
        const r = routes[p.route];
        if (!r || r.n < 2 || r.len <= 0) return;
        const u = ((t * p.speed) / r.len + p.phase) % 1;
        pointAt(r.pts, r.cum, r.n, u * r.len, tmp.p);
        tmp.v.set(tmp.p[0], tmp.p[1], tmp.p[2]);
        tmp.sc.setScalar(p.scale);
        tmp.m.compose(tmp.v, tmp.q, tmp.sc);
        mesh.setMatrixAt(i, tmp.m);
      });
      mesh.instanceMatrix.needsUpdate = true;
    };
    place(dataMesh, flows.data);
    place(powerMesh, flows.power);
  });

  // Re-run the placement when the highlight or the parts change even if nothing else moved.
  useEffect(() => {
    last.current.neck = Number.NaN;
  }, [highlight, placements]);

  // A highlighted part (or cable) dims every cable not on it.
  useEffect(() => {
    harness.setDim((i) => {
      const c = cables[i];
      if (!c) return false;
      if (highlightCable) return c.id !== highlightCable;
      if (!highlight) return false;
      return c.from.part !== highlight && c.to.part !== highlight;
    });
  }, [harness, cables, highlight, highlightCable]);

  return (
    <BodyContext.Provider value={register}>
      <group rotation={[-Math.PI / 2, 0, 0]} position={[0, liftM, 0]}>
        <group visible={show.parts}>
          {placements.map((pl) => (
            <primitive
              key={pl.part.id}
              object={pl.group}
              onPointerOver={(e: { stopPropagation: () => void }) => {
                e.stopPropagation();
                onHover(pl.part.id);
              }}
              onPointerOut={() => onHover(null)}
            />
          ))}
          {labels
            ? labelled.map((pl) => (
                <StageLabel
                  key={pl.part.id}
                  follow={pl.ref}
                  title={pl.part.label.replace(/^[^:]+: /, '')}
                  caption={partCaption(pl.part, cad)}
                  priority={pl.priority}
                />
              ))
            : null}
          {parts
            .filter((p) => clashParts.has(p.id))
            .map((p) => (
              <BodyMount key={p.id} body={p.body}>
                <group
                  ref={(g) => {
                    if (g) partGroups.current.set(p.id, g);
                    else partGroups.current.delete(p.id);
                  }}
                  position={p.posM}
                  rotation={rotations.get(p.id)}
                >
                  <lineSegments
                    geometry={s.edges}
                    material={s.clash}
                    scale={[p.sizeM[0] * 1.04, p.sizeM[1] * 1.04, p.sizeM[2] * 1.04]}
                  />
                </group>
              </BodyMount>
            ))}
        </group>
        <lineSegments
          ref={highlightBox}
          geometry={s.edges}
          material={s.highlight}
          visible={false}
        />
        <group visible={show.wiring}>
          <mesh
            geometry={harness.geometry}
            material={harnessMaterial}
            frustumCulled={false}
            onPointerMove={(e: { stopPropagation: () => void; faceIndex?: number | null }) => {
              e.stopPropagation();
              const c =
                e.faceIndex === undefined || e.faceIndex === null
                  ? -1
                  : harness.cableAt(e.faceIndex);
              onHoverCable?.(cables[c]?.id ?? null);
            }}
            onPointerOut={() => onHoverCable?.(null)}
          />
          <primitive object={plugs} />
          <primitive object={clipMeshes.ring} />
          <primitive object={clipMeshes.feet} />
        </group>
        <group visible={show.flow}>
          <primitive object={dataMesh} />
          <primitive object={powerMesh} />
        </group>
        <group visible={show.fields}>
          <Fields device={device} floorM={liftM} />
        </group>
      </group>
    </BodyContext.Provider>
  );
}
