/**
 * Step 2, the devices: the gateway for the whole home, then each
 * apartment's robot and room sensor (and a call pendant if the resident
 * has one). Each device is paired from its sticker: scanned with this
 * phone's or laptop's camera, opened from a phone's own camera app (the
 * sticker's QR code is a pairing link), or typed. Once paired, the card
 * waits live for the device's first message through the gateway (the
 * organisation's change feed) and says "connected", or what to check.
 */
import { useEffect, useMemo, useState, type FormEvent } from 'react';
import { useSearchParams } from 'react-router';
import type { ApartmentView, DeviceKind, DeviceView } from '@/data/contract';
import type { ApiError } from '@/data/api/source';
import { Icon } from '@/ui/icons/Icon';
import { labelFromParams, type ClaimLabel } from '../claimQr';
import { KIND_WORDS } from '../deviceWords';
import { QrScanner } from '../pair/QrScanner';
import { gatewaysOf } from '../progress';
import type { StepProps, Wizard } from '../useWizard';
import { Choices } from '../Choices';
import styles from '../Wizard.module.css';

/** Waiting this long for a first message brings up what to check [D]: long enough not to alarm anyone while a device starts. */
const TROUBLESHOOT_AFTER_S = 90;

/** One device a place needs. */
interface Slot {
  key: string;
  kind: DeviceKind;
  /** null: the home itself (the gateway). */
  apartment: ApartmentView | null;
  optional: boolean;
  device: DeviceView | null;
}

type SlotState = 'empty' | 'waiting' | 'online' | 'offline';

function slotState(d: DeviceView | null): SlotState {
  if (!d) return 'empty';
  if (d.online) return 'online';
  return d.lastSeenAt ? 'offline' : 'waiting';
}

function slotsOf(w: Wizard): { home: Slot[]; apartments: { a: ApartmentView; slots: Slot[] }[] } {
  const gw = gatewaysOf(w.site, w.devices)[0] ?? null;
  const home: Slot[] = [
    { key: 'home Gateway', kind: 'Gateway', apartment: null, optional: false, device: gw },
  ];
  const apartments = w.apartments.map((a) => ({
    a,
    slots: (['Robot', 'RoomNode', 'Pendant'] as const).map((kind) => ({
      key: `${a.id} ${kind}`,
      kind,
      apartment: a,
      optional: kind === 'Pendant',
      device: a.devices.find((d) => d.kind === kind && d.state !== 'Retired') ?? null,
    })),
  }));
  return { home, apartments };
}

/** The claim API's refusals, in words a manager can act on (vigil-cloud api.rs claim_device). */
function claimWords(e: ApiError): string | null {
  switch (e.status) {
    case 404:
      return 'No Vigil device has this serial. Check the serial on the sticker, letter by letter.';
    case 403:
      return 'This code does not match the device. Check the code under the QR code on its sticker. After five wrong codes the device locks, for safety.';
    case 409:
      return 'This device is already paired with an organisation. If it came from another home, it has to be released there first.';
    case 429:
      return 'This device is locked after too many wrong codes. Contact the company that supplied it.';
    case 400:
      if (/gateway belongs to the site/i.test(e.message))
        return 'This sticker is the gateway’s, which belongs to the whole home. Use “Connect the gateway” at the top.';
      if (/belong to an apartment/i.test(e.message))
        return 'This device belongs in an apartment, not the whole home. Pick its apartment below.';
      return null;
    default:
      return null;
  }
}

function useNow(active: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!active) return;
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, [active]);
  return now;
}

function elapsed(fromIso: string, now: number): string {
  const s = Math.max(0, Math.round((now - Date.parse(fromIso)) / 1000));
  // Non-breaking spaces: a number never wraps away from its unit.
  return s < 60 ? `${s}\u00a0s` : `${Math.floor(s / 60)}\u00a0min ${s % 60}\u00a0s`;
}

