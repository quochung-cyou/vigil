/**
 * Organisations: the Demo (a care home whose devices are the simulator's)
 * and every organisation the signed-in account belongs to. Sign in,
 * register, or create a new organisation and go to its onboarding.
 */
import { useEffect, useState, type FormEvent } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router';
import { safeNext } from '@/app/nextPath';
import type { TenantView } from '@/data/contract';
import { DEMO_SLUG, LIVE_REPROBE_S, liveApi, snapshot, useSession } from '@/data/api/session';
import { useResource } from '@/data/api/useResource';
import { invalidateAll } from '@/data/api/useResource';
import { PageLayout } from '@/pages/PageLayout';
import { Badge } from '@/ui/Badge';
import styles from './Org.module.css';

function OrgCard({ t }: { t: TenantView }) {
  const c = t.counts;
  return (
    <Link
      to={`/t/${t.slug}`}
      className={styles.card}
      data-tone={c.openAlarms > 0 ? 'warning' : undefined}
    >
      <div className={styles.cardHead}>
        <h3 className={styles.cardTitle}>{t.name}</h3>
        {t.demo ? (
          <Badge size="sm">Demo · simulated devices</Badge>
        ) : (
          <Badge size="sm">{t.role ?? 'Member'}</Badge>
        )}
      </div>
      <div className={styles.kpis}>
        <span>
          <strong>{c.sites}</strong> <span className={styles.muted}>homes</span>
        </span>
        <span>
          <strong>{c.residents}</strong> <span className={styles.muted}>residents</span>
        </span>
        <span>
          <strong>
            {c.devicesOnline}/{c.devices}
          </strong>{' '}
          <span className={styles.muted}>devices online</span>
        </span>
        <span>
          <strong>{c.openAlarms}</strong> <span className={styles.muted}>open alarms</span>
        </span>
      </div>
    </Link>
  );
}

/** `?next=`: where a sign-in started from (a device's pairing link, an onboarding step). */
function useNext(): string | null {
  const [params] = useSearchParams();
  return safeNext(params.get('next'));
}

function SignIn() {
  const navigate = useNavigate();
  const next = useNext();
  const signIn = useSession((s) => s.signIn);
  const register = useSession((s) => s.register);
  const [mode, setMode] = useState<'in' | 'up'>('in');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [name, setName] = useState('');
  const [error, setError] = useState<string | null>(null);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    try {
      if (mode === 'in') await signIn(email, password);
      else await register(email, password, name);
      if (next) void navigate(next);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };
  return (
    <form className={`${styles.card} ${styles.form}`} onSubmit={(e) => void submit(e)}>
      <h3 className={styles.cardTitle}>{mode === 'in' ? 'Sign in' : 'Create an account'}</h3>
      {mode === 'up' ? (
        <label className={styles.field}>
          Your name, as colleagues see it
          <input
            className={styles.input}
            value={name}
            onChange={(e) => setName(e.target.value)}
            required
          />
        </label>
      ) : null}
      <label className={styles.field}>
        E-mail
        <input
          className={styles.input}
          type="email"
          autoComplete="email"
          value={email}
          onChange={(e) => setEmail(e.target.value)}
          required
        />
      </label>
      <label className={styles.field}>
        Password{mode === 'up' ? ' (at least 12 characters)' : ''}
        <input
          className={styles.input}
          type="password"
          autoComplete={mode === 'in' ? 'current-password' : 'new-password'}
          minLength={mode === 'up' ? 12 : undefined}
          value={password}
          onChange={(e) => setPassword(e.target.value)}
          required
        />
      </label>
      {error ? <p className={styles.error}>{error}</p> : null}
      <div className={styles.row}>
        <button className={styles.button} type="submit">
          {mode === 'in' ? 'Sign in' : 'Create account'}
        </button>
        <button
          className={styles.ghost}
          type="button"
          onClick={() => setMode(mode === 'in' ? 'up' : 'in')}
        >
          {mode === 'in' ? 'New here? Create an account' : 'I have an account'}
        </button>
      </div>
    </form>
  );
}

function slugOf(name: string): string {
  return name
    .toLowerCase()
    .normalize('NFKD')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 40);
}

function CreateOrg() {
  const navigate = useNavigate();
  const next = useNext();
  const refresh = useSession((s) => s.refresh);
  const [name, setName] = useState('');
  const [slug, setSlug] = useState('');
  const [error, setError] = useState<string | null>(null);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    try {
      const t = await liveApi.post<TenantView>('/api/v1/tenants', {
        name,
        slug: slug || slugOf(name),
      });
      invalidateAll();
      await refresh();
      void navigate(next ?? `/t/${t.slug}/onboarding`);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };
  return (
    <form className={`${styles.card} ${styles.form}`} onSubmit={(e) => void submit(e)}>
      <h3 className={styles.cardTitle}>New organisation</h3>
      <p className={styles.muted}>
        A care-home operator. You become its admin and onboard its homes next.
      </p>
      <label className={styles.field}>
        Name
        <input
          className={styles.input}
          value={name}
          onChange={(e) => setName(e.target.value)}
          required
          maxLength={120}
        />
      </label>
      <label className={styles.field}>
        Address in Vigil (letters, digits, dashes)
        <input
          className={styles.input}
          value={slug || slugOf(name)}
          onChange={(e) => setSlug(e.target.value)}
          pattern="[a-z0-9]([a-z0-9\-]*[a-z0-9])?"
        />
      </label>
      {error ? <p className={styles.error}>{error}</p> : null}
      <button className={styles.button} type="submit">
        Create and onboard
      </button>
    </form>
  );
}

export function TenantsPage() {
  const live = useSession((s) => s.live);
  const me = useSession((s) => s.me);
  const tenants = useSession((s) => s.tenants);
  const signOut = useSession((s) => s.signOut);
  const checkLive = useSession((s) => s.checkLive);
  useEffect(() => {
    void checkLive();
  }, [checkLive]);
  const demo = useResource<TenantView>(snapshot, `/api/v1/t/${DEMO_SLUG}`);
  return (
    <PageLayout
      heading="Organisations"
      lead="Every care-home operator on Vigil, with its homes, residents and devices. The Demo is a home whose devices are the simulator's."
      actions={
        me?.account ? (
          <div className={styles.row}>
            <span className={styles.muted}>{me.account.email}</span>
            <button className={styles.ghost} type="button" onClick={() => void signOut()}>
              Sign out
            </button>
          </div>
        ) : null
      }
    >
      <div className={styles.grid}>
        {demo.data ? <OrgCard t={demo.data} /> : null}
        {tenants.map((t) => (
          <OrgCard key={t.id} t={t} />
        ))}
        {live === 'available' && !me?.account ? <SignIn /> : null}
        {live === 'available' && me?.account ? <CreateOrg /> : null}
        {live === 'checking' || live === 'unknown' ? (
          <div className={styles.card} aria-live="polite">
            <h3 className={styles.cardTitle}>Connecting to Vigil Cloud…</h3>
            <p className={styles.muted}>The Demo below works without it.</p>
          </div>
        ) : null}
        {live === 'unavailable' ? (
          <div className={styles.card} aria-live="polite">
            <h3 className={styles.cardTitle}>Vigil Cloud is not reachable</h3>
            <p className={styles.muted}>
              Signing in and your organisations need it; it is tried again every {LIVE_REPROBE_S} s,
              and when your connection comes back. The Demo works without it: it is the
              service&rsquo;s own export of a replayed night.
            </p>
            <button className={styles.ghost} type="button" onClick={() => void checkLive()}>
              Try again
            </button>
          </div>
        ) : null}
      </div>
    </PageLayout>
  );
}
