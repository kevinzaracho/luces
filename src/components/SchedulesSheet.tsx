import { AnimatePresence, motion } from 'motion/react';
import { AlarmClock, ArrowLeft, Check, Clock3, FlaskConical, Moon, Plus, Power, Sun, SunMedium, Sunrise, Sunset, Trash2, TriangleAlert } from 'lucide-react';
import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { api } from '../api.ts';
import { kelvin, whiteColour } from '../lib/light.ts';
import { WHITE_SCENES } from '../lib/scenes.ts';
import {
  clock, DAY_PRESETS, daysLabel, FADES, lightsLabel, lookLabel, newDraft, offsetLabel, safeZone, sameDays, toDraft, WEEK, whenLabel,
} from '../lib/schedules.ts';
import type { DaylightStatus, LightSnapshot, Schedule, ScheduleDraft, SchedulesStatus } from '../types.ts';
import { Field, Segmented, Sheet, Slider, Toggle } from './ui.tsx';

type Editing = { id?: string; draft: ScheduleDraft };

export function SchedulesSheet({
  open,
  onClose,
  status,
  lights,
  daylight,
}: {
  open: boolean;
  onClose: () => void;
  status: SchedulesStatus;
  lights: LightSnapshot[];
  daylight: DaylightStatus;
}) {
  const [editing, setEditing] = useState<Editing | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const tz = safeZone(status.timezone);

  useEffect(() => {
    if (!open) return;
    setNow(Date.now());
    const t = setInterval(() => setNow(Date.now()), 30_000);
    return () => clearInterval(t);
  }, [open]);

  const close = () => {
    onClose();
    setTimeout(() => setEditing(null), 250);
  };

  return (
    <Sheet open={open} onClose={close} title={editing ? (editing.id ? 'Editar horario' : 'Nuevo horario') : 'Horarios'}>
      {editing ? (
        <Editor
          key={editing.id ?? 'nuevo'}
          editing={editing}
          lights={lights}
          daylight={daylight}
          tz={tz}
          onDone={() => setEditing(null)}
        />
      ) : (
        <List
          status={status}
          lights={lights}
          daylight={daylight}
          tz={tz}
          now={now}
          onEdit={(s) => setEditing({ id: s.id, draft: toDraft(s) })}
          onNew={() => setEditing({ draft: newDraft(Date.now(), tz) })}
        />
      )}
    </Sheet>
  );
}

// ---------------------------------------------------------------------------
// Lista
// ---------------------------------------------------------------------------

function List({
  status,
  lights,
  daylight,
  tz,
  now,
  onEdit,
  onNew,
}: {
  status: SchedulesStatus;
  lights: LightSnapshot[];
  daylight: DaylightStatus;
  tz?: string;
  now: number;
  onEdit: (s: Schedule) => void;
  onNew: () => void;
}) {
  const list = status.schedules;
  const [err, setErr] = useState<string | null>(null);

  if (!list.length) {
    return (
      <div className="flex flex-col items-center px-2 pb-2 pt-4 text-center">
        <div className="mb-5 grid h-20 w-20 place-items-center rounded-full bg-amber/15 text-amber">
          <AlarmClock size={36} strokeWidth={2.2} />
        </div>
        <p className="font-display text-[21px] font-bold leading-tight">Que se prendan y se apaguen solas</p>
        <p className="mt-2 max-w-[34ch] text-[15px] leading-relaxed text-muted">
          A una hora fija o con el sol, los días que quieras. Pueden prender de a poco, como un amanecer, o bajar hasta apagarse.
        </p>
        <button
          onClick={onNew}
          className="mt-6 flex w-full items-center justify-center gap-2 rounded-2xl bg-amber px-6 py-4 text-[17px] font-bold text-amber-ink transition-transform active:scale-[0.98]"
        >
          <Plus size={20} strokeWidth={2.6} /> Nuevo horario
        </button>
        <SleepNote />
      </div>
    );
  }

  return (
    <div>
      <div className="flex flex-col gap-2.5">
        <AnimatePresence initial={false}>
          {[...list]
            .sort((a, b) => sortKey(a, daylight, tz) - sortKey(b, daylight, tz))
            .map((s) => (
              <motion.div key={s.id} layout initial={{ opacity: 0, y: 8 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, scale: 0.97 }}>
                <Row
                  s={s}
                  lights={lights}
                  daylight={daylight}
                  tz={tz}
                  now={now}
                  onEdit={() => onEdit(s)}
                  onToggle={async (enabled) => {
                    try {
                      await api.scheduleUpdate(s.id, { enabled });
                      setErr(null);
                    } catch (e) {
                      setErr((e as Error).message);
                    }
                  }}
                />
              </motion.div>
            ))}
        </AnimatePresence>
      </div>
      {err && <p className="mt-3 text-[13px] text-danger">{err}</p>}
      <button
        onClick={onNew}
        className="mt-4 flex w-full items-center justify-center gap-2 rounded-2xl border border-dashed border-line-strong px-6 py-3.5 text-[16px] font-semibold text-ink-2 transition-colors hover:bg-surface-2"
      >
        <Plus size={18} strokeWidth={2.6} /> Nuevo horario
      </button>
      <SleepNote />
    </div>
  );
}

