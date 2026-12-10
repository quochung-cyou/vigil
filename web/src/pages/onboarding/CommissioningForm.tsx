/**
 * The commissioning checklist of one care home: every data category a real
 * installation must supply (vigil-cloud commissioning.rs), for each scope
 * it applies to (the home, an apartment, a resident, a device), with its
 * source, its sign-off, and a form to supply it. Configuration categories
 * have typed forms (thresholds, consent, roster, dispatch, robot rounds);
 * measurements and device reports take the procedure, the record and the
 * measured values.
 */
import { useState, type FormEvent } from 'react';
import type {
  ApartmentView,
  CategorySpec,
  CommissioningItemView,
  CommissioningView,
  DataCategory,
  MemberRole,
  SiteView,
} from '@/data/contract';
import { categoryWords, words } from '@/data/api/format';
import type { ApiSource } from '@/data/api/source';
import { Badge } from '@/ui/Badge';
import styles from '@/pages/tenants/Org.module.css';
import { offered } from './goLive';

interface Scope {
  id: string;
  label: string;
}

/** The scopes a category is kept for in this home. */
function scopesOf(
  spec: CategorySpec,
  site: SiteView,
  apartments: readonly ApartmentView[],
): Scope[] {
  switch (spec.scope) {
    case 'Site':
    case 'Release':
      return [{ id: site.id, label: site.name }];
    case 'Apartment':
      return apartments.map((a) => ({ id: a.id, label: a.label }));
    case 'Resident':
      return apartments.flatMap((a) =>
        a.resident ? [{ id: a.resident.id, label: `${a.label} · ${a.resident.label}` }] : [],
      );
    case 'Device':
      return apartments.flatMap((a) =>
        a.devices
          .filter((d) => spec.category === 'DeviceIds' || d.kind === 'RoomNode')
          .map((d) => ({ id: d.id, label: `${a.label} · ${words(d.kind)} ${d.serial}` })),
      );
  }
}

/** A column of the commissioning matrix: the home, or one apartment. */
interface Column {
  id: string;
  label: string;
  apartment: ApartmentView | null;
}

/** The scopes of a category inside one column: the home's own, or one apartment's (its resident and devices). */
function scopesIn(spec: CategorySpec, column: Column, site: SiteView): Scope[] {
  const homeWide = spec.scope === 'Site' || spec.scope === 'Release';
  if (column.apartment === null) return homeWide ? scopesOf(spec, site, []) : [];
  return homeWide ? [] : scopesOf(spec, site, [column.apartment]);
}

type CellStatus = 'signed' | 'collected' | 'missing' | 'none';

const CELL_WORDS: Record<CellStatus, string> = {
  signed: 'signed off',
  collected: 'recorded, awaiting sign-off',
  missing: 'missing',
  none: 'not kept here',
};

function cellStatus(
  spec: CategorySpec,
  scopes: readonly Scope[],
  items: ReadonlyMap<string, CommissioningItemView>,
): CellStatus {
  if (scopes.length === 0) return 'none';
  const st = scopes.map((s) => items.get(`${spec.category} ${s.id}`)?.status ?? 'Missing');
  if (st.every((s) => s === 'SignedOff')) return 'signed';
  if (st.every((s) => s !== 'Missing')) return 'collected';
  return 'missing';
}

/**
 * The typed value forms' starting JSON (the shapes vigil-cloud
 * commissioning.rs validates). The values are prompts to replace, not
 * defaults: thresholds and consent must come from the resident's care plan.
 */
const TEMPLATES: Partial<Record<DataCategory, object>> = {
  AlarmThresholds: {
    nightStart: '',
    nightEnd: '',
    debounceS: null,
    aidReachM: null,
    longBathroomMin: 0,
    carePlanRef: '',
    wanderRisk: false,
    apartmentDoorAlert: false,
    exitDwellS: null,
  },
  Consent: {
    careMonitoring: false,
    emergencyVideo: false,
    productImprovement: false,
    givenBy: '',
    documentRef: '',
  },
  StaffRoster: { shifts: [{ name: '', start: '', end: '', staff: [] }] },
  DispatchPolicy: { callStaffFor: [], assignment: 'NotifyAll', escalateAfterS: 0 },
  RobotProgramme: { rounds: [] },
  SensorPlacement: { position: [0, 0, 0], headingDeg: 0, toleranceCm: 0, surveyedBy: '' },
  // Step 4 builds it from the confirmed map's exit zones (steps/exits.ts); the cloud checks it against them.
  ExitsConfirmed: {
    mapId: '',
    version: 0,
    doors: [],
    windows: [],
    noGroundFloorBedroomWindows: false,
    confirmedBy: '',
  },
  // Step 4 builds it from the confirmed map's rooms (steps/stepDowns.ts); the cloud checks it against them.
  StepDownsConfirmed: { mapId: '', version: 0, rooms: [], thresholdsRemoved: false, checkedBy: '' },
  // Entered by staff for the confirmed map, in its frame (vigil-cloud places.rs checks them against its rooms).
  CarePlaces: {
    mapId: '',
    version: 0,
    dock: [0, 0, 0],
    waitPoint: [0, 0],
    aidBedside: [0, 0],
    standUp: [0, 0],
    aidParkedYaw: 0,
  },
};

