/**
 * Onboarding a care home, as a wizard a manager can finish alone: the home
 * and its apartments, the devices paired from their stickers, the robot's
 * map of each apartment, checking that map, the residents and their care,
 * the staff, and going live. One task per screen; every answer is saved to
 * Vigil Cloud at once, and the progress is read back from what the cloud
 * records (progress.ts), so leaving and coming back opens the next step.
 *
 * Real organisations only: the Demo is a replayed night that was already
 * set up, so it has no onboarding (its rail does not show it).
 */
import { useSearchParams, Link } from 'react-router';
import { DEMO_SLUG } from '@/data/api/session';
import { PageLayout } from '@/pages/PageLayout';
import { Icon } from '@/ui/icons/Icon';
import { HomeMiniature } from './HomeMiniature';
import { firstOpenStep, isStepKey, STEPS, type StepKey } from './progress';
import { DevicesStep } from './steps/DevicesStep';
import { GoLiveStep } from './steps/GoLiveStep';
import { HomeStep } from './steps/HomeStep';
import { MapVisual } from './steps/MapVisual';
import { MapStep } from './steps/MapStep';
import { ResidentsStep } from './steps/ResidentsStep';
import { ReviewStep } from './steps/ReviewStep';
import { StaffStep } from './steps/StaffStep';
import { useWizard, type StepProps } from './useWizard';
import styles from './Wizard.module.css';

/** What the home beside each step shows, in a sentence. */
const CAPTIONS: Record<StepKey, string> = {
  home: 'Your home so far: one block per apartment, in the order you add them.',
  devices: 'Hover an apartment to see which of its devices are paired.',
  map: 'Each apartment lights up as it goes: dark while it is set up, amber while its map is checked, lit once live.',
  review: 'Apartments whose map is waiting for a check are amber.',
  residents: 'Apartments with a resident light up once they are live.',
  staff: 'Staff on the app get every call from these apartments.',
  live: 'Apartments light up warm once they are live.',
};

const SCREENS: Record<StepKey, (props: StepProps) => React.ReactNode> = {
  home: HomeStep,
  devices: DevicesStep,
  map: MapStep,
  review: ReviewStep,
  residents: ResidentsStep,
  staff: StaffStep,
  live: GoLiveStep,
};

export function OnboardingPage() {
  const [params, setParams] = useSearchParams();
  const w = useWizard(params.get('site'));
  const { org } = w;
  if (org.slug === DEMO_SLUG) return <DemoNote />;
  if (org.error && !org.tenant) return <SignInNote error={org.error.message} />;
  if (!org.tenant) return <PageLayout heading="Onboarding">{null}</PageLayout>;
  if (!w.clinical) {
    return (
      <PageLayout eyebrow={org.tenant.name} heading="Setting up is done by the manager">
        <p className={styles.note}>
          Your role in {org.tenant.name} is {org.tenant.role ?? 'not set'}. The organisation’s
          manager sets up homes, devices and staff; nurses add residents and their care. Ask them if
          something is missing.
        </p>
      </PageLayout>
    );
  }
  const asked = params.get('step');
  const current: StepKey = isStepKey(asked) ? asked : firstOpenStep(w.steps);
  const index = STEPS.findIndex((s) => s.key === current);
  const go = (key: StepKey, site?: string) => {
    const p = new URLSearchParams(params);
    p.set('step', key);
    const s = site ?? w.site?.id;
    if (s) p.set('site', s);
    // A pairing link's code is used once, by the devices step; it is not carried to other steps.
    if (key !== 'devices') ['serial', 'code', 'kind'].forEach((k) => p.delete(k));
    setParams(p);
    w.act.clear();
  };
  const step = STEPS[index] ?? STEPS[0];
  const Screen = SCREENS[current];
  const next = () => {
    const n = STEPS[index + 1];
    if (n) go(n.key);
  };
  return (
    <PageLayout
      eyebrow={org.tenant.name}
      heading={w.site ? `Setting up ${w.site.name}` : 'Set up your care home'}
      lead="Seven short steps, from the empty building to a home that calls your staff. Everything is saved as you go: you can stop at any time and carry on later."
      actions={
        w.sites.length > 1 ? (
          <label className={styles.field}>
            <span className={styles.hint}>Home</span>
            <select
              className={styles.input}
              value={w.site?.id ?? ''}
              onChange={(e) => setParams({ site: e.target.value })}
            >
              {w.sites.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name}
                </option>
              ))}
            </select>
          </label>
        ) : null
      }
    >
      <div className={styles.wizard}>
        <ol className={styles.progress} aria-label="Onboarding steps">
          {w.steps.map((s, i) => (
            <li key={s.key}>
              <button
                type="button"
                className={styles.progressStep}
                aria-current={s.key === current ? 'step' : undefined}
                data-done={s.done || undefined}
                onClick={() => go(s.key)}
              >
                <span className={styles.progressNumber}>
                  {s.done ? <Icon name="check" size={14} className={styles.doneMark} /> : null}
                  Step {i + 1}
                </span>
                <span className={styles.progressName}>{s.short}</span>
                <span className={styles.progressSummary}>{s.summary}</span>
              </button>
            </li>
          ))}
        </ol>
        {step ? (
          // One home in view across the steps: the miniature stays mounted while the task changes.
          <div className={styles.screen} data-visual={w.site ? true : undefined}>
            <Screen key={`${current} ${w.site?.id ?? ''}`} w={w} next={next} go={go} />
            {!w.site ? null : current === 'map' || current === 'review' ? (
              // The robot's map of the apartment in view; the home's miniature until there is one.
              <MapVisual w={w} caption={CAPTIONS[current]} pick={current === 'review'} />
            ) : (
              <HomeMiniature w={w} site={w.site} caption={CAPTIONS[current]} />
            )}
          </div>
        ) : null}
        <nav className={styles.footer} aria-label="Step navigation">
          {index > 0 ? (
            <button
              type="button"
              className={styles.secondary}
              onClick={() => go(STEPS[index - 1]?.key ?? 'home')}
            >
              Back
            </button>
          ) : (
            <span />
          )}
          {index < STEPS.length - 1 ? (
            <button type="button" className={styles.secondary} onClick={next}>
              {w.steps[index]?.done ? 'Next step' : 'Skip for now'}
              <Icon name="arrowRight" size={16} />
            </button>
          ) : null}
        </nav>
      </div>
    </PageLayout>
  );
}

function DemoNote() {
  return (
    <PageLayout heading="The Demo home is already set up">
      <div className={styles.panel}>
        <p className={styles.body}>
          The Demo is a care home whose devices are the simulator’s, replayed from one night. It was
          onboarded once, through the same API, and cannot be changed. Its maps are the wing’s floor
          plans, not a robot’s mapping run.
        </p>
        <div className={styles.actions}>
          <Link className={styles.primary} to="/wing">
            Open the Demo care home
          </Link>
          <Link className={styles.secondary} to="/tenants">
            Set up your own organisation
          </Link>
        </div>
      </div>
    </PageLayout>
  );
}

function SignInNote({ error }: { error: string }) {
  return (
    <PageLayout heading="Sign in to set up your home">
      <div className={styles.panel}>
        <p className={styles.body}>
          This organisation’s onboarding is only open to its members. Sign in with the account you
          created it with.
        </p>
        <p className={styles.muted}>Vigil Cloud said: {error}</p>
        <div className={styles.actions}>
          <Link
            className={styles.primary}
            to={`/tenants?next=${encodeURIComponent(window.location.hash.slice(1))}`}
          >
            Sign in
          </Link>
        </div>
      </div>
    </PageLayout>
  );
}
