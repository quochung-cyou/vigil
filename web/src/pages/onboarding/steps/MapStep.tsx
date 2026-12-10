/**
 * Step 3, the robot maps each apartment: on its first run each robot drives
 * the apartment on its own and uploads what it built through the gateway.
 * This step follows each robot (its reported mode) until its map arrives;
 * the map is then checked in step 4.
 */
import type { ApartmentView, SiteMap } from '@/data/contract';
import { words } from '@/data/api/format';
import { FURNITURE_WORDS, needsConfirmation, ROOM_WORDS } from '@/scene/mapping/objectWords';
import { Icon } from '@/ui/icons/Icon';
import type { StepProps } from '../useWizard';
import { useMapInView, useRobotMap } from './mapInView';
import styles from '../Wizard.module.css';

type MapState = 'no-robot' | 'robot-offline' | 'mapping' | 'arrived' | 'checked';

function mapState(a: ApartmentView): MapState {
  if (a.map && !a.draftMap) return 'checked';
  if (a.draftMap) return 'arrived';
  const robot = a.devices.find((d) => d.kind === 'Robot' && d.state !== 'Retired');
  if (!robot) return 'no-robot';
  return robot.lastSeenAt ? 'mapping' : 'robot-offline';
}

const STATE_WORDS: Record<MapState, string> = {
  'no-robot': 'No robot paired yet (step 2)',
  'robot-offline': 'Robot paired, not heard from yet',
  mapping: 'The robot is mapping',
  arrived: 'Map arrived: ready to check',
  checked: 'Map checked',
};

export function MapStep({ w, next, go }: StepProps) {
  const inView = useMapInView(w);
  const robotMap = useRobotMap(w, inView.apartment);
  if (!w.site) return <p className={styles.note}>Create the home first (step 1).</p>;
  const arrived = w.apartments.filter((a) => mapState(a) === 'arrived').length;
  return (
    <div className={styles.task}>
      <p className={styles.stepEyebrow}>Step 3 of 7</p>
      <h2 className={styles.heading}>The robot maps each apartment</h2>
      <p className={styles.lead}>
        On its first run each robot drives around its apartment by itself, with its laser scanner
        and depth camera, and builds the apartment in 3D: walls, doors, the bed, chairs. Keep the
        doors inside the apartment open and every door out of it closed while it works: the front
        door, and any patio or garden door from a bedroom. An open door out lets it map past the
        building. Nothing to do here but watch.
      </p>
      <ul className={styles.checklist}>
        {w.apartments.map((a) => {
          const st = mapState(a);
          return (
            <li key={a.id} className={styles.checkItem}>
              <span>
                {st === 'checked' || st === 'arrived' ? (
                  <Icon name="check" size={18} className={styles.doneMark} />
                ) : st === 'mapping' ? (
                  <span className={styles.pulse} />
                ) : null}
              </span>
              <span className={styles.checkWhat}>
                <strong>{a.label}</strong>
                <span className={styles.checkWho}>
                  {STATE_WORDS[st]}
                  {st === 'mapping' && a.robot
                    ? ` · robot ${words(a.robot.mode).toLowerCase()}${a.robot.batteryPct !== null ? `, battery ${Math.round(a.robot.batteryPct)} %` : ''}`
                    : ''}
                </span>
              </span>
              {st === 'arrived' || st === 'checked' ? (
                <button
                  type="button"
                  className={`${styles.secondary} ${styles.small}`}
                  aria-pressed={inView.apartment?.id === a.id}
                  onClick={() => inView.choose(a.id)}
                >
                  {inView.apartment?.id === a.id ? 'In view' : 'Show its map'}
                </button>
              ) : null}
            </li>
          );
        })}
      </ul>
      {robotMap.map && inView.apartment ? (
        <Found label={inView.apartment.label} map={robotMap.map} />
      ) : null}
      <div className={styles.actions}>
        <button
          type="button"
          className={styles.primary}
          onClick={() => (arrived > 0 ? go('review') : next())}
          disabled={arrived === 0 && !w.steps[2]?.done}
        >
          Check the maps
          <Icon name="arrowRight" size={16} />
        </button>
      </div>
    </div>
  );
}

/** What the robot found in the apartment in view, in a few lines. */
function Found({ label, map }: { label: string; map: SiteMap }) {
  const q = map.quality;
  const unsure = map.furniture.filter((f) => needsConfirmation(f, null)).length;
  const named = map.rooms.filter((r) => r.kind).map((r) => (r.kind ? ROOM_WORDS[r.kind] : ''));
  const kinds = [...new Set(map.furniture.map((f) => FURNITURE_WORDS[f.item.kind].toLowerCase()))];
  return (
    <section className={styles.panel}>
      <h3 className={styles.panelTitle}>What the robot found in {label}</h3>
      <p className={styles.body}>
        {map.rooms.length} rooms
        {named.length ? ` (${named.join(', ').toLowerCase()})` : ''}, {map.doors.length} doors and{' '}
        {map.furniture.length} pieces of furniture: {kinds.join(', ')}.
      </p>
      <p className={styles.muted}>
        It drove {q.distanceM.toFixed(0)} m in {Math.round(q.durationS / 60)} min
        {q.backOnDock ? ' and is back on its dock' : ', and is not back on its dock'}.
        {unsure
          ? ` It is not sure about ${unsure} of the objects: you check those in the next step.`
          : ''}
      </p>
    </section>
  );
}
