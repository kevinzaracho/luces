import { motion } from 'motion/react';
import { AlarmClock, PartyPopper, Power, Square, SunMedium } from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';
import { api } from '../api.ts';
import { caps, fromPct, look } from '../lib/light.ts';
import { SCENES } from '../lib/scenes.ts';
import { lightsLabel, safeZone, upcoming, whenLabel } from '../lib/schedules.ts';
import type { DaylightStatus, LightSnapshot, PartyStatus, SchedulesStatus } from '../types.ts';
import { PartySheet } from './PartySheet.tsx';
import { SchedulesSheet } from './SchedulesSheet.tsx';
import { Chip, Slider } from './ui.tsx';

export function MasterPanel({
  lights,
  transitionMs,
  party,
  daylight,
  schedules,
  onDaylight,
}: {
  lights: LightSnapshot[];
  transitionMs: number;
  party: PartyStatus;
  daylight: DaylightStatus;
  schedules: SchedulesStatus;
  onDaylight: () => void;
}) {
  const [partyOpen, setPartyOpen] = useState(false);
  const [schedulesOpen, setSchedulesOpen] = useState(false);
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 60_000);
    return () => clearInterval(t);
  }, []);
  const activeSchedules = schedules.schedules.filter((s) => s.enabled).length;
  const soon = upcoming(schedules.schedules);
  const online = lights.filter((l) => l.online);
  const first = online[0];
  const c = useMemo(() => (first ? caps(first) : null), [first]);
  const looks = useMemo(() => online.map((l) => look(l, caps(l))), [online]);
  const onCount = looks.filter((l) => l.on).length;
  const anyOn = onCount > 0;
  const avgBright = looks.filter((l) => l.on).reduce((a, l) => a + (l.mode === 'colour' && l.hsv ? l.hsv.v * 100 : l.brightP), 0) / Math.max(1, onCount);
  const [activeScene, setActiveScene] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);

  const run = async (values: Record<string, unknown>) => {
    try {
      await api.setAll(values, transitionMs);
      setErr(null);
    } catch (e) {
      setErr((e as Error).message);
    }
  };

  const ambient = anyOn ? looks.find((l) => l.on)?.colour ?? 'var(--amber)' : 'var(--amber)';

  return (
    <motion.section
      initial={{ y: 10 }}
      animate={{ y: 0 }}
      transition={{ duration: 0.35 }}
      className="relative mb-5 overflow-hidden rounded-card border border-line bg-surface p-5 shadow-[var(--shadow)] sm:p-6"
    >
      <div
        aria-hidden
        className="pointer-events-none absolute -right-20 -top-24 h-72 w-72 rounded-full transition-opacity duration-700"
        style={{ background: `radial-gradient(closest-side, ${ambient}, transparent 70%)`, opacity: anyOn ? 0.28 : 0.06 }}
      />
      <div className="relative flex flex-wrap items-center gap-5">
        <button
          type="button"
          disabled={!online.length || !c?.power}
          onClick={() => c?.power && void run({ [c.power]: !anyOn })}
          aria-pressed={anyOn}
          className="grid h-[72px] w-[72px] shrink-0 place-items-center rounded-full border transition-all duration-300 disabled:opacity-40"
          style={
            anyOn
              ? { background: ambient, borderColor: 'transparent', color: '#1a1206', boxShadow: `0 10px 40px -8px ${ambient}` }
              : { background: 'var(--surface-2)', borderColor: 'var(--line-strong)', color: 'var(--muted)' }
          }
        >
          <Power size={26} strokeWidth={2.5} />
        </button>
        <div className="min-w-0 flex-1">
          <h2 className="text-[26px] font-extrabold leading-none tracking-tight">Todas las luces</h2>
          <p className="num mt-1.5 text-[14px] text-muted">
            {online.length} de {lights.length} conectadas · {onCount === 0 ? 'todas apagadas' : onCount === online.length ? 'todas prendidas' : `${onCount} prendida${onCount > 1 ? 's' : ''}`}
          </p>
        </div>
        <div className="w-full sm:w-64">
          <Slider
            label="Brillo general"
            value={Math.round(avgBright)}
            disabled={!online.length || !c?.bright}
            gradient="linear-gradient(90deg, var(--surface-3), #fff2dc)"
            onChange={(p) => {
              if (!c?.bright) return;
              const v: Record<string, unknown> = { [c.bright]: fromPct(p, c.brightRange) };
              if (c.mode) v[c.mode] = 'white';
              if (c.power) v[c.power] = true;
              void run(v);
            }}
          />
        </div>
      </div>

      <div className="relative mt-5 flex gap-2 overflow-x-auto pb-1 [scrollbar-width:none]">
        {SCENES.filter((s) => s.id !== 'fiesta').map((s) => (
          <Chip
            key={s.id}
            swatch={s.swatch}
            active={activeScene === s.id && !party.running}
            disabled={!c}
            onClick={() => {
              if (!c) return;
              setActiveScene(s.id);
              void run(s.values(c));
            }}
          >
            <s.icon size={15} />
            {s.name}
          </Chip>
        ))}
        <button
          type="button"
          onClick={onDaylight}
          className={`flex shrink-0 items-center gap-2 rounded-full border px-3.5 py-2 text-[14px] font-semibold transition-colors ${
            daylight.running ? 'border-transparent bg-amber text-amber-ink' : 'border-line bg-surface-2 text-ink-2 hover:bg-surface-3'
          }`}
        >
          <SunMedium size={15} />
          {daylight.running ? 'Siguiendo al sol' : 'Luz natural'}
        </button>
        <button
          type="button"
          disabled={!c}
          onClick={() => setPartyOpen(true)}
          className={`flex shrink-0 items-center gap-2 rounded-full border px-3.5 py-2 text-[14px] font-semibold transition-colors disabled:opacity-40 ${
            party.running ? 'border-transparent text-white' : 'border-line bg-surface-2 text-ink-2 hover:bg-surface-3'
          }`}
          style={party.running ? { background: 'linear-gradient(90deg,#ff3b30,#ff9500,#34c759,#007aff,#af52de)' } : undefined}
        >
          <PartyPopper size={15} />
          {party.running ? 'Fiesta en curso' : 'Fiesta'}
        </button>
        <button
          type="button"
          onClick={() => setSchedulesOpen(true)}
          className="flex shrink-0 items-center gap-2 rounded-full border border-line bg-surface-2 px-3.5 py-2 text-[14px] font-semibold text-ink-2 transition-colors hover:bg-surface-3"
        >
          <AlarmClock size={15} />
          Horarios
          {activeSchedules > 0 && (
            <span className="num grid h-5 min-w-5 place-items-center rounded-full bg-amber px-1.5 text-[11px] font-bold text-amber-ink">{activeSchedules}</span>
          )}
        </button>
      </div>
      {daylight.running && daylight.target && !party.running && (
        <div className="relative mt-4 flex items-center justify-between gap-3 rounded-2xl bg-surface-2 px-4 py-3">
          <p className="text-[14px] text-ink-2">
            <span className="font-semibold text-ink">Luz natural</span> · {daylight.phaseLabel?.toLowerCase()} en {daylight.config.placeName.split(',')[0]} ·{' '}
            <span className="num">{Math.round(daylight.target.renderedCct)} K</span> al <span className="num">{Math.round(daylight.target.brightness)}%</span>
          </p>
          <button onClick={onDaylight} className="shrink-0 rounded-full bg-surface-3 px-3.5 py-2 text-[13px] font-semibold">
            Ver
          </button>
        </div>
      )}
      {party.running && (
        <div className="relative mt-4 flex items-center justify-between gap-3 rounded-2xl bg-surface-2 px-4 py-3">
          <p className="text-[14px] text-ink-2">
            <span className="font-semibold text-ink">Modo fiesta</span> · cambia cada {(party.config.intervalMs / 1000).toLocaleString('es-AR', { maximumFractionDigits: 2 })} s ·{' '}
            {party.config.hueMode === 'random' ? 'colores al azar' : 'tu paleta'}
          </p>
          <button
            onClick={() => void api.partyStop()}
            className="flex shrink-0 items-center gap-1.5 rounded-full bg-surface-3 px-3.5 py-2 text-[13px] font-semibold"
          >
            <Square size={13} fill="currentColor" /> Parar
          </button>
        </div>
      )}
      {soon?.next != null && (
        <button
          type="button"
          onClick={() => setSchedulesOpen(true)}
          className="relative mt-3 flex w-full items-center gap-2.5 rounded-2xl px-1 py-1 text-left text-[14px] text-ink-2 transition-colors hover:text-ink"
        >
          <AlarmClock size={15} className="shrink-0 text-amber" />
          <span className="min-w-0 truncate">
            <span className="font-semibold text-ink">{soon.action === 'on' ? 'Se prenden' : 'Se apagan'}</span>
            {' '}
            {soon.lights.length ? lightsLabel(soon.lights, lights).toLowerCase() : 'todas'}{' '}
            <span className="num">{whenLabel(soon.next, now, safeZone(schedules.timezone))}</span>
            {soon.fadeMin > 0 ? ', de a poco' : ''}
          </span>
        </button>
      )}
      {err && <p className="mt-3 text-[13px] text-danger">{err}</p>}
      <PartySheet open={partyOpen} onClose={() => setPartyOpen(false)} party={party} />
      <SchedulesSheet open={schedulesOpen} onClose={() => setSchedulesOpen(false)} status={schedules} lights={lights} daylight={daylight} />
    </motion.section>
  );
}
