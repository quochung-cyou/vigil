import type { Ref } from 'react';
import { Link } from 'react-router';
import { headlineAt, mostUrgentAt } from '@/data/home/episodes';
import { useFeedStore } from '@/data/store/feedStore';
import { useEpisodes, usePlaybackTime } from '@/data/store/hooks';
import { formatRecordingClock, formatTimer } from '@/lib/format';
import { Badge } from '@/ui/Badge';
import { EVENT_KIND_LABEL, severityTone } from '@/dashboard/alarms/severity';
import { DEMO_SLUG } from '@/data/api/session';
import { FeedStatusPill } from './FeedStatusPill';
import { useTenantInView } from './tenantInView';
import { residentPath } from './paths';
import styles from './TopBar.module.css';

function WallClock() {
  const start = useFeedStore((s) => s.world?.meta.startClockS ?? null);
  const t = usePlaybackTime(1);
  if (start === null) return null;
  return (
    <span className={styles.clock} aria-label="Time in the recording">
      {formatRecordingClock(start, t)}
    </span>
  );
}

/** The recording's open alarm episode now, by the room node's record: its headline and for how long. */
function ActiveAlarm() {
  const episodes = useEpisodes();
  const t = usePlaybackTime(1);
  const episode = mostUrgentAt(episodes, t);
  const head = episode ? headlineAt(episode, t) : null;
  if (!episode || !head) return null;
  return (
    <Link to={residentPath(episode.residentId, { t: head.t })} className={styles.alarm}>
      <Badge tone={severityTone(head.severity)}>
        {EVENT_KIND_LABEL[head.kind]} · {formatTimer(t - head.t)}
      </Badge>
    </Link>
  );
}

export interface TopBarProps {
  title: string;
  floating: boolean;
  /** Show the episode's scenario, clock and active alarm (pages driven by the 10 Hz recording). */
  episode: boolean;
  /** The bar's element, for the shell to measure (its height grows when the scenario wraps). */
  barRef?: Ref<HTMLElement>;
}

export function TopBar({ title, floating, episode, barRef }: TopBarProps) {
  const scenario = useFeedStore((s) => s.world?.meta.title ?? null);
  // The replayed recording is the Demo's; a real organisation's pages read the live service.
  const demo = useTenantInView() === DEMO_SLUG;
  return (
    <header ref={barRef} className={`${styles.bar} ${floating ? styles.floating : ''}`}>
      <div className={styles.titles}>
        <h1 className={styles.title}>{title}</h1>
        {episode && scenario ? <p className={styles.scenario}>{scenario}</p> : null}
      </div>
      <div className={styles.right}>
        {episode ? <ActiveAlarm /> : null}
        {episode ? <WallClock /> : null}
        {demo ? <FeedStatusPill /> : null}
      </div>
    </header>
  );
}
