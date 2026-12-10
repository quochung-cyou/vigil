import { useMemo, useState } from 'react';
import { FeedGate } from '@/app/FeedGate';
import { useReadyWorld } from '@/app/useReadyWorld';
import type { HardwareExport, LightMode } from '@/data/contract';
import { deviceById } from '@/data/hardware/assembly';
import { useHardware, useHardwareInside } from '@/data/hardware/hardwareStore';
import { isRobotSensor } from '@/data/store/selectors';
import { BomList } from '@/dashboard/hardware/BomList';
import { DesignInventory } from '@/dashboard/hardware/DesignInventory';
import { PowerPanel } from '@/dashboard/hardware/PowerPanel';
import { RobotReadout } from '@/dashboard/hardware/RobotReadout';
import { SafetyChecks } from '@/dashboard/hardware/SafetyChecks';
import { WiringDiagram } from '@/dashboard/hardware/WiringDiagram';
import { HardwareControls } from './hardware/HardwareControls';
import { HardwareScene } from './hardware/HardwareScene';
import { InsidePanel, type DeviceId, type InsideView } from './hardware/InsidePanel';
import { StageLayout } from './StageLayout';

function Hardware({ hardware }: { hardware: HardwareExport }) {
  const world = useReadyWorld();
  const spec = world.robot;
  const geometry = hardware.geometry;
  const [exploded, setExploded] = useState(true);
  const [light, setLight] = useState<LightMode>('AmberPath');
  const [neckM, setNeckM] = useState(Math.min(geometry.neckMaxM, 0.45));
  const [shutterOpen, setShutterOpen] = useState(false);
  const [ready, setReady] = useState(false);
  const sensors = useMemo(() => world.sensors.filter(isRobotSensor), [world.sensors]);
  const { inside, error: insideError } = useHardwareInside();
  const [deviceId, setDeviceId] = useState<DeviceId>('robot');
  const [view, setView] = useState<InsideView>({
    parts: true,
    wiring: true,
    flow: true,
    fields: false,
    cutaway: true,
  });
  const [hover, setHover] = useState<string | null>(null);
  const [hoverCable, setHoverCable] = useState<string | null>(null);
  const device = inside ? deviceById(inside.assembly, deviceId) : null;
  // The assembly check's findings stay in the design record; the page outlines no part as a clash.
  const noClash = useMemo(() => new Set<string>(), []);
  const scene = inside?.scenes[deviceId] ?? null;
  const cad = inside?.cad.devices[deviceId] ?? null;

  return (
    <StageLayout
      playback={false}
      ready={ready}
      scene={
        <HardwareScene
          spec={spec}
          geometry={geometry}
          sensors={sensors}
          exploded={exploded}
          light={light}
          neckM={neckM}
          shutterOpen={shutterOpen}
          onReady={() => setReady(true)}
          inside={
            device && scene && cad
              ? {
                  device,
                  scene,
                  cad,
                  view,
                  highlight: hover,
                  clashParts: noClash,
                  onHover: setHover,
                  highlightCable: hoverCable,
                  onHoverCable: setHoverCable,
                }
              : null
          }
        />
      }
      topRight={
        <HardwareControls
          exploded={exploded}
          onExploded={setExploded}
          light={light}
          onLight={setLight}
          neckM={neckM}
          neckMaxM={geometry.neckMaxM}
          onNeck={setNeckM}
          shutterOpen={shutterOpen}
          onShutter={setShutterOpen}
        />
      }
      left={
        <>
          {insideError ? (
            <p role="alert">{`The hardware CAD could not be loaded: ${insideError.message}`}</p>
          ) : null}
          {device && cad && inside ? (
            <InsidePanel
              device={device}
              cad={cad}
              deviceId={deviceId}
              onDevice={(d) => {
                setDeviceId(d);
                setHover(null);
                setHoverCable(null);
              }}
              view={view}
              onView={setView}
              printNotes={inside.cad.printNotes.filter((f) => f.device === deviceId)}
              hovered={device.parts.find((p) => p.id === hover) ?? null}
              hoveredCable={device.cables.find((c) => c.id === hoverCable) ?? null}
            />
          ) : null}
          <RobotReadout hardware={hardware} />
          <SafetyChecks hardware={hardware} />
          <PowerPanel hardware={hardware} />
        </>
      }
      right={
        <>
          <BomList hardware={hardware} />
          <WiringDiagram wiring={hardware.wiring} />
          <DesignInventory hardware={hardware} />
        </>
      }
    />
  );
}

function HardwareGate() {
  const { status, error, hardware } = useHardware();
  if (status === 'error') {
    return (
      <p role="alert">{`The hardware export could not be loaded: ${error?.message ?? 'unknown error'}`}</p>
    );
  }
  return hardware ? <Hardware hardware={hardware} /> : null;
}

/** The robot in 3D, with its design, safety checks, power, BOM, wiring and build state, from vigil-hw. */
export function HardwarePage() {
  return (
    <FeedGate>
      <HardwareGate />
    </FeedGate>
  );
}
