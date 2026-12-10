/**
 * Step 1, the care home: its name and time zone, then its wings (or
 * floors) and the apartments in each. The 3D miniature beside it grows as
 * apartments are added; each apartment's real shape comes later, from its
 * robot's map.
 */
import { useMemo, useState, type FormEvent } from 'react';
import type { SiteView, UnitView } from '@/data/contract';
import { Icon } from '@/ui/icons/Icon';
import { nextLabels } from '../homeLabels';
import type { StepProps, Wizard } from '../useWizard';
import styles from '../Wizard.module.css';

/** The most apartments added in one go (the cloud's own limit is higher) [D]. */
const MAX_AT_ONCE = 40;

function timeZones(): string[] {
  const intl = Intl as unknown as { supportedValuesOf?: (k: string) => string[] };
  return intl.supportedValuesOf?.('timeZone') ?? [];
}

export function HomeStep({ w, next, go }: StepProps) {
  const [adding, setAdding] = useState(false);
  const site = adding ? null : w.site;
  return (
    <div className={styles.task}>
      <p className={styles.stepEyebrow}>Step 1 of 7</p>
      <h2 className={styles.heading}>
        {site ? `${site.name}: wings and apartments` : 'What is your care home called?'}
      </h2>
      <p className={styles.lead}>
        {site
          ? 'Add each wing or floor, then the apartments in it. Start simple: names are enough. The shape of each apartment comes from its robot later.'
          : 'Start with the name staff and families know it by. You can add more homes later.'}
      </p>
      {w.act.error ? <p className={styles.error}>{w.act.error}</p> : null}
      {!w.admin ? (
        <p className={styles.note}>Only the organisation’s manager can change the home.</p>
      ) : site ? (
        <>
          <HomeDetails w={w} site={site} />
          <Wings w={w} site={site} />
        </>
      ) : (
        <CreateHome
          w={w}
          onDone={(id) => {
            setAdding(false);
            go('home', id);
          }}
          onCancel={w.site ? () => setAdding(false) : undefined}
        />
      )}
      {site ? (
        <div className={styles.actions}>
          <button
            type="button"
            className={styles.primary}
            disabled={w.apartments.length === 0}
            onClick={next}
          >
            Done: connect the devices
            <Icon name="arrowRight" size={16} />
          </button>
          {w.admin ? (
            <button type="button" className={styles.secondary} onClick={() => setAdding(true)}>
              <Icon name="plus" size={16} />
              Add another home
            </button>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

function CreateHome({
  w,
  onDone,
  onCancel,
}: {
  w: Wizard;
  onDone: (site: string) => void;
  onCancel?: () => void;
}) {
  const detected = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const [name, setName] = useState('');
  const [address, setAddress] = useState('');
  const [tz, setTz] = useState(detected);
  const [changeTz, setChangeTz] = useState(false);
  const zones = useMemo(() => (changeTz ? timeZones() : []), [changeTz]);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const s = await w.act.run<SiteView>('/sites', {
      name: name.trim(),
      timezone: tz,
      address: address.trim() || null,
    });
    if (s) onDone(s.id);
  };
  return (
    <form className={`${styles.panel} ${styles.form}`} onSubmit={(e) => void submit(e)}>
      <label className={styles.field}>
        Name of the home
        <input
          className={styles.input}
          value={name}
          onChange={(e) => setName(e.target.value)}
          placeholder="For example: Rosewood House"
          maxLength={120}
          required
          autoFocus
        />
      </label>
      <label className={styles.field}>
        Address
        <span className={styles.hint}>
          So staff and the installer find it. You can add it later.
        </span>
        <input
          className={styles.input}
          value={address}
          onChange={(e) => setAddress(e.target.value)}
          placeholder="Street, town"
          maxLength={200}
          autoComplete="street-address"
        />
      </label>
      <div className={styles.field}>
        Time zone
        <span className={styles.hint}>
          Alarms and night times use the home’s clock.{' '}
          {changeTz ? null : (
            <>
              This computer says <strong>{detected}</strong>.{' '}
              <button type="button" className={styles.choice} onClick={() => setChangeTz(true)}>
                The home is elsewhere
              </button>
            </>
          )}
        </span>
        {changeTz ? (
          <select className={styles.input} value={tz} onChange={(e) => setTz(e.target.value)}>
            {(zones.includes(tz) ? zones : [tz, ...zones]).map((z) => (
              <option key={z} value={z}>
                {z.replace(/_/g, ' ')}
              </option>
            ))}
          </select>
        ) : null}
      </div>
      <div className={styles.actions}>
        <button type="submit" className={styles.primary} disabled={w.act.busy || !name.trim()}>
          Create the home
        </button>
        {onCancel ? (
          <button type="button" className={styles.secondary} onClick={onCancel}>
            Cancel
          </button>
        ) : null}
      </div>
    </form>
  );
}

/** The home's name, address and time zone, corrected in place (PATCH .../sites/{site}). */
function HomeDetails({ w, site }: { w: Wizard; site: SiteView }) {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState(site.name);
  const [address, setAddress] = useState(site.address ?? '');
  const save = async (e: FormEvent) => {
    e.preventDefault();
    const ok = await w.act.run(
      `/sites/${site.id}`,
      { name: name.trim(), address: address.trim(), timezone: null },
      undefined,
      'PATCH',
    );
    if (ok) setOpen(false);
  };
  if (!open) {
    return (
      <div className={styles.actions}>
        <span className={styles.muted}>
          {site.address ? `${site.address} · ` : 'No address yet · '}
          {site.timezone.replace(/_/g, ' ')}
        </span>
        <button
          type="button"
          className={`${styles.secondary} ${styles.small}`}
          onClick={() => setOpen(true)}
        >
          {site.address ? 'Change' : 'Add the address'}
        </button>
      </div>
    );
  }
  return (
    <form className={`${styles.panel} ${styles.form}`} onSubmit={(e) => void save(e)}>
      <div className={styles.inputRow}>
        <label className={styles.field}>
          Name of the home
          <input
            className={styles.input}
            value={name}
            onChange={(e) => setName(e.target.value)}
            maxLength={120}
            required
          />
        </label>
        <label className={styles.field}>
          Address
          <input
            className={styles.input}
            value={address}
            onChange={(e) => setAddress(e.target.value)}
            maxLength={200}
            autoComplete="street-address"
          />
        </label>
      </div>
      <div className={styles.actions}>
        <button type="submit" className={styles.primary} disabled={w.act.busy || !name.trim()}>
          Save
        </button>
        <button type="button" className={styles.secondary} onClick={() => setOpen(false)}>
          Cancel
        </button>
      </div>
    </form>
  );
}

function Wings({ w, site }: { w: Wizard; site: SiteView }) {
  const [wing, setWing] = useState('');
  const labels = w.apartments.map((a) => a.label);
  const addWing = async (e: FormEvent) => {
    e.preventDefault();
    if (await w.act.run(`/sites/${site.id}/units`, { name: wing.trim() })) setWing('');
  };
  return (
    <div className={styles.wings}>
      {site.units.map((u) => (
        <Wing key={u.id} w={w} unit={u} labels={labels} />
      ))}
      <form className={`${styles.panel} ${styles.form}`} onSubmit={(e) => void addWing(e)}>
        <h3 className={styles.panelTitle}>
          {site.units.length === 0 ? 'First, a wing or floor' : 'Another wing or floor'}
        </h3>
        <div className={styles.inputRow}>
          <label className={styles.field}>
            Its name
            <input
              className={styles.input}
              value={wing}
              onChange={(e) => setWing(e.target.value)}
              placeholder={
                site.units.length === 0 ? 'For example: Ground floor' : 'For example: East wing'
              }
              maxLength={120}
              required
            />
          </label>
          <button type="submit" className={styles.primary} disabled={w.act.busy || !wing.trim()}>
            <Icon name="plus" size={16} />
            Add
          </button>
        </div>
      </form>
    </div>
  );
}

function Wing({ w, unit, labels }: { w: Wizard; unit: UnitView; labels: readonly string[] }) {
  const [count, setCount] = useState(unit.apartments.length === 0 ? 4 : 1);
  const [prefix, setPrefix] = useState('Room');
  // A wing with apartments shows them; adding more is one tap away.
  const [open, setOpen] = useState(unit.apartments.length === 0);
  const n = Math.max(1, Math.min(MAX_AT_ONCE, Math.round(count) || 1));
  const preview = nextLabels(labels, prefix || 'Room', n);
  const add = async (e: FormEvent) => {
    e.preventDefault();
    if (await w.act.run(`/units/${unit.id}/apartments`, { labels: preview, siteModelIds: [] })) {
      setOpen(false);
      setCount(1);
    }
  };
  return (
    <section className={styles.wing}>
      <h3 className={styles.wingName}>{unit.name}</h3>
      {unit.apartments.length ? (
        <div className={styles.chips}>
          {unit.apartments.map((a) => (
            <span key={a.id} className={styles.chip}>
              {a.label}
            </span>
          ))}
        </div>
      ) : (
        <p className={styles.muted}>No apartments yet.</p>
      )}
      {open ? (
        <form className={styles.form} onSubmit={(e) => void add(e)}>
          <div className={styles.inputRow}>
            <label className={styles.field}>
              How many apartments to add
              <input
                className={styles.input}
                type="number"
                min={1}
                max={MAX_AT_ONCE}
                value={count}
                onChange={(e) => setCount(Number(e.target.value))}
              />
            </label>
            <label className={styles.field}>
              Called
              <input
                className={styles.input}
                value={prefix}
                onChange={(e) => setPrefix(e.target.value)}
                maxLength={60}
              />
            </label>
          </div>
          <div className={styles.chips} aria-label="Apartments to add">
            {preview.map((l) => (
              <span key={l} className={styles.chip} data-new>
                {l}
              </span>
            ))}
          </div>
          <div className={styles.actions}>
            <button type="submit" className={styles.secondary} disabled={w.act.busy}>
              <Icon name="plus" size={16} />
              Add {n === 1 ? preview[0] : `these ${n} apartments`} to {unit.name}
            </button>
            {unit.apartments.length ? (
              <button type="button" className={styles.secondary} onClick={() => setOpen(false)}>
                Cancel
              </button>
            ) : null}
          </div>
        </form>
      ) : (
        <div className={styles.actions}>
          <button
            type="button"
            className={`${styles.secondary} ${styles.small}`}
            onClick={() => setOpen(true)}
          >
            <Icon name="plus" size={16} />
            More apartments in {unit.name}
          </button>
        </div>
      )}
    </section>
  );
}