function template(c: CategorySpec): string {
  const typed = TEMPLATES[c.category];
  if (typed) return JSON.stringify(typed, null, 2);
  const report =
    c.collectedBy === 'Measurement' ||
    c.collectedBy === 'DeviceReport' ||
    c.collectedBy === 'Release';
  return JSON.stringify(
    report
      ? { procedure: '', recordRef: '', values: [{ name: '', value: 0, unit: '' }], passed: false }
      : { from: '' },
    null,
    2,
  );
}

function Supply({
  spec,
  scope,
  onSubmit,
}: {
  spec: CategorySpec;
  scope: Scope;
  onSubmit: (value: string) => Promise<void>;
}) {
  const [open, setOpen] = useState(false);
  const [value, setValue] = useState(() => template(spec));
  const [error, setError] = useState<string | null>(null);
  if (!open)
    return (
      <button className={styles.ghost} type="button" onClick={() => setOpen(true)}>
        Supply
      </button>
    );
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    try {
      JSON.parse(value);
    } catch {
      setError('Not valid JSON.');
      return;
    }
    setError(null);
    await onSubmit(value);
    setOpen(false);
  };
  return (
    <form className={styles.form} onSubmit={(e) => void submit(e)}>
      <label className={styles.field}>
        {categoryWords(spec.category)} for {scope.label}
        <textarea
          className={styles.input}
          rows={8}
          value={value}
          onChange={(e) => setValue(e.target.value)}
          spellCheck={false}
        />
      </label>
      {error ? <p className={styles.error}>{error}</p> : null}
      <div className={styles.row}>
        <button className={styles.button} type="submit">
          Save
        </button>
        <button className={styles.ghost} type="button" onClick={() => setOpen(false)}>
          Cancel
        </button>
      </div>
    </form>
  );
}

