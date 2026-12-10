import type { PersonState, ResidentInfo } from '@/data/contract';
import { segmentAt } from '@/data/derive/stateSegments';
import { useDetectedSegments } from '@/data/store/derivedHooks';
import { usePlaybackTime } from '@/data/store/hooks';
import { formatTimer } from '@/lib/format';
import { Badge } from '@/ui/Badge';
import { Icon } from '@/ui/icons/Icon';
import { StateIcon } from '@/dashboard/state/StateIcon';
import { stateLabel, stateTone } from '@/dashboard/state/stateText';
import styles from './ResidentHeader.module.css';

export interface ResidentChipProps {
  name: string;
  roomName: string;
  /** The care plan's fall-risk level ("High"). */
  fallRisk: string;
  usesWalkingAid: boolean;
  /** What the room node reports now, and for how long (s). */
  now: { state: PersonState; forS: number } | null;
}

/** Who this is, where, and what they are doing right now, as one glass chip. */
export function ResidentChip({ name, roomName, fallRisk, usesWalkingAid, now }: ResidentChipProps) {
  return (
    <div className={styles.header}>
      <span className={styles.avatar} aria-hidden>
        <Icon name="resident" size={20} />
      </span>
      <div className={styles.who}>
        <span className={styles.name}>{name}</span>
        <span className={styles.facts}>
          <span>{roomName}</span>
          <span
            className={styles.fact}
            title="Fall risk as entered on the resident's record (the Demo's are design values)"
          >
            {fallRisk} fall risk
          </span>
          {usesWalkingAid ? <span className={styles.fact}>Walking aid</span> : null}
        </span>
        {now ? (
          <span className={styles.state}>
            <StateIcon state={now.state} size={16} />
            <Badge tone={stateTone(now.state)} size="sm">
              {stateLabel(now.state)} · {formatTimer(now.forS)}
            </Badge>
          </span>
        ) : null}
      </div>
    </div>
  );
}

export interface ResidentHeaderProps {
  resident: ResidentInfo;
  roomName: string;
}

/** The chip for a resident of the loaded recording, at the playback time. */
export function ResidentHeader({ resident, roomName }: ResidentHeaderProps) {
  const segments = useDetectedSegments(resident.id);
  const t = usePlaybackTime(1);
  const now = segmentAt(segments, t);
  return (
    <ResidentChip
      name={resident.displayName}
      roomName={roomName}
      fallRisk={resident.fallRisk}
      usesWalkingAid={resident.usesWalkingAid}
      now={now ? { state: now.state, forS: t - now.start } : null}
    />
  );
}