export function DevicesStep({ w, next }: StepProps) {
  const [params, setParams] = useSearchParams();
  const { home, apartments } = useMemo(() => slotsOf(w), [w]);
  const all = useMemo(() => [...home, ...apartments.flatMap((x) => x.slots)], [home, apartments]);
  const [selected, setSelected] = useState<string | null>(null);
  // A pairing link opened from a phone's camera (or the /pair page) arrives with the sticker's contents.
  const linked = useMemo(() => labelFromParams(params), [params]);
  const forgetLink = () => {
    const p = new URLSearchParams(params);
    ['serial', 'code', 'kind'].forEach((k) => p.delete(k));
    setParams(p, { replace: true });
  };
  const waiting = all.some((s) => slotState(s.device) === 'waiting');
  const now = useNow(waiting);
  const slot = all.find((s) => s.key === selected) ?? null;
  const required = all.filter((s) => !s.optional);
  const done = required.filter((s) => s.device?.lastSeenAt).length;
  const nextEmpty = required.find((s) => !s.device);
  if (!w.site) return <p className={styles.note}>Create the home first (step 1).</p>;
  return (
    <div className={styles.task}>
      <p className={styles.stepEyebrow}>Step 2 of 7</p>
      <h2 className={styles.heading}>Connect the devices</h2>
      <p className={styles.lead}>
        Every Vigil device has a sticker with a QR code. Scan it with this phone or laptop and the
        device joins {w.site.name}. Start with the gateway: the others reach the internet through
        it.
      </p>
      <p className={styles.muted}>
        On a phone you can also point the phone’s own camera at the sticker and tap the link it
        shows.
      </p>
      {w.act.error ? <p className={styles.error}>{w.act.error}</p> : null}
      {linked && w.admin ? <LinkedPairing w={w} label={linked} onDone={forgetLink} /> : null}
      {slot && w.admin ? (
        <Pairing
          key={slot.key}
          w={w}
          slot={slot}
          now={now}
          onClose={() => setSelected(null)}
          onNext={() => setSelected(nextEmpty?.key ?? null)}
        />
      ) : null}
      <Place
        title={`${w.site.name}: the whole home`}
        slots={home}
        now={now}
        selected={selected}
        onPick={w.admin ? setSelected : null}
      />
      {apartments.map(({ a, slots }) => (
        <Place
          key={a.id}
          title={a.label}
          slots={slots}
          now={now}
          selected={selected}
          onPick={w.admin ? setSelected : null}
        />
      ))}
      {!w.admin ? (
        <p className={styles.note}>Only the organisation’s manager can pair devices.</p>
      ) : null}
      <div className={styles.actions}>
        <button type="button" className={styles.primary} onClick={next} disabled={done === 0}>
          {done === required.length
            ? 'Done: on to mapping'
            : `${done} of ${required.length} connected: carry on`}
          <Icon name="arrowRight" size={16} />
        </button>
      </div>
    </div>
  );
}

function Place({
  title,
  slots,
  now,
  selected,
  onPick,
}: {
  title: string;
  slots: readonly Slot[];
  now: number;
  selected: string | null;
  onPick: ((key: string) => void) | null;
}) {
  return (
    <section className={styles.place}>
      <h3 className={styles.placeName}>{title}</h3>
      <div className={styles.slots}>
        {slots.map((s) => (
          <SlotCard key={s.key} slot={s} now={now} selected={selected === s.key} onPick={onPick} />
        ))}
      </div>
    </section>
  );
}

function SlotCard({
  slot,
  now,
  selected,
  onPick,
}: {
  slot: Slot;
  now: number;
  selected: boolean;
  onPick: ((key: string) => void) | null;
}) {
  const k = KIND_WORDS[slot.kind];
  const st = slotState(slot.device);
  const d = slot.device;
  return (
    <div className={styles.slot} data-state={st} data-selected={selected || undefined}>
      <div className={styles.slotHead}>
        <Icon name={k.icon} size={20} />
        {k.name}
        {slot.optional ? <span className={styles.hint}>optional</span> : null}
      </div>
      <span className={styles.slotState}>
        {st === 'empty' ? (
          k.what
        ) : st === 'online' ? (
          <>
            <span className={styles.dot} /> Connected · {d?.serial}
          </>
        ) : st === 'offline' ? (
          `Paired · ${d?.serial} · not heard from since ${new Date(d?.lastSeenAt ?? 0).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}`
        ) : (
          <>
            <span className={styles.pulse} /> Waiting for {d?.serial} to come online ·{' '}
            {elapsed(d?.claimedAt ?? new Date(now).toISOString(), now)}
          </>
        )}
      </span>
      {st === 'empty' && onPick ? (
        <button type="button" className={styles.slotButton} onClick={() => onPick(slot.key)}>
          <Icon name="qr" size={16} />
          {slot.kind === 'Gateway' ? 'Connect the gateway' : `Connect the ${k.name.toLowerCase()}`}
        </button>
      ) : null}
      {(st === 'waiting' || st === 'offline') && onPick ? (
        <button type="button" className={styles.slotButton} onClick={() => onPick(slot.key)}>
          What to check
        </button>
      ) : null}
    </div>
  );
}