/** Para ordenar por hora del día (los del sol, por la hora de hoy). */
function sortKey(s: Schedule, daylight: DaylightStatus, tz?: string): number {
  if (s.trigger === 'time') {
    const [h, m] = s.time.split(':').map(Number);
    return h * 60 + m;
  }
  const base = s.trigger === 'sunrise' ? daylight.sun?.sunrise : daylight.sun?.sunset;
  if (base == null) return s.trigger === 'sunrise' ? 6 * 60 : 19 * 60;
  const [h, m] = clock(base + s.offsetMin * 60_000, tz).split(':').map(Number);
  return h * 60 + m;
}

/** La hora que se muestra grande: la fija, o la del sol (la próxima vez, o la de hoy). */
function bigTime(s: Schedule, daylight: DaylightStatus, tz?: string): string {
  if (s.trigger === 'time') return s.time;
  if (s.next != null) return clock(s.next, tz);
  const base = s.trigger === 'sunrise' ? daylight.sun?.sunrise : daylight.sun?.sunset;
  return base != null ? clock(base + s.offsetMin * 60_000, tz) : '—';
}

function Row({
  s,
  lights,
  daylight,
  tz,
  now,
  onEdit,
  onToggle,
}: {
  s: Schedule;
  lights: LightSnapshot[];
  daylight: DaylightStatus;
  tz?: string;
  now: number;
  onEdit: () => void;
  onToggle: (enabled: boolean) => void;
}) {
  const on = s.action === 'on';
  const Icon = s.trigger === 'sunrise' ? Sunrise : s.trigger === 'sunset' ? Sunset : on ? Sun : Moon;
  const swatch = on ? (s.look === 'white' ? whiteColour(s.temperature) : 'var(--amber)') : 'var(--cool)';
  const failed = s.last && !s.last.ok && s.last.at > s.armedAt;

  return (
    <div
      className={`relative flex items-stretch gap-1 overflow-hidden rounded-3xl border border-line bg-surface-2 transition-opacity ${s.enabled ? '' : 'opacity-55'}`}
    >
      <button onClick={onEdit} className="flex min-w-0 flex-1 items-start gap-3.5 p-4 text-left">
        <span
          className="mt-0.5 grid h-11 w-11 shrink-0 place-items-center rounded-2xl"
          style={{ background: `color-mix(in oklab, ${swatch} 18%, transparent)`, color: swatch }}
        >
          <Icon size={21} strokeWidth={2.3} />
        </span>
        <span className="min-w-0 flex-1">
          <span className="flex flex-wrap items-baseline gap-x-2">
            <span className="num font-display text-[30px] font-extrabold leading-none tracking-tight">{bigTime(s, daylight, tz)}</span>
            {s.trigger !== 'time' && (
              <span className="text-[13px] font-semibold text-muted">
                {s.trigger === 'sunrise' ? 'amanecer' : 'atardecer'}
                {s.offsetMin ? `, ${offsetLabel(s.offsetMin)}` : ''}
              </span>
            )}
          </span>
          <span className="mt-1.5 block text-[15px] font-semibold text-ink">
            {on ? 'Prender' : 'Apagar'}
            <span className="font-normal text-ink-2">
              {on ? ` ${lookLabel(s)}` : ''}
              {s.fadeMin > 0 ? ` · de a poco (${s.fadeMin} min)` : ''}
            </span>
          </span>
          <span className="mt-0.5 block truncate text-[13px] text-muted">
            {lightsLabel(s.lights, lights)} · {daysLabel(s.days)}
          </span>
          {failed ? (
            <span className="mt-2 flex items-start gap-1.5 text-[12px] leading-snug text-warn">
              <TriangleAlert size={13} className="mt-px shrink-0" /> {s.last!.note}
            </span>
          ) : s.enabled && s.next != null ? (
            <span className="mt-2 flex items-center gap-1.5 text-[12px] text-ink-2">
              <Clock3 size={12} className="text-muted" /> Próxima: {whenLabel(s.next, now, tz)}
            </span>
          ) : !s.enabled && s.last?.ok && s.days.length === 0 ? (
            <span className="mt-2 flex items-center gap-1.5 text-[12px] text-muted">
              <Check size={12} /> Ya corrió · {s.last.note}
            </span>
          ) : null}
        </span>
      </button>
      <div className="flex items-start pr-4 pt-5">
        <Toggle checked={s.enabled} onChange={onToggle} />
      </div>
    </div>
  );
}

