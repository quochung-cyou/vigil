/**
 * Step 6, the staff: invite the carers and nurses who answer calls, each
 * with a role that decides what they can do (vigil-cloud auth.rs). An
 * invitation is a sign-in link for that e-mail, shown once (Vigil Cloud
 * sends no e-mail itself), so the manager copies it or opens it in their
 * own e-mail; it lasts 7 days and can be withdrawn.
 */
import { useState, type FormEvent } from 'react';
import type { InviteView, MemberRole, MemberView } from '@/data/contract';
import type { ApiError } from '@/data/api/source';
import { useResource } from '@/data/api/useResource';
import { Icon } from '@/ui/icons/Icon';
import { Choices } from '../Choices';
import type { StepProps, Wizard } from '../useWizard';
import styles from '../Wizard.module.css';

/** The roles staff are given here, and what each may do (vigil-cloud auth.rs and api.rs). */
const STAFF_ROLES: readonly { role: MemberRole; name: string; can: string }[] = [
  {
    role: 'Carer',
    name: 'Carer',
    can: 'Gets the calls on the staff app and answers them.',
  },
  {
    role: 'Nurse',
    name: 'Nurse',
    can: 'Answers calls too, and adds residents, their care plans and consent.',
  },
  {
    role: 'Admin',
    name: 'Manager',
    can: 'Everything a nurse can, and sets up homes, devices and staff.',
  },
];

function roleName(r: MemberRole): string {
  return STAFF_ROLES.find((x) => x.role === r)?.name ?? r;
}

/** The link an invitation is accepted through (this site's own address). */
function inviteLink(token: string): string {
  return `${window.location.origin}${window.location.pathname}#/invite?token=${encodeURIComponent(token)}`;
}

function inviteWords(e: ApiError): string | null {
  if (e.status === 409) return 'This person is already a member of the organisation.';
  return null;
}

function day(iso: string): string {
  return new Date(iso).toLocaleDateString([], { day: 'numeric', month: 'long' });
}

export function StaffStep({ w, next }: StepProps) {
  const invites = useResource<InviteView[]>(
    w.org.source,
    w.admin ? `${w.base}/invites` : null,
    w.org.version,
  );
  const [created, setCreated] = useState<InviteView | null>(null);
  if (!w.site) return <p className={styles.note}>Create the home first (step 1).</p>;
  const staff = (w.members ?? []).filter((m) => m.role !== 'Family');
  const open = (invites.data ?? []).filter((i) => !i.acceptedAt && !i.revokedAt);
  const revoke = async (id: string) => {
    if (await w.act.run(`/invites/${id}/revoke`, {})) invites.reload();
  };
  return (
    <div className={styles.task}>
      <p className={styles.stepEyebrow}>Step 6 of 7</p>
      <h2 className={styles.heading}>Your staff</h2>
      <p className={styles.lead}>
        Invite the carers and nurses who answer calls. Each gets a sign-in link; their role decides
        what they can do.
      </p>
      {w.act.error ? <p className={styles.error}>{w.act.error}</p> : null}
      {!w.admin ? (
        <p className={styles.note}>Only the organisation’s manager can invite staff.</p>
      ) : (
        <>
          {/* The new link first: it is shown only once. */}
          {created?.token ? <Created invite={created} org={w.org.tenant?.name ?? ''} /> : null}
          <Invite
            w={w}
            onCreated={(i) => {
              setCreated(i);
              invites.reload();
            }}
          />
          {staff.length || open.length ? (
            <ul className={styles.checklist}>
              {staff.map((m) => (
                <Member key={m.accountId} m={m} />
              ))}
              {open.map((i) => (
                <li key={i.id} className={styles.checkItem}>
                  <Icon name="arrowRight" size={18} />
                  <span className={styles.checkWhat}>
                    <strong>{i.email}</strong>
                    <span className={styles.checkWho}>
                      {roleName(i.role)} · invited, the link works until {day(i.expiresAt)}
                    </span>
                  </span>
                  <button
                    type="button"
                    className={`${styles.secondary} ${styles.small}`}
                    onClick={() => void revoke(i.id)}
                  >
                    Withdraw
                  </button>
                </li>
              ))}
            </ul>
          ) : null}
        </>
      )}
      <div className={styles.actions}>
        <button type="button" className={styles.primary} onClick={next}>
          On to going live
          <Icon name="arrowRight" size={16} />
        </button>
      </div>
    </div>
  );
}

function Member({ m }: { m: MemberView }) {
  return (
    <li className={styles.checkItem}>
      <Icon name="resident" size={18} />
      <span className={styles.checkWhat}>
        <strong>{m.displayName || m.email}</strong>
        <span className={styles.checkWho}>{m.email}</span>
      </span>
      <span className={styles.hint}>{roleName(m.role)}</span>
    </li>
  );
}

function Invite({ w, onCreated }: { w: Wizard; onCreated: (i: InviteView) => void }) {
  const [email, setEmail] = useState('');
  const [role, setRole] = useState<MemberRole | null>(null);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!role) return;
    const i = await w.act.run<InviteView>(
      '/invites',
      { email: email.trim(), role, residentId: null },
      inviteWords,
    );
    if (i) {
      setEmail('');
      setRole(null);
      onCreated(i);
    }
  };
  return (
    <form className={`${styles.panel} ${styles.form}`} onSubmit={(e) => void submit(e)}>
      <h3 className={styles.panelTitle}>Invite a colleague</h3>
      <label className={styles.field}>
        Their e-mail
        <input
          className={styles.input}
          type="email"
          value={email}
          onChange={(e) => setEmail(e.target.value)}
          autoComplete="off"
          required
        />
      </label>
      <div className={styles.field}>
        Their role
        <Choices
          label="Role"
          options={STAFF_ROLES.map((r) => ({ value: r.role, label: r.name }))}
          value={role}
          onChange={setRole}
        />
        {role ? (
          <span className={styles.hint}>{STAFF_ROLES.find((r) => r.role === role)?.can}</span>
        ) : null}
      </div>
      <div className={styles.actions}>
        <button
          type="submit"
          className={styles.primary}
          disabled={w.act.busy || !email.trim() || !role}
        >
          Make the invitation
        </button>
      </div>
    </form>
  );
}

/** The new invitation's link: shown once, to copy or send from the manager's own e-mail. */
function Created({ invite, org }: { invite: InviteView; org: string }) {
  const [copied, setCopied] = useState(false);
  const link = inviteLink(invite.token ?? '');
  const mail = `mailto:${encodeURIComponent(invite.email)}?subject=${encodeURIComponent(
    `Join ${org} on Vigil`,
  )}&body=${encodeURIComponent(
    `You are invited to ${org} on Vigil as ${roleName(invite.role).toLowerCase()}.\n\nOpen this link to join (it works until ${day(invite.expiresAt)}):\n${link}\n`,
  )}`;
  return (
    <section className={styles.panel} aria-live="polite">
      <p className={styles.ok}>
        <Icon name="check" size={16} /> Invitation for {invite.email} is ready. Send them this link;
        it is shown only now.
      </p>
      <input className={styles.input} value={link} readOnly aria-label="Invitation link" />
      <div className={styles.actions}>
        <button
          type="button"
          className={styles.primary}
          onClick={() =>
            void navigator.clipboard.writeText(link).then(
              () => setCopied(true),
              () => setCopied(false),
            )
          }
        >
          {copied ? 'Copied' : 'Copy the link'}
        </button>
        <a className={styles.secondary} href={mail}>
          Open in my e-mail
        </a>
      </div>
    </section>
  );
}
