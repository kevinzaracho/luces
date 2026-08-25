import { motion } from 'motion/react';
import { Clock3, MoreHorizontal, Power, Wifi, WifiOff } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { api } from '../api.ts';
import { caps, encodeColour, fromPct, hsvToHex, kelvin, look, tempLabel } from '../lib/light.ts';
import type { LightSnapshot } from '../types.ts';
import { Field, Segmented, Sheet, Slider, Toggle } from './ui.tsx';

const HUE_GRADIENT = 'linear-gradient(90deg,#ff3b30,#ffcc00,#34c759,#00c7be,#007aff,#af52de,#ff2d55,#ff3b30)';

export function LampCard({ light, transitionMs, index }: { light: LightSnapshot; transitionMs: number; index: number }) {
  const c = useMemo(() => caps(light), [light]);
  const lk = useMemo(() => look(light, c), [light, c]);
  const isColour = lk.mode === 'colour';
  const [err, setErr] = useState<string | null>(null);
  const [sheet, setSheet] = useState(false);

  const pending = useRef<Record<string, unknown>>({});
  const timer = useRef<number | undefined>(undefined);
  const flush = useCallback(async () => {
    const values = pending.current;
    pending.current = {};
    if (!Object.keys(values).length) return;
    try {
      await api.set(light.id, values, transitionMs);
      setErr(null);
    } catch (e) {
      setErr((e as Error).message);
    }
  }, [light.id, transitionMs]);
  const send = useCallback(
    (values: Record<string, unknown>, immediate = false) => {
      Object.assign(pending.current, values);
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => void flush(), immediate ? 0 : 160);
    },
    [flush],
  );
  useEffect(() => () => window.clearTimeout(timer.current), []);

  const hsv = lk.hsv ?? { h: 30, s: 1, v: 1 };
  const setHsv = (next: Partial<typeof hsv>) => {
    if (!c.colour) return;
    const merged = { ...hsv, ...next };
    send({ [c.colour]: encodeColour(c.colourVersion, merged) });
  };

  const countdown = c.countdown ? Number(light.state[c.countdown] ?? 0) : 0;

  return (
    <motion.section
      initial={{ opacity: 0, y: 14 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ delay: 0.05 * index, duration: 0.35, ease: 'easeOut' }}
      className="relative overflow-hidden rounded-card border border-line bg-surface p-5 shadow-[var(--shadow)]"
    >
      <div
        aria-hidden
        className="pointer-events-none absolute -top-24 left-1/2 h-64 w-[120%] -translate-x-1/2 transition-opacity duration-700"
        style={{
          background: `radial-gradient(closest-side, ${lk.colour}, transparent 70%)`,
          opacity: lk.on ? 0.22 + lk.intensity * 0.5 : 0,
        }}
      />

      <header className="relative mb-5 flex items-start justify-between gap-3">
        <div className="min-w-0">
          <h2 className="truncate text-[24px] font-bold leading-tight">{light.name}</h2>
          <p className="mt-1 flex items-center gap-1.5 text-[13px] text-muted">
            {light.online ? (
              <>
                <Wifi size={13} className="text-good" />
                <span>Local · {light.ip}</span>
              </>
            ) : light.hasKey ? (
              <>
                <span className="pulse inline-block h-2 w-2 rounded-full bg-warn" />
                <span>Conectando…</span>
              </>
            ) : (
              <>
                <WifiOff size={13} />
                <span>Sin clave local</span>
              </>
            )}
          </p>
        </div>
        <button
          onClick={() => setSheet(true)}
          aria-label={`Ajustes de ${light.name}`}
          className="rounded-full bg-surface-2 p-2 text-muted transition-colors hover:text-ink"
        >
          <MoreHorizontal size={18} />
        </button>
      </header>

      <div className="relative mb-6 flex items-center gap-5">
        <button
          type="button"
          disabled={!light.online || !c.power}
          onClick={() => c.power && send({ [c.power]: !lk.on }, true)}
          aria-pressed={lk.on}
          aria-label={lk.on ? 'Apagar' : 'Prender'}
          className="grid h-[84px] w-[84px] shrink-0 place-items-center rounded-full border transition-all duration-300 disabled:opacity-40"
          style={
            lk.on
              ? { background: lk.colour, borderColor: 'transparent', color: '#1a1206', boxShadow: `0 0 0 6px color-mix(in oklab, ${lk.colour} 22%, transparent), 0 10px 40px -6px ${lk.colour}` }
              : { background: 'var(--surface-2)', borderColor: 'var(--line-strong)', color: 'var(--muted)' }
          }
        >
          <Power size={30} strokeWidth={2.5} />
        </button>
        <div className="min-w-0 flex-1">
          <div className="font-display text-[30px] font-extrabold leading-none tracking-tight">
            {lk.on ? (isColour ? 'Color' : tempLabel(lk.tempP)) : 'Apagada'}
          </div>
          <div className="num mt-1.5 text-[14px] text-muted">
            {lk.on
              ? isColour
                ? `${hsvToHex({ h: hsv.h, s: hsv.s, v: 1 })} · ${Math.round(hsv.v * 100)}%`
                : `${kelvin(lk.tempP)} K · ${lk.brightP}% de brillo`
              : countdown > 0
                ? `Se prende en ${fmtCountdown(countdown)}`
                : 'Tocá para prender'}
          </div>
          {c.colour && c.mode && (
            <div className="mt-3 max-w-[220px]">
              <Segmented
                value={isColour ? 'colour' : 'white'}
                disabled={!light.online}
                options={[
                  { value: 'white', label: 'Blanco' },
                  { value: 'colour', label: 'Color' },
                ]}
                onChange={(m) => send({ [c.mode!]: m }, true)}
              />
            </div>
          )}
        </div>
      </div>

      <div className="relative flex flex-col gap-5">
        {!isColour && c.bright && (
          <Slider
            label="Brillo"
            value={lk.brightP}
            disabled={!light.online}
            gradient="linear-gradient(90deg, var(--surface-3), #fff2dc)"
            onChange={(p) => send({ [c.bright!]: fromPct(p, c.brightRange) })}
          />
        )}
        {!isColour && c.temp && (
          <Slider
            label="Temperatura"
            value={lk.tempP}
            display={`${kelvin(lk.tempP)} K`}
            disabled={!light.online}
            gradient="linear-gradient(90deg,#ffb257,#fff4e0 50%,#c8deff)"
            onChange={(p) => send({ [c.temp!]: fromPct(p, c.tempRange) })}
          />
        )}
        {isColour && c.colour && (
          <>
            <Slider
              label="Tono"
              value={Math.round((hsv.h / 360) * 100)}
              display={`${Math.round(hsv.h)}°`}
              disabled={!light.online}
              gradient={HUE_GRADIENT}
              onChange={(p) => setHsv({ h: (p / 100) * 360 })}
            />
            <Slider
              label="Saturación"
              value={Math.round(hsv.s * 100)}
              disabled={!light.online}
              gradient={`linear-gradient(90deg,#ffffff,${hsvToHex({ h: hsv.h, s: 1, v: 1 })})`}
              onChange={(p) => setHsv({ s: p / 100 })}
            />
            <Slider
              label="Brillo"
              value={Math.round(hsv.v * 100)}
              disabled={!light.online}
              gradient={`linear-gradient(90deg,var(--surface-3),${hsvToHex({ h: hsv.h, s: hsv.s, v: 1 })})`}
              onChange={(p) => setHsv({ v: Math.max(0.01, p / 100) })}
            />
          </>
        )}
        {lk.on && countdown > 0 && (
          <p className="flex items-center gap-1.5 text-[13px] text-warn">
            <Clock3 size={14} /> Se apaga en {fmtCountdown(countdown)}
          </p>
        )}
        {!c.power && light.online && (
          <p className="text-[13px] text-muted">Sin mapeo de funciones conocido. DPs: {JSON.stringify(light.rawDps)}</p>
        )}
        {err && <p className="text-[13px] text-danger">{err}</p>}
      </div>

      <LampSheet open={sheet} onClose={() => setSheet(false)} light={light} c={c} send={send} />
    </motion.section>
  );
}

