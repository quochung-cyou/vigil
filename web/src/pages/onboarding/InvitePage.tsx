/**
 * `/invite?token=…`: a colleague opens the sign-in link their manager sent.
 * The invitation says which organisation and role it is for; they join by
 * choosing a password (a new account for that e-mail), or, already signed
 * in as that e-mail, with one tap. Carers land on the staff app.
 */
import { useEffect, useState, type FormEvent } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router';
import type { InviteInfo } from '@/data/contract';
import { liveApi, useSession } from '@/data/api/session';
import { ApiError } from '@/data/api/source';
import { invalidateAll } from '@/data/api/useResource';
import { PageLoading } from '@/app/PageLoading';
import { PageLayout } from '@/pages/PageLayout';
import { plainError } from './useWizard';
import styles from './Wizard.module.css';

const ROLE_WORDS: Record<InviteInfo['role'], string> = {
  Admin: 'a manager',
  Nurse: 'a nurse',
  Carer: 'a carer',
  Family: 'family',
};

type Loaded = { info: InviteInfo } | { gone: true } | { error: string };

export function InvitePage() {
  const [params] = useSearchParams();
  const token = params.get('token') ?? '';
  const me = useSession((s) => s.me);
  const live = useSession((s) => s.live);
  const checkLive = useSession((s) => s.checkLive);
  const signOut = useSession((s) => s.signOut);
  const acceptInvite = useSession((s) => s.acceptInvite);
  const navigate = useNavigate();
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [name, setName] = useState('');
  const [password, setPassword] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    void checkLive();
  }, [checkLive]);
  useEffect(() => {
    if (!token) return;
    let alive = true;
    liveApi.get<InviteInfo>(`/api/v1/invites/${encodeURIComponent(token)}`).then(
      (info) => alive && setLoaded({ info }),
      (e: unknown) =>
        alive &&
        setLoaded(
          e instanceof ApiError && e.status === 404 ? { gone: true } : { error: plainError(e) },
        ),
    );
    return () => {
      alive = false;
    };
  }, [token]);
  if (!token || (loaded && 'gone' in loaded)) {
    return (
      <PageLayout heading="This invitation can no longer be used">
        <p className={styles.note}>
          It was used already, withdrawn, or is more than 7 days old. Ask your manager for a new
          one.
        </p>
      </PageLayout>
    );
  }
  if (live === 'unavailable')
    return (
      <PageLayout heading="Vigil Cloud is not reachable">
        <p className={styles.note}>Check the internet connection.</p>
        <div className={styles.actions}>
          <button type="button" className={styles.primary} onClick={() => void checkLive()}>
            Try again
          </button>
        </div>
      </PageLayout>
    );
  if (!loaded) return <PageLoading label="Opening the invitation" />;
  if ('error' in loaded)
    return (
      <PageLayout heading="The invitation could not be opened">
        <p className={styles.error}>{loaded.error}</p>
      </PageLayout>
    );
  const { info } = loaded;
  const join = async (e?: FormEvent) => {
    e?.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await acceptInvite(
        token,
        me?.account
          ? { displayName: null, password: null }
          : { displayName: name.trim(), password },
      );
      invalidateAll();
      void navigate(
        info.role === 'Carer' ? `/t/${info.tenantSlug}/staff` : `/t/${info.tenantSlug}`,
      );
    } catch (err) {
      setError(
        plainError(err, (x) =>
          x.status === 409
            ? 'There is already a Vigil account for this e-mail. Sign in with it, then open the link again.'
            : null,
        ),
      );
    } finally {
      setBusy(false);
    }
  };
  const here = `/invite?token=${encodeURIComponent(token)}`;
  const wrongAccount = me?.account && me.account.email.toLowerCase() !== info.email.toLowerCase();
  return (
    <PageLayout
      eyebrow="Invitation"
      heading={`Join ${info.tenantName}`}
      lead={`You are invited as ${ROLE_WORDS[info.role]}, for ${info.email}.`}
    >
      <div className={styles.panel}>
        {error ? <p className={styles.error}>{error}</p> : null}
        {wrongAccount ? (
          <>
            <p className={styles.body}>
              You are signed in as {me.account?.email}. This invitation is for {info.email}.
            </p>
            <div className={styles.actions}>
              <button type="button" className={styles.primary} onClick={() => void signOut()}>
                Sign out, then join as {info.email}
              </button>
            </div>
          </>
        ) : me?.account ? (
          <div className={styles.actions}>
            <button
              type="button"
              className={styles.primary}
              disabled={busy}
              onClick={() => void join()}
            >
              Join {info.tenantName}
            </button>
          </div>
        ) : (
          <form className={styles.form} onSubmit={(e) => void join(e)}>
            <label className={styles.field}>
              Your name, as colleagues see it
              <input
                className={styles.input}
                value={name}
                onChange={(e) => setName(e.target.value)}
                autoComplete="name"
                required
              />
            </label>
            <label className={styles.field}>
              Choose a password
              <span className={styles.hint}>
                At least 12 characters. A short sentence works well.
              </span>
              <input
                className={styles.input}
                type="password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                autoComplete="new-password"
                minLength={12}
                required
              />
            </label>
            <div className={styles.actions}>
              <button
                type="submit"
                className={styles.primary}
                disabled={busy || !name.trim() || password.length < 12}
              >
                Join {info.tenantName}
              </button>
              <Link className={styles.secondary} to={`/tenants?next=${encodeURIComponent(here)}`}>
                I already have an account
              </Link>
            </div>
          </form>
        )}
      </div>
    </PageLayout>
  );
}
