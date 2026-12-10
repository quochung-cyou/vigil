/**
 * Now: the resident's detected state and how long it has lasted, what the
 * camera model sees beside the truth, and what the robot is doing.
 */
import { shallow } from 'zustand/shallow';
import { segmentAt } from '@/data/derive/stateSegments';
import { useDetectedSegments } from '@/data/store/derivedHooks';
import { useFocusResidentId, useFrameSelector, usePlaybackTime } from '@/data/store/hooks';
import { formatSpeed, formatTimer } from '@/lib/format';
import { STATE_TEXT } from '@/dashboard/state/stateText';
import { StateIcon } from '@/dashboard/state/StateIcon';
import { Badge } from '@/ui/Badge';
import { Panel } from '@/ui/Panel';
import { PerceptionNow } from './PerceptionNow';
import { ROBOT_MODE_LABEL, LIGHT_LABEL } from './robotText';
import styles from './apartment.module.css';

function ResidentNow({ residentId }: { residentId: string }) {
  const detected = useDetectedSegments(residentId);
  const t = usePlaybackTime(1);
  // The product view shows only what the system detected, never the simulator's truth.
  const seg = segmentAt(detected, t);
  if (!seg) {
    return (
      <div className={styles.now}>
        <div className={styles.nowText}>
          <Badge tone="neutral">Nothing detected yet</Badge>
          <span className={styles.nowTimer}>—</span>
        </div>
      </div>
    );
  }
  const text = STATE_TEXT[seg.state];
  return (
    <div className={styles.now}>
      <span className={styles.nowIcon} data-tone={text.tone}>
        <StateIcon state={seg.state} size={26} />
      </span>
      <div className={styles.nowText}>
        <Badge tone={text.tone}>{text.label}</Badge>
        <span className={styles.nowTimer}>{formatTimer(t - seg.start)}</span>
      </div>
    </div>
  );
}

function RobotNow() {
  const robot = useFrameSelector(
    (f) =>
      f
        ? {
            mode: f.robot.mode,
            light: f.robot.light,
            battery: Math.round(f.robot.batteryPct),
            shutter: f.robot.shutterOpen,
            speed: Math.round(f.robot.linearSpeedMS * 100) / 100,
          }
        : null,
    shallow,
  );
  if (!robot) return null;
  return (
    <dl className={styles.robot}>
      <div>
        <dt>Robot</dt>
        <dd>{ROBOT_MODE_LABEL[robot.mode]}</dd>
      </div>
      <div>
        <dt>Light</dt>
        <dd>
          <span className={styles.lightDot} data-light={robot.light} aria-hidden />
          {LIGHT_LABEL[robot.light]}
        </dd>
      </div>
      <div>
        <dt>Speed</dt>
        <dd className="tabular">{formatSpeed(robot.speed)} m/s</dd>
      </div>
      <div>
        <dt>Camera</dt>
        <dd>{robot.shutter ? 'Shutter open' : 'Shutter closed'}</dd>
      </div>
      <div>
        <dt>Battery</dt>
        <dd className="tabular">{robot.battery}%</dd>
      </div>
    </dl>
  );
}

export function LiveStatePanel() {
  const residentId = useFocusResidentId();
  return (
    <Panel title="Now">
      {residentId ? <ResidentNow residentId={residentId} /> : null}
      <PerceptionNow />
      <RobotNow />
    </Panel>
  );
}