function fmtCountdown(s: number): string {
  if (s >= 3600) return `${Math.round(s / 360) / 10} h`;
  if (s >= 60) return `${Math.round(s / 60)} min`;
  return `${s} s`;
}

function LampSheet({
  open,
  onClose,
  light,
  c,
  send,
}: {
  open: boolean;
  onClose: () => void;
  light: LightSnapshot;
  c: ReturnType<typeof caps>;
  send: (v: Record<string, unknown>, immediate?: boolean) => void;
}) {
  const [name, setName] = useState(light.name);
  useEffect(() => setName(light.name), [light.name]);
  const countdown = c.countdown ? Number(light.state[c.countdown] ?? 0) : 0;
  const dnd = c.dnd ? Boolean(light.state[c.dnd]) : false;
  const on = c.power ? Boolean(light.state[c.power]) : false;

  return (
    <Sheet open={open} onClose={onClose} title={light.name}>
      <Field label="Nombre">
        <input
          className="w-full rounded-2xl bg-surface-2 px-4 py-3 text-[17px] font-semibold outline-none"
          value={name}
          onChange={(e) => setName(e.target.value)}
          onBlur={() => name.trim() && name !== light.name && void api.rename(light.id, name.trim())}
          onKeyDown={(e) => e.key === 'Enter' && (e.target as HTMLInputElement).blur()}
        />
      </Field>

      {c.countdown && (
        <Field
          label={on ? 'Apagar sola en' : 'Prender sola en'}
          hint={countdown > 0 ? `Programado: ${fmtCountdown(countdown)}. El temporizador lo cuenta el bulb, no esta app.` : 'El temporizador lo guarda el bulb: sigue aunque cierres esto.'}
        >
          <div className="flex flex-wrap gap-2">
            {[
              [0, 'Nada'],
              [15 * 60, '15 min'],
              [30 * 60, '30 min'],
              [60 * 60, '1 h'],
              [3 * 3600, '3 h'],
            ].map(([secs, label]) => (
              <button
                key={secs}
                disabled={!light.online}
                onClick={() => send({ [c.countdown!]: secs }, true)}
                className={`rounded-full px-4 py-2 text-[14px] font-semibold disabled:opacity-40 ${
                  (secs === 0 && countdown === 0) || (secs !== 0 && Math.abs(countdown - Number(secs)) < 90)
                    ? 'bg-amber text-amber-ink'
                    : 'bg-surface-2 text-ink-2 hover:bg-surface-3'
                }`}
              >
                {label}
              </button>
            ))}
          </div>
        </Field>
      )}

      {c.dnd && (
        <Field label="No molestar" hint="Si vuelve la luz eléctrica después de un corte, la lámpara se queda apagada en vez de prenderse sola.">
          <div className="flex items-center justify-between rounded-2xl bg-surface-2 px-4 py-3">
            <span className="text-[15px] font-semibold">Quedarse apagada tras un corte</span>
            <Toggle checked={dnd} disabled={!light.online} onChange={(v) => send({ [c.dnd!]: v }, true)} />
          </div>
        </Field>
      )}

      <Field label="Dispositivo">
        <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 rounded-2xl bg-surface-2 px-4 py-3 text-[13px]">
          <dt className="text-muted">ID</dt>
          <dd className="num truncate font-mono">{light.id}</dd>
          <dt className="text-muted">IP</dt>
          <dd className="num font-mono">{light.ip ?? '—'}</dd>
          <dt className="text-muted">Protocolo</dt>
          <dd className="font-mono">Tuya {light.version} · LAN</dd>
          {light.productId && (
            <>
              <dt className="text-muted">Producto</dt>
              <dd className="truncate font-mono">{light.productId}</dd>
            </>
          )}
        </dl>
      </Field>
    </Sheet>
  );
}
