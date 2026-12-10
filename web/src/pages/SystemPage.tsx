import { useEffect, useMemo } from 'react';
import { useSearchParams } from 'react-router';
import { FeedGate } from '@/app/FeedGate';
import { PageLoading } from '@/app/PageLoading';
import { useReadyWorld } from '@/app/useReadyWorld';
import type { DevicesEvidence } from '@/data/devices/devicesEvidence';
import { useDevicesEvidence } from '@/data/devices/devicesStore';
import { useHardwareInside, useRobotGeometry, type HardwareInside } from '@/data/hardware/hardwareStore';
import componentStatus from 'virtual:component-status';
import type { QnxEvidence } from '@/data/qnx/qnxEvidence';
import { useQnxEvidence } from '@/data/qnx/qnxStore';
import type { RobotGeometry } from '@/data/contract';
import { FOCUS, isFocusId } from '@/data/system/systemFocus';
import { systemHardware } from '@/data/system/systemHardware';
import { systemModel } from '@/data/system/systemModel';
import { staticInstalls } from '@/data/system/systemPlacement';
import { overallHeight, robotDimensions } from '@/scene/robot/robotDimensions';
import { SystemStage } from '@/scene/system/SystemStage';
import { useSystemView } from '@/scene/system/systemViewStore';
import { EmptyState } from '@/ui/EmptyState';
import { Panel } from '@/ui/Panel';
import { DevicesPanels } from './system/devices/DevicesPanels';
import { StageLayout } from './StageLayout';
import {
  CrossOsChecks,
  EventLanes,
  Inspector,
  PayloadLatency,
  StageTrail,
  SystemKey,
} from './system/SystemPanels';

/** The stage level from the URL (?focus=room-node/soc) and back into it; Escape steps up a level. */
function useFocusParam() {
  const [params, setParams] = useSearchParams();
  const focus = useSystemView((s) => s.focus);
  const setFocus = useSystemView((s) => s.setFocus);
  const wanted = params.get('focus');
  useEffect(() => {
    setFocus(isFocusId(wanted) ? wanted : 'apartment');
    // Only on arrival: afterwards the stage drives the URL.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => {
    const current = params.get('focus');
    if ((focus === 'apartment' && current === null) || current === focus) return;
    const next = new URLSearchParams(params);
    if (focus === 'apartment') next.delete('focus');
    else next.set('focus', focus);
    setParams(next, { replace: true });
  }, [focus, params, setParams]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      const parent = FOCUS[useSystemView.getState().focus].parent;
      if (parent) setFocus(parent);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [setFocus]);
}

function System({
  evidence,
  devices,
  geometry,
  inside,
}: {
  evidence: QnxEvidence;
  devices: DevicesEvidence;
  geometry: RobotGeometry;
  /** The hardware CAD: the assembly export and the device GLBs built from it (the Hardware page's). */
  inside: HardwareInside;
}) {
  const world = useReadyWorld();
  useFocusParam();
  const installs = useMemo(
    () => staticInstalls({ layout: world.layout, sensors: world.sensors }),
    [world.layout, world.sensors],
  );
  const hardware = useMemo(() => systemHardware(inside.assembly, inside.scenes), [inside]);
  // Each component's state from the README status table (read at build time) and the QNX evidence.
  const model = useMemo(
    () => systemModel(evidence, devices.supervisor, world.devices, componentStatus),
    [evidence, devices.supervisor, world.devices],
  );
  const robotBox = useMemo(() => {
    const dims = robotDimensions(geometry);
    return { radius: dims.baseRadius, height: overallHeight(dims, 0) };
  }, [geometry]);
  return (
    <StageLayout
      playback={false}
      scene={
        <SystemStage
          world={world}
          model={model}
          calls={evidence.calls.links}
          hardware={hardware}
          scenes={inside.scenes}
          installs={installs}
          robotBox={robotBox}
        />
      }
      topLeft={<StageTrail />}
      bottomLeft={<SystemKey evidence={evidence} statusChecked={componentStatus.checked} />}
      right={
        <>
          <Inspector evidence={evidence} model={model} hardware={hardware} />
          <CrossOsChecks evidence={evidence} />
          <Panel label="Care events on Linux and on QNX">
            <EventLanes evidence={evidence} />
          </Panel>
          <Panel label="Message passing: payload against round trip">
            <PayloadLatency evidence={evidence} />
          </Panel>
          {/* The devices built since the QNX run, from their own published results. */}
          <DevicesPanels />
        </>
      }
    />
  );
}

function SystemWithEvidence() {
  const qnx = useQnxEvidence();
  const devices = useDevicesEvidence();
  const geometry = useRobotGeometry();
  const cad = useHardwareInside();
  const failed = [qnx, devices].find((s) => s.status === 'error');
  if (failed) {
    return (
      <EmptyState title="The system's evidence could not be loaded" code={failed.error?.message ?? 'public/'}>
        Publish it with python3 tools/web_evidence/sync.py and tools/devices/sync_web.py.
      </EmptyState>
    );
  }
  if (cad.status === 'error') {
    return (
      <EmptyState title="The hardware CAD could not be loaded" code={cad.error?.message ?? 'public/hardware/cad/'}>
        Rebuild it with vigil_robot_files --web-out and tools/cad/build_cad.sh.
      </EmptyState>
    );
  }
  if (!qnx.evidence || !devices.evidence || !geometry || !cad.inside) {
    return <PageLoading label="Loading the QNX results, the devices and their CAD" />;
  }
  return <System evidence={qnx.evidence} devices={devices.evidence} geometry={geometry} inside={cad.inside} />;
}

/** The system as it runs: the devices in the apartment, the QNX processes on their chips, the recorded calls on their paths. */
export function SystemPage() {
  return (
    <FeedGate>
      <SystemWithEvidence />
    </FeedGate>
  );
}