export function CommissioningForm({
  view,
  site,
  apartments,
  role,
  writable,
  tenant,
  source,
  onDone,
}: {
  view: CommissioningView;
  site: SiteView;
  apartments: readonly ApartmentView[];
  role: MemberRole | null;
  writable: boolean;
  tenant: string;
  source: ApiSource;
  onDone: () => void;
}) {
  const [error, setError] = useState<string | null>(null);
  const [only, setOnly] = useState<'open' | 'all'>('open');
  const items = new Map<string, CommissioningItemView>(
    view.items.map((i) => [`${i.category} ${i.scopeId}`, i]),
  );
  const t = `/api/v1/t/${tenant}`;
  const post = async (path: string, body?: unknown) => {
    setError(null);
    try {
      await source.post(path, body);
      onDone();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };
  const [picked, setPicked] = useState<{ category: DataCategory; column: string } | null>(null);
  const columns: Column[] = [
    { id: site.id, label: 'Home', apartment: null },
    ...apartments.map((a) => ({ id: a.id, label: a.label, apartment: a })),
  ];
  // A retired category is not offered (its stored items stay on the record, never required).
  const rows = offered(view.catalogue).map((spec) => {
    const scopes = scopesOf(spec, site, apartments);
    const done =
      scopes.length > 0 &&
      scopes.every((s) => items.get(`${spec.category} ${s.id}`)?.status === 'SignedOff');
    return { spec, scopes, done };
  });
  const required = rows.filter((r) => r.spec.requiredForLive);
  const signed = required.filter((r) => r.done).length;
  const pickedSpec = picked
    ? view.catalogue.find((c) => c.category === picked.category)
    : undefined;
  const pickedColumn = picked ? columns.find((c) => c.id === picked.column) : undefined;
  return (
    <div className={styles.form}>
      <div className={styles.row}>
        <span>
          <strong>
            {signed}/{required.length}
          </strong>{' '}
          <span className={styles.muted}>required categories signed off for every scope</span>
        </span>
        <div className={styles.chips}>
          <button
            type="button"
            className={only === 'open' ? styles.button : styles.ghost}
            onClick={() => setOnly('open')}
          >
            Open
          </button>
          <button
            type="button"
            className={only === 'all' ? styles.button : styles.ghost}
            onClick={() => setOnly('all')}
          >
            All
          </button>
        </div>
      </div>
      {error ? <p className={styles.error}>{error}</p> : null}
      <div className={styles.matrixFrame}>
        <table className={styles.matrix}>
          <thead>
            <tr>
              <th scope="col">Category</th>
              {columns.map((c) => (
                <th key={c.id} scope="col">
                  {c.label}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows
              .filter((r) => only === 'all' || !r.done)
              .map(({ spec }) => (
                <tr key={spec.category}>
                  <th scope="row" data-required={spec.requiredForLive || undefined}>
                    {spec.title}
                    <span className={styles.muted}> · {words(spec.collectedBy)}</span>
                  </th>
                  {columns.map((c) => {
                    const scopes = scopesIn(spec, c, site);
                    const status = cellStatus(spec, scopes, items);
                    const isPicked = picked?.category === spec.category && picked.column === c.id;
                    return (
                      <td key={c.id}>
                        {status === 'none' ? null : (
                          <button
                            type="button"
                            className={styles.cell}
                            data-status={status}
                            data-required={spec.requiredForLive || undefined}
                            aria-pressed={isPicked}
                            aria-label={`${c.label}, ${spec.title}: ${CELL_WORDS[status]}`}
                            title={`${c.label} · ${spec.title}: ${CELL_WORDS[status]}`}
                            onClick={() =>
                              setPicked(isPicked ? null : { category: spec.category, column: c.id })
                            }
                          />
                        )}
                      </td>
                    );
                  })}
                </tr>
              ))}
          </tbody>
        </table>
      </div>
      <div className={styles.chips}>
        {(['signed', 'collected', 'missing'] as const).map((s) => (
          <span key={s} className={styles.legendItem}>
            <span className={styles.cell} data-status={s} data-required aria-hidden />{' '}
            {CELL_WORDS[s]}
          </span>
        ))}
        <span className={styles.muted}>A warm edge: required to go live.</span>
      </div>
      {pickedSpec && pickedColumn ? (
        <section className={styles.card}>
          <div className={styles.cardHead}>
            <strong>
              {pickedSpec.title} · {pickedColumn.label}
            </strong>
            <div className={styles.chips}>
              <Badge size="sm" tone={pickedSpec.requiredForLive ? 'warning' : undefined}>
                {pickedSpec.requiredForLive ? 'required to go live' : 'recorded'}
              </Badge>
              <Badge size="sm">sign-off: {pickedSpec.signOff}</Badge>
            </div>
          </div>
          <ul className={styles.list}>
            {scopesIn(pickedSpec, pickedColumn, site).map((s) => {
              const item = items.get(`${pickedSpec.category} ${s.id}`);
              return (
                <li key={s.id} className={styles.listItem}>
                  <span>
                    {s.label}{' '}
                    <span className={styles.muted}>
                      {item
                        ? item.status === 'SignedOff'
                          ? `signed off by ${item.signedOffBy}`
                          : `from ${item.source}, awaiting sign-off`
                        : 'missing'}
                    </span>
                  </span>
                  {writable ? (
                    item && item.status === 'Collected' && role === pickedSpec.signOff ? (
                      <button
                        className={styles.ghost}
                        type="button"
                        onClick={() => void post(`${t}/commissioning/${item.id}/sign-off`)}
                      >
                        Sign off
                      </button>
                    ) : !item ? (
                      <Supply
                        spec={pickedSpec}
                        scope={s}
                        onSubmit={(value) =>
                          post(`${t}/sites/${site.id}/commissioning`, {
                            category: pickedSpec.category,
                            scopeId: s.id,
                            value,
                          })
                        }
                      />
                    ) : null
                  ) : null}
                </li>
              );
            })}
          </ul>
        </section>
      ) : (
        <p className={styles.muted}>Pick a cell to see its items and supply or sign them off.</p>
      )}
    </div>
  );
}
