/** The robot's map of the apartment in view, in 3D, beside the mapping and review steps. */
import type { ApartmentView, FurnitureKind } from '@/data/contract';
import { MappingReplayView } from '../mapping/MappingReplayView';
import type { Wizard } from '../useWizard';
import {
  coverageWords,
  SITE_MAP_FORMAT,
  useMappingRun,
  useRobotMap,
  type RunState,
} from './mapInView';
import styles from '../Wizard.module.css';

export function ApartmentMap({
  w,
  a,
  answers,
  roomNames,
  selected,
  onSelect,
  caption,
}: {
  w: Wizard;
  a: ApartmentView;
  answers?: ReadonlyMap<string, FurnitureKind | null>;
  roomNames?: ReadonlyMap<string, string>;
  selected?: string | null;
  onSelect?: (id: string) => void;
  caption: string;
}) {
  const { version, map, error } = useRobotMap(w, a);
  const run = useMappingRun(w, version, map);
  const coverage = map && version ? coverageWords(version.sensors) : '';
  return (
    <figure className={styles.visual}>
      <div className={styles.stage}>
        {map ? (
          <MappingReplayView
            map={map}
            // The robot's run reaches the cloud after its map; until then, the map alone.
            run={run.status === 'ready' ? run.run : null}
            answers={answers}
            roomNames={roomNames}
            selected={selected}
            onSelect={onSelect}
            sensors={version?.sensors}
            label={`${a.label} as its robot mapped it: rooms, walls, doors, furniture and care zones`}
          />
        ) : (
          <p className={styles.stageEmpty}>
            {error
              ? `The map could not be read: ${error.message}`
              : version && version.format !== SITE_MAP_FORMAT
                ? `${a.label} has an imported floor plan, not a robot map.`
                : version
                  ? 'Opening the map…'
                  : `${a.label} has no map yet. Its robot builds one on its first run.`}
          </p>
        )}
      </div>
      <figcaption className={styles.caption}>
        {map ? `${runWords(run)} ` : ''}
        {coverage ? `${coverage} ` : ''}
        {caption}
      </figcaption>
    </figure>
  );
}

function runWords(run: RunState): string {
  switch (run.status) {
    case 'ready':
      return 'The robot’s own run: its path, its laser and camera points, and each object turning into its model.';
    case 'none':
      return 'The robot’s map; its 3D scan has not reached Vigil Cloud yet.';
    case 'loading':
      return 'Fetching the robot’s 3D scan…';
    case 'error':
      return `The robot’s 3D scan could not be used (${run.error}).`;
  }
}