function SleepNote() {
  return (
    <p className="mt-5 text-[12px] leading-relaxed text-muted">
      Los corre el server de la Mac. Si está dormida a esa hora, los hace apenas se despierte (hasta 15 min tarde); si no, se saltean y
      te avisa acá.
    </p>
  );
}

// ---------------------------------------------------------------------------
// Editor
// ---------------------------------------------------------------------------

const LOOKS: { id: string; label: string; icon: ReactNode; swatch?: string }[] = [
  { id: 'keep', label: 'Como estaba', icon: <Power size={15} /> },
  { id: 'natural', label: 'Luz natural', icon: <SunMedium size={15} /> },
  ...WHITE_SCENES.map((s) => ({ id: s.id, label: s.name, icon: <s.icon size={15} />, swatch: s.swatch })),
  { id: 'custom', label: 'A medida', icon: null },
];

function lookId(d: ScheduleDraft): string {
  if (d.look !== 'white') return d.look;
  return WHITE_SCENES.find((s) => s.brightness === d.brightness && s.temperature === d.temperature)?.id ?? 'custom';
}

function Editor({
  editing,
  lights,
  daylight,
  tz,
  onDone,
}: {
  editing: Editing;
  lights: LightSnapshot[];
  daylight: DaylightStatus;
  tz?: string;
  onDone: () => void;
}) {
  const [d, setD] = useState<ScheduleDraft>(editing.draft);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [tried, setTried] = useState<{ ok: boolean; note: string } | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const patch = (p: Partial<ScheduleDraft>) => setD((prev) => ({ ...prev, ...p }));
  const on = d.action === 'on';
  const look = lookId(d);

  useEffect(() => {
    if (!tried) return;
    const t = setTimeout(() => setTried(null), 5000);
    return () => clearTimeout(t);
  }, [tried]);

  const sunBase = d.trigger === 'sunrise' ? daylight.sun?.sunrise : d.trigger === 'sunset' ? daylight.sun?.sunset : null;
  const sorted = useMemo(() => [...lights].sort((a, b) => a.name.localeCompare(b.name)), [lights]);

  const toggleLight = (id: string) => {
    let next = d.lights.includes(id) ? d.lights.filter((x) => x !== id) : [...d.lights, id];
    if (!d.lights.length) next = [id]; // estaban "todas": tocar una es quedarse con esa
    if (next.length === lights.length) next = [];
    patch({ lights: next });
  };

  const save = async () => {
    setBusy(true);
    setErr(null);
    // Como una alarma del celu: si lo editás es porque lo querés usar, así que queda activo.
    const draft = { ...d, enabled: true };
    try {
      if (editing.id) await api.scheduleUpdate(editing.id, draft);
      else await api.scheduleCreate(draft);
      onDone();
    } catch (e) {
      setErr((e as Error).message);
      setBusy(false);
    }
  };

  const tryNow = async () => {
    setTried(null);
    try {
      setTried(await api.scheduleTry(d));
    } catch (e) {
      setTried({ ok: false, note: (e as Error).message });
    }
  };

  const remove = async () => {
    if (!editing.id) return;
    if (!confirmDelete) {
      setConfirmDelete(true);
      return;
    }
    setBusy(true);
    try {
      await api.scheduleDelete(editing.id);
      onDone();
    } catch (e) {
      setErr((e as Error).message);
      setBusy(false);
    }
  };

  return (
    <div>
      <button onClick={onDone} className="-mt-2 mb-5 flex items-center gap-1.5 text-[14px] font-semibold text-muted hover:text-ink">
        <ArrowLeft size={16} /> Horarios
      </button>

      <div className="mb-6 grid grid-cols-2 gap-2">
        {(['on', 'off'] as const).map((a) => {
          const active = d.action === a;
          return (
            <button
              key={a}
              onClick={() => patch({ action: a })}
              aria-pressed={active}
              className={`flex items-center justify-center gap-2 rounded-2xl px-4 py-3.5 text-[17px] font-bold transition-all ${
                active ? (a === 'on' ? 'bg-amber text-amber-ink' : 'bg-surface-3 text-ink ring-2 ring-line-strong') : 'bg-surface-2 text-muted hover:text-ink-2'
              }`}
            >
              {a === 'on' ? <Sun size={19} strokeWidth={2.4} /> : <Moon size={19} strokeWidth={2.4} />}
              {a === 'on' ? 'Prender' : 'Apagar'}
            </button>
          );
        })}
      </div>

      <Field label="Cuándo">
        <Segmented
          value={d.trigger}
          options={[
            { value: 'time', label: 'A una hora' },
            { value: 'sunrise', label: 'Amanecer' },
            { value: 'sunset', label: 'Atardecer' },
          ]}
          onChange={(trigger) => patch({ trigger })}
        />
        {d.trigger === 'time' ? (
          // La hora grande siempre en 24 h; encima, invisible, el selector nativo (en el celu
          // abre la ruedita; en la compu se puede tipear o abrir la lista).
          <label className="relative mt-3 flex cursor-pointer items-center justify-center gap-3 rounded-2xl bg-surface-2 px-5 py-3 transition-colors hover:bg-surface-3 has-[:focus-visible]:ring-2 has-[:focus-visible]:ring-amber">
            <span className="num font-display text-[52px] font-extrabold leading-none tracking-tight">{d.time}</span>
            <Clock3 size={20} className="text-muted" />
            <input
              type="time"
              aria-label="Hora"
              value={d.time}
              required
              onClick={(e) => {
                try {
                  e.currentTarget.showPicker?.();
                } catch {
                  /* sin showPicker: alcanza con el foco */
                }
              }}
              onChange={(e) => e.target.value && patch({ time: e.target.value })}
              className="absolute inset-0 h-full w-full cursor-pointer opacity-0"
            />
          </label>
        ) : (
          <div className="mt-4">
            <Slider
              label={d.trigger === 'sunrise' ? 'Respecto del amanecer' : 'Respecto del atardecer'}
              value={Math.round(((d.offsetMin + 120) / 240) * 100)}
              display={offsetLabel(d.offsetMin)}
              gradient={
                d.trigger === 'sunrise'
                  ? 'linear-gradient(90deg,#2a2550,#ff9a5a 50%,#ffe2b8)'
                  : 'linear-gradient(90deg,#ffe2b8,#ff7a3c 50%,#2a2550)'
              }
              onChange={(p) => patch({ offsetMin: Math.round(((p / 100) * 240 - 120) / 5) * 5 })}
            />
            <p className="mt-2 text-[13px] text-muted">
              {sunBase != null ? (
                <>
                  Hoy el sol {d.trigger === 'sunrise' ? 'sale' : 'se pone'} a las <span className="num text-ink-2">{clock(sunBase, tz)}</span>
                  {d.offsetMin !== 0 && (
                    <>
                      : sería a las <span className="num font-semibold text-ink">{clock(sunBase + d.offsetMin * 60_000, tz)}</span>
                    </>
                  )}
                  . Se acomoda solo cada día.
                </>
              ) : (
                'Sigue la hora del sol de cada día (según la ciudad de Luz natural).'
              )}
            </p>
          </div>
        )}
      </Field>

      <Field label="Días">
        <div className="flex justify-between gap-1.5">
          {WEEK.map((w) => {
            const active = d.days.includes(w.d);
            return (
              <button
                key={w.d}
                aria-label={w.name}
                aria-pressed={active}
                onClick={() => patch({ days: active ? d.days.filter((x) => x !== w.d) : [...d.days, w.d].sort() })}
                className={`grid aspect-square w-full max-w-11 place-items-center rounded-full text-[15px] font-bold transition-colors ${
                  active ? 'bg-amber text-amber-ink' : 'bg-surface-2 text-muted hover:text-ink-2'
                }`}
              >
                {w.letter}
              </button>
            );
          })}
        </div>
        <div className="mt-3 flex flex-wrap gap-1.5">
          {DAY_PRESETS.map((p) => (
            <Pill key={p.label} active={sameDays(p.days, d.days)} onClick={() => patch({ days: p.days })}>
              {p.label}
            </Pill>
          ))}
        </div>
        {d.days.length === 0 && <p className="mt-2 text-[13px] text-muted">Corre la próxima vez que toque y después se desactiva.</p>}
      </Field>

      <Field label="Luces">
        <div className="flex flex-wrap gap-1.5">
          <Pill active={!d.lights.length} onClick={() => patch({ lights: [] })}>
            Todas
          </Pill>
          {sorted.map((l) => (
            <Pill key={l.id} active={d.lights.includes(l.id)} onClick={() => toggleLight(l.id)}>
              {l.name}
              {!l.online && <span className="ml-1 text-[11px] font-normal opacity-70">(sin conexión)</span>}
            </Pill>
          ))}
        </div>
      </Field>

      <AnimatePresence initial={false}>
        {on && (
          <motion.div initial={{ height: 0, opacity: 0 }} animate={{ height: 'auto', opacity: 1 }} exit={{ height: 0, opacity: 0 }} className="overflow-hidden">
            <Field label="Cómo">
              <div className="flex flex-wrap gap-1.5">
                {LOOKS.map((l) => (
                  <Pill
                    key={l.id}
                    active={look === l.id}
                    swatch={l.swatch}
                    onClick={() => {
                      if (l.id === 'keep' || l.id === 'natural') patch({ look: l.id });
                      else if (l.id === 'custom') patch({ look: 'white' });
                      else {
                        const s = WHITE_SCENES.find((w) => w.id === l.id)!;
                        patch({ look: 'white', brightness: s.brightness, temperature: s.temperature });
                      }
                    }}
                  >
                    {l.icon}
                    {l.label}
                  </Pill>
                ))}
              </div>
              {d.look === 'white' && (
                <div className="mt-4 flex flex-col gap-4 rounded-2xl bg-surface-2 p-4">
                  <Slider
                    label="Brillo"
                    value={d.brightness}
                    gradient="linear-gradient(90deg, var(--surface-3), #fff2dc)"
                    onChange={(p) => patch({ brightness: Math.max(1, p) })}
                  />
                  <Slider
                    label="Temperatura"
                    value={d.temperature}
                    display={`${kelvin(d.temperature)} K`}
                    gradient="linear-gradient(90deg,#ffb257,#fff4e0 50%,#c8deff)"
                    onChange={(temperature) => patch({ temperature })}
                  />
                </div>
              )}
              <p className="mt-2 text-[13px] leading-snug text-muted">
                {d.look === 'natural'
                  ? daylight.running
                    ? 'Prende con el color del cielo de ese momento.'
                    : 'Activa Luz natural y prende con el color del cielo de ese momento.'
                  : daylight.running && d.look === 'white'
                    ? 'Ojo: Luz natural está activa, así que el color lo va a poner el sol.'
                    : d.look === 'keep'
                      ? 'Prende con el último brillo y color que tenía.'
                      : null}
              </p>
            </Field>
          </motion.div>
        )}
      </AnimatePresence>

      <Field
        label={on ? 'Amanecer gradual' : 'Apagado gradual'}
        hint={
          d.fadeMin > 0
            ? on
              ? `Arranca al mínimo y cálida, y sube durante ${d.fadeMin} min. Si la tocás mientras tanto, se queda como la dejaste.`
              : `Baja durante ${d.fadeMin} min hasta apagarse. La próxima vez que la prendas vuelve con su brillo de siempre.`
            : undefined
        }
      >
        <div className="grid grid-cols-5 gap-1.5">
          {FADES.map((f) => (
            <button
              key={f.min}
              onClick={() => patch({ fadeMin: f.min })}
              className={`rounded-xl px-1 py-2.5 text-[13px] font-semibold transition-colors ${
                d.fadeMin === f.min ? 'bg-amber text-amber-ink' : 'bg-surface-2 text-ink-2 hover:bg-surface-3'
              }`}
            >
              {f.label}
            </button>
          ))}
        </div>
      </Field>

      {/* Pegado abajo, tapando también el padding del panel para que no asome contenido. */}
      <div className="sticky bottom-[calc(-1.5rem-env(safe-area-inset-bottom))] -mx-6 -mb-[calc(1.5rem+env(safe-area-inset-bottom))] mt-6 border-t border-line px-6 pb-[calc(1.5rem+env(safe-area-inset-bottom))] pt-4 [background:color-mix(in_oklab,var(--surface)_97%,var(--bg))]">
        <AnimatePresence>
          {tried && (
            <motion.p
              initial={{ opacity: 0, y: 6 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0 }}
              className={`mb-3 flex items-center gap-2 rounded-xl px-3.5 py-2.5 text-[14px] font-semibold ${tried.ok ? 'bg-good/15 text-good' : 'bg-danger/15 text-danger'}`}
            >
              {tried.ok ? <Check size={16} /> : <TriangleAlert size={16} />} {tried.note}
            </motion.p>
          )}
        </AnimatePresence>
        {err && <p className="mb-3 text-[13px] text-danger">{err}</p>}
        <div className="flex gap-2">
          {editing.id && (
            <button
              onClick={remove}
              onBlur={() => setConfirmDelete(false)}
              disabled={busy}
              aria-label={confirmDelete ? 'Confirmar: borrar horario' : 'Borrar horario'}
              title="Borrar horario"
              className={`flex shrink-0 items-center justify-center gap-2 rounded-2xl py-3.5 text-[15px] font-semibold transition-all disabled:opacity-40 ${
                confirmDelete ? 'bg-danger px-4 text-white' : 'w-[52px] bg-surface-2 text-danger hover:bg-danger/10'
              }`}
            >
              <Trash2 size={17} /> {confirmDelete && '¿Borrar?'}
            </button>
          )}
          <button
            onClick={tryNow}
            disabled={busy}
            aria-label="Probar ahora"
            title="Hace ahora lo que dice este horario, para ver cómo queda"
            className="flex shrink-0 items-center gap-2 rounded-2xl bg-surface-2 px-4 py-3.5 text-[15px] font-semibold text-ink-2 transition-colors hover:bg-surface-3 disabled:opacity-40"
          >
            <FlaskConical size={17} /> Probar
          </button>
          <button
            onClick={save}
            disabled={busy}
            className="flex flex-1 items-center justify-center gap-2 rounded-2xl bg-amber px-5 py-3.5 text-[17px] font-bold text-amber-ink transition-transform active:scale-[0.98] disabled:opacity-50"
          >
            <Check size={19} strokeWidth={2.8} /> Guardar
          </button>
        </div>
      </div>
    </div>
  );
}

function Pill({ active, onClick, children, swatch }: { active: boolean; onClick: () => void; children: ReactNode; swatch?: string }) {
  return (
    <button
      type="button"
      aria-pressed={active}
      onClick={onClick}
      className={`flex items-center gap-1.5 rounded-full border px-3.5 py-2 text-[14px] font-semibold transition-colors ${
        active ? 'border-transparent bg-amber text-amber-ink' : 'border-line bg-surface-2 text-ink-2 hover:bg-surface-3'
      }`}
    >
      {swatch && <span className={`h-3 w-3 rounded-full ring-1 ${active ? 'ring-amber-ink/45' : 'ring-black/10'}`} style={{ background: swatch }} />}
      {children}
    </button>
  );
}