/** Pairing one slot: scan or type, then watch the device come online. */
function Pairing({
  w,
  slot,
  now,
  onClose,
  onNext,
}: {
  w: Wizard;
  slot: Slot;
  now: number;
  onClose: () => void;
  onNext: () => void;
}) {
  const k = KIND_WORDS[slot.kind];
  const [mode, setMode] = useState<'choose' | 'scan' | 'type'>('choose');
  const place = slot.apartment ? slot.apartment.label : (w.site?.name ?? 'the home');
  const claim = async (label: ClaimLabel) => {
    if (!w.site) return;
    await w.act.run<DeviceView>(
      '/devices/claim',
      {
        serial: label.serial,
        claimCode: label.code,
        siteId: w.site.id,
        apartmentId: slot.apartment?.id ?? null,
      },
      claimWords,
    );
    setMode('choose');
  };
  const st = slotState(slot.device);
  return (
    <section className={styles.panel} aria-live="polite">
      <div className={styles.panelHead}>
        <h3 className={styles.panelTitle}>
          <Icon name={k.icon} size={20} /> {k.name} for {place}
        </h3>
        <button type="button" className={`${styles.secondary} ${styles.small}`} onClick={onClose}>
          Close
        </button>
      </div>
      {st === 'empty' ? (
        mode === 'scan' ? (
          <QrScanner onLabel={(l) => void claim(l)} onClose={() => setMode('choose')} />
        ) : mode === 'type' ? (
          <TypeCode
            busy={w.act.busy}
            onSubmit={(l) => void claim(l)}
            onCancel={() => setMode('choose')}
          />
        ) : (
          <>
            <p className={styles.body}>
              Find the sticker with the QR code on the {k.name.toLowerCase()} or on its box.
            </p>
            <div className={styles.actions}>
              <button type="button" className={styles.primary} onClick={() => setMode('scan')}>
                <Icon name="qr" size={18} />
                Scan the sticker
              </button>
              <button type="button" className={styles.secondary} onClick={() => setMode('type')}>
                Type the code instead
              </button>
            </div>
          </>
        )
      ) : st === 'online' ? (
        <>
          <p className={styles.ok}>
            <Icon name="check" size={16} /> {k.name} connected. {slot.device?.serial} is talking to
            Vigil Cloud{slot.kind === 'Gateway' ? '' : ' through the gateway'}.
          </p>
          <div className={styles.actions}>
            <button type="button" className={styles.primary} onClick={onNext}>
              Next device
              <Icon name="arrowRight" size={16} />
            </button>
          </div>
        </>
      ) : (
        <Waiting slot={slot} now={now} />
      )}
    </section>
  );
}

function Waiting({ slot, now }: { slot: Slot; now: number }) {
  const d = slot.device;
  const k = KIND_WORDS[slot.kind];
  const waited = d ? (now - Date.parse(d.claimedAt)) / 1000 : 0;
  const neverHeard = !d?.lastSeenAt;
  return (
    <>
      <p className={styles.body}>
        <span className={styles.pulse} />{' '}
        {neverHeard
          ? `${d?.serial} is paired with ${slot.apartment?.label ?? 'the home'}. Switch it on; this page shows “connected” as soon as it is heard from.`
          : `${d?.serial} was connected but has not been heard from for a while.`}
      </p>
      {waited > TROUBLESHOOT_AFTER_S || !neverHeard ? (
        <div className={styles.note}>
          <strong>What to check</strong>
          <ul>
            {slot.kind === 'Gateway' ? (
              <>
                <li>It has power and is connected to the home’s internet.</li>
              </>
            ) : (
              <>
                <li>
                  The gateway shows “Connected” at the top of this page: the {k.name.toLowerCase()}{' '}
                  reaches Vigil Cloud through it.
                </li>
                <li>
                  It has power{slot.kind === 'Robot' ? ': the robot sits on its charging dock' : ''}
                  .
                </li>
              </>
            )}
            <li>
              Still not connected after a few minutes? Note the serial on the sticker ({d?.serial})
              and contact the company that supplied it.
            </li>
          </ul>
        </div>
      ) : null}
    </>
  );
}

