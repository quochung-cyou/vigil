import {
  CAMERA_PRESETS,
  SCENE_LAYERS,
  useViewStore,
  type CameraPreset,
  type SceneLayer,
} from '@/data/store/viewStore';
import { BodyStyleControl } from '@/scene/people/points/BodyStyleControl';
import { useSensorClouds } from '@/scene/sensors/clouds/useSensorClouds';
import type { IconName } from '@/ui/icons/glyphs';
import { IconButton } from '@/ui/IconButton';
import { SegmentedControl } from '@/ui/SegmentedControl';
import styles from './apartment.module.css';

const PRESET_LABEL: Record<CameraPreset, string> = {
  overview: 'Overview',
  bedside: 'Bedside',
  'robot-follow': 'Robot',
  camera: 'Camera',
  sensor: 'Sensor',
};

const LAYER: Record<SceneLayer, { icon: IconName; label: string }> = {
  detections: { icon: 'twin', label: 'Object detections' },
  sensors: { icon: 'sensor', label: 'Sensors and LiDAR' },
  zones: { icon: 'layers', label: 'Alarm zones' },
  path: { icon: 'arrowRight', label: 'Robot path' },
  labels: { icon: 'info', label: 'State labels' },
  alarms: { icon: 'bell', label: 'Alarm pulses' },
  clouds: { icon: 'cloud', label: 'Measured point clouds' },
};

/** Camera presets and overlay layer toggles for the twin. */
export function ViewControls() {
  const preset = useViewStore((s) => s.preset);
  const layers = useViewStore((s) => s.layers);
  const setPreset = useViewStore((s) => s.setPreset);
  const toggleLayer = useViewStore((s) => s.toggleLayer);
  // The sensor view and the cloud layer exist only when this recording has measured clouds.
  const clouds = useSensorClouds();
  const ceiling = clouds.some((c) => c.sensor.kind === 'CeilingCamera');
  const presets = CAMERA_PRESETS.filter((p) => p !== 'sensor' || ceiling);
  const layerList = SCENE_LAYERS.filter((l) => l !== 'clouds' || clouds.length > 0);
  return (
    <div className={styles.controls}>
      <SegmentedControl<CameraPreset>
        label="Camera"
        value={preset}
        onChange={setPreset}
        options={presets.map((p) => ({ value: p, label: PRESET_LABEL[p] }))}
      />
      <div className={styles.layers} role="group" aria-label="Overlay layers">
        {layerList.map((layer) => (
          <IconButton
            key={layer}
            icon={LAYER[layer].icon}
            label={LAYER[layer].label}
            pressed={layers[layer]}
            size="sm"
            tooltipPlacement="bottom"
            onClick={() => toggleLayer(layer)}
          />
        ))}
      </div>
      <BodyStyleControl inline />
    </div>
  );
}
