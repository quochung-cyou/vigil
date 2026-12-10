import type { ResidentInfo } from '@/data/contract';
import { Badge } from '@/ui/Badge';
import { Icon } from '@/ui/icons/Icon';
import type { FamilyPeriod } from './useFamilySummary';
import styles from './FamilyGreeting.module.css';

export interface FamilyGreetingProps {
  resident: ResidentInfo;
  period: FamilyPeriod;
}

/** Name, the period covered, and how it is going: the first thing a relative wants to know. */
export function FamilyGreeting({ resident, period }: FamilyGreetingProps) {
  return (
    <div className={styles.greeting}>
      <span className={styles.heart} aria-hidden>
        <Icon name="heart" size={18} />
      </span>
      <div className={styles.text}>
        <span className={styles.name}>{resident.displayName}</span>
        <span className={styles.period}>{period.label}</span>
      </div>
      {period.summary.endedInBed ? <Badge tone="good">In bed, resting</Badge> : null}
    </div>
  );
}
