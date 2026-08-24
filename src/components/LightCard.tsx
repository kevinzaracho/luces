import { useEffect, useMemo, useRef, useState } from 'react';
import { api } from '../api.ts';
import { caps, decodeColour, encodeColour, fromPct, hexToHsv, hsvToHex, pct } from '../lib/light.ts';
import type { LightSnapshot } from '../types.ts';

type Props = { light: LightSnapshot };

export function LightCard({ light }: Props) {
  const c = useMemo(() => caps(light), [light]);
  const on = c.power ? Boolean(light.state[c.power]) : false;
  const mode = c.mode ? String(light.state[c.mode] ?? 'white') : 'white';
  const isColour = mode === 'colour';
  const brightP = pct(light.state[c.bright ?? ''], c.brightRange);
  const tempP = pct(light.state[c.temp ?? ''], c.tempRange);
  const hsv = c.colour ? decodeColour(c.colourVersion, light.state[c.colour]) : null;
  const colourHex = hsv ? hsvToHex({ ...hsv, v: 1 }) : '#ff8800';

  const [pending, setPending] = useState<Record<string, unknown>>({});
  const timer = useRef<number | undefined>(undefined);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  const send = (values: Record<string, unknown>, immediate = false) => {
    setPending((p) => ({ ...p, ...values }));
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(
      async () => {
        setPending((p) => {
          void flush(p);
          return {};
        });
      },
      immediate ? 0 : 140,
    );
  };

  const flush = async (values: Record<string, unknown>) => {
    if (!Object.keys(values).length) return;
    setBusy(true);
    setErr(null);
    try {
      await api.set(light.id, values);
    } catch (e) {
      setErr((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => () => window.clearTimeout(timer.current), []);

  const [editing, setEditing] = useState(false);
  const [name, setName] = useState(light.name);
  useEffect(() => setName(light.name), [light.name]);

  const glow = on ? (isColour ? colourHex : `hsl(${40 - tempP * 0.4} 90% ${55 + brightP * 0.2}%)`) : 'transparent';

  return (
    <div
      className="relative rounded-3xl border border-white/10 bg-white/[0.04] p-5 transition-shadow"
      style={{ boxShadow: on ? `0 0 60px -10px ${glow}` : undefined }}
    >
      <div className="mb-4 flex items-center justify-between gap-3">
        {editing ? (
          <input
            autoFocus
            className="w-full rounded-lg bg-white/10 px-2 py-1 text-lg font-semibold outline-none"
            value={name}
            onChange={(e) => setName(e.target.value)}
            onBlur={() => {
              setEditing(false);
              if (name.trim() && name !== light.name) void api.rename(light.id, name.trim());
            }}
            onKeyDown={(e) => e.key === 'Enter' && (e.target as HTMLInputElement).blur()}
          />
        ) : (
          <button className="truncate text-left text-lg font-semibold" onDoubleClick={() => setEditing(true)} title="doble click para renombrar">
            {light.name}
          </button>
        )}
        <span className="flex shrink-0 items-center gap-2 text-xs text-zinc-400">
          <span className={`h-2.5 w-2.5 rounded-full ${light.online ? 'bg-emerald-400' : light.hasKey ? 'bg-amber-400' : 'bg-zinc-600'}`} />
          {light.online ? light.ip : light.hasKey ? 'conectando…' : 'sin key'}
        </span>
      </div>

      <button
        disabled={!light.online || !c.power}
        onClick={() => c.power && send({ [c.power]: !on }, true)}
        className={`mb-5 flex h-16 w-full items-center justify-center rounded-2xl text-xl font-bold transition-colors disabled:opacity-40 ${
          on ? 'bg-amber-300 text-zinc-900' : 'bg-white/10 text-zinc-200 hover:bg-white/15'
        }`}
      >
        {on ? 'Encendida' : 'Apagada'}
      </button>

      {c.colour && c.mode && (
        <div className="mb-4 flex gap-1 rounded-xl bg-white/5 p-1 text-sm">
          {(['white', 'colour'] as const).map((m) => (
            <button
              key={m}
              disabled={!light.online}
              onClick={() => send({ [c.mode!]: m }, true)}
              className={`flex-1 rounded-lg py-1.5 ${mode === m ? 'bg-white/15 font-semibold' : 'text-zinc-400'}`}
            >
              {m === 'white' ? 'Blanco' : 'Color'}
            </button>
          ))}
        </div>
      )}

      {!isColour && c.bright && (
        <Slider
          label="Brillo"
          value={brightP}
          disabled={!light.online}
          background="linear-gradient(90deg,#3a3a3a,#ffffff)"
          onChange={(p) => send({ [c.bright!]: fromPct(p, c.brightRange) })}
        />
      )}
      {!isColour && c.temp && (
        <Slider
          label="Temperatura"
          value={tempP}
          disabled={!light.online}
          background="linear-gradient(90deg,#ffb257,#ffffff,#bcd8ff)"
          onChange={(p) => send({ [c.temp!]: fromPct(p, c.tempRange) })}
        />
      )}
      {isColour && c.colour && (
        <>
          <div className="mb-3 flex items-center gap-3">
            <input
              type="color"
              value={colourHex}
              disabled={!light.online}
              className="h-12 w-12 rounded-full"
              onChange={(e) => {
                const h = hexToHsv(e.target.value);
                send({ [c.colour!]: encodeColour(c.colourVersion, { h: h.h, s: h.s, v: hsv?.v ?? 1 }) });
              }}
            />
            <span className="text-sm text-zinc-400">{colourHex}</span>
          </div>
          <Slider
            label="Brillo"
            value={Math.round((hsv?.v ?? 1) * 100)}
            disabled={!light.online}
            background={`linear-gradient(90deg,#000,${colourHex})`}
            onChange={(p) => send({ [c.colour!]: encodeColour(c.colourVersion, { h: hsv?.h ?? 0, s: hsv?.s ?? 1, v: Math.max(0.01, p / 100) }) })}
          />
        </>
      )}

      {!c.power && light.online && (
        <p className="text-xs text-zinc-500">Sin mapeo de DPs conocido. Raw: {JSON.stringify(light.rawDps)}</p>
      )}
      {err && <p className="mt-2 text-xs text-rose-400">{err}</p>}
      {busy && <span className="absolute right-4 top-4 h-1.5 w-1.5 animate-ping rounded-full bg-white/60" />}
      {Object.keys(pending).length > 0 && null}
    </div>
  );
}

function Slider({
  label,
  value,
  onChange,
  background,
  disabled,
}: {
  label: string;
  value: number;
  onChange: (p: number) => void;
  background: string;
  disabled?: boolean;
}) {
  const [local, setLocal] = useState(value);
  const dragging = useRef(false);
  useEffect(() => {
    if (!dragging.current) setLocal(value);
  }, [value]);
  return (
    <label className="mb-3 block">
      <span className="mb-1 flex justify-between text-xs text-zinc-400">
        <span>{label}</span>
        <span>{local}%</span>
      </span>
      <input
        type="range"
        min={0}
        max={100}
        value={local}
        disabled={disabled}
        style={{ background }}
        className="w-full disabled:opacity-40"
        onPointerDown={() => (dragging.current = true)}
        onPointerUp={() => (dragging.current = false)}
        onChange={(e) => {
          const p = Number(e.target.value);
          setLocal(p);
          onChange(p);
        }}
      />
    </label>
  );
}
