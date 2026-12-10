import { useFeedStore } from '@/data/store/feedStore';
import { useViewStore, type BodyStyle } from '@/data/store/viewStore';
import { RESIDENT_POINTS, SKELETON_COLOR } from '@/scene/people/points/pointsStyle';
import { useCloudStore } from '@/scene/sensors/clouds/cloudStore';
import { ROOM_TONE } from '@/scene/sensors/clouds/cloudStyle';
import { Tooltip } from '@/ui/Tooltip';
import styles from './apartment.module.css';

interface Key {
  label: string;
  swatch: 'cloud' | 'figure' | 'ring' | 'box' | 'line' | 'beam';
  color: string;
  hint: string;
}

/** The resident as drawn in each body style: what is on screen, and that it is simulated. */
function residentKey(style: BodyStyle): Key {
  return style === 'points'
    ? {
        label: 'Resident',
        swatch: 'cloud',
        color: RESIDENT_POINTS,
        hint: 'The simulated resident as points on the surface of the same body and pose as the 3D figure. Simulated, not a sensor measurement.',
      }
    : {
        label: 'Resident',
        swatch: 'figure',
        color: 'var(--accent-resident)',
        hint: 'The simulated resident as a rigged 3D figure, posed from the recording. The ceiling camera sees the person; this figure is the simulation, not an image from it.',
      };
}

const OTHER_KEYS: readonly Key[] = [
  {
    label: 'Staff',
    swatch: 'ring',
    color: 'var(--accent-staff)',
    hint: 'Care staff are drawn green with a floor ring.',
  },
  {
    label: 'Detected object',
    swatch: 'box',
    color: 'var(--accent-violet)',
    hint: 'Objects the perception model reports (bed, chairs, walking aid, wheelchair).',
  },
  {
    label: 'Robot path',
    swatch: 'line',
    color: 'var(--accent-amber)',
    hint: 'Remaining planned path of the robot (A* + smoothing, on board).',
  },
  {
    label: 'Sensors',
    swatch: 'beam',
    color: '#7fd8ff',
    hint: 'Ceiling camera field of view, 60 GHz radar beams and LiDAR returns.',
  },
];

const SKELETON_KEY: Key = {
  label: 'Skeleton',
  swatch: 'line',
  color: SKELETON_COLOR,
  hint: 'Joints and bones of the simulated body (the same 14 keypoints the camera model finds), drawn through furniture.',
};

/** Measured clouds: what a depth sensor saw, only the surfaces in its line of sight. */
function measuredKey(parts: readonly string[]): Key {
  return {
    label: 'Measured',
    swatch: 'cloud',
    color: ROOM_TONE,
    hint: `What ${parts.join(' and ')} measured in 3D: only the surfaces in the sensor's line of sight, so everything behind them is a hole. People it segmented are warm.`,
  };
}

/** What the colours in the twin mean (detail on hover), for the body style and clouds on screen. */
export function SceneLegend() {
  const bodyStyle = useViewStore((s) => s.bodyStyle);
  const skeleton = useViewStore((s) => s.skeleton);
  const cloudsOn = useViewStore((s) => s.layers.clouds);
  const recordingId = useFeedStore((s) => s.world?.meta.id ?? null);
  const parts = useCloudStore((s) =>
    s.recordingId === recordingId
      ? Object.values(s.clouds)
          .filter((c) => c.status === 'ready' && c.manifest)
          .map((c) => c.manifest?.sensorPart ?? c.sensorId)
          .join('\u0000')
      : '',
  );
  const keys: Key[] = [residentKey(bodyStyle), ...OTHER_KEYS];
  if (skeleton) keys.push(SKELETON_KEY);
  if (cloudsOn && parts) keys.push(measuredKey(parts.split('\u0000')));
  return (
    <ul className={styles.legend} aria-label="Legend">
      {keys.map((k) => (
        <li key={k.label}>
          <Tooltip content={k.hint} placement="top">
            <span className={styles.legendItem} tabIndex={0}>
              <span
                className={styles.swatch}
                data-kind={k.swatch}
                style={{ color: k.color }}
                aria-hidden
              />
              {k.label}
            </span>
          </Tooltip>
        </li>
      ))}
    </ul>
  );
}