function TypeCode({
  busy,
  onSubmit,
  onCancel,
}: {
  busy: boolean;
  onSubmit: (l: ClaimLabel) => void;
  onCancel: () => void;
}) {
  const [serial, setSerial] = useState('');
  const [code, setCode] = useState('');
  const submit = (e: FormEvent) => {
    e.preventDefault();
    onSubmit({ serial: serial.trim().toUpperCase(), code: code.trim(), kind: null });
  };
  return (
    <form className={styles.form} onSubmit={submit}>
      <div className={styles.inputRow}>
        <label className={styles.field}>
          Serial
          <span className={styles.hint}>On the sticker, next to “Serial”</span>
          <input
            className={styles.input}
            value={serial}
            onChange={(e) => setSerial(e.target.value.toUpperCase())}
            autoCapitalize="characters"
            autoComplete="off"
            spellCheck={false}
            required
          />
        </label>
        <label className={styles.field}>
          Pairing code
          <span className={styles.hint}>Under the QR code</span>
          <input
            className={styles.input}
            value={code}
            onChange={(e) => setCode(e.target.value)}
            autoCapitalize="characters"
            autoComplete="off"
            spellCheck={false}
            required
          />
        </label>
      </div>
      <div className={styles.actions}>
        <button type="submit" className={styles.primary} disabled={busy}>
          Pair this device
        </button>
        <button type="button" className={styles.secondary} onClick={onCancel}>
          Back
        </button>
      </div>
    </form>
  );
}

/** A sticker opened as a link: say what it is and ask where it goes (a gateway goes to the home). */
function LinkedPairing({ w, label, onDone }: { w: Wizard; label: ClaimLabel; onDone: () => void }) {
  const kind = label.kind;
  const words = kind ? KIND_WORDS[kind].name : 'Device';
  const free = w.apartments.filter((a) => !kind || !a.devices.some((d) => d.kind === kind));
  const [apt, setApt] = useState<string | null>(null);
  const pair = async (apartmentId: string | null) => {
    if (!w.site) return;
    const ok = await w.act.run<DeviceView>(
      '/devices/claim',
      { serial: label.serial, claimCode: label.code, siteId: w.site.id, apartmentId },
      claimWords,
    );
    if (ok) onDone();
  };
  return (
    <section className={styles.panel}>
      <h3 className={styles.panelTitle}>
        {kind ? <Icon name={KIND_WORDS[kind].icon} size={20} /> : null} {words} {label.serial}, from
        its sticker
      </h3>
      {kind === 'Gateway' ? (
        <div className={styles.actions}>
          <button
            type="button"
            className={styles.primary}
            disabled={w.act.busy}
            onClick={() => void pair(null)}
          >
            Pair it with {w.site?.name}
          </button>
          <button type="button" className={styles.secondary} onClick={onDone}>
            Not now
          </button>
        </div>
      ) : (
        <>
          <p className={styles.body}>Which apartment is it for?</p>
          <Choices
            label="Apartment"
            options={(free.length ? free : w.apartments).map((a) => ({
              value: a.id,
              label: a.label,
            }))}
            value={apt}
            onChange={setApt}
          />
          <div className={styles.actions}>
            <button
              type="button"
              className={styles.primary}
              disabled={w.act.busy || apt === null}
              onClick={() => void pair(apt)}
            >
              Pair it
            </button>
            {kind === null ? (
              <button
                type="button"
                className={styles.secondary}
                disabled={w.act.busy}
                onClick={() => void pair(null)}
              >
                It is the gateway
              </button>
            ) : null}
            <button type="button" className={styles.secondary} onClick={onDone}>
              Not now
            </button>
          </div>
        </>
      )}
    </section>
  );
}
