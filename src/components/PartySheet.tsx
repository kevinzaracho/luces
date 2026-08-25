import { Disc3, Square } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { api } from '../api.ts';
import { hsvToHex } from '../lib/light.ts';
import type { PartyConfig, PartyStatus } from '../types.ts';
import { Field, Segmented, Sheet, Slider, Toggle } from './ui.tsx';

const SPEEDS: { ms: number; label: string }[] = [
  { ms: 2000, label: 'Tranqui' },
  { ms: 1000, label: 'Normal' },
  { ms: 500, label: 'Rápido' },
  { ms: 250, label: 'Frenético' },
];

const HUES: { h: number; name: string }[] = [
  { h: 0, name: 'Rojo' },
  { h: 30, name: 'Naranja' },
  { h: 55, name: 'Amarillo' },
  { h: 120, name: 'Verde' },
  { h: 170, name: 'Turquesa' },
  { h: 200, name: 'Celeste' },
  { h: 240, name: 'Azul' },
  { h: 275, name: 'Violeta' },
  { h: 300, name: 'Magenta' },
  { h: 330, name: 'Rosa' },
];

export function PartySheet({ open, onClose, party }: { open: boolean; onClose: () => void; party: PartyStatus }) {
  const [cfg, setCfg] = useState<PartyConfig>(party.config);
  const [err, setErr] = useState<string | null>(null);
  const dirty = useRef(false);
  const timer = useRef<number | undefined>(undefined);

  useEffect(() => {
    if (!dirty.current) setCfg(party.config);
  }, [party.config]);

  const patch = (p: Partial<PartyConfig>) => {
    dirty.current = true;
    setCfg((c) => ({ ...c, ...p }));
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(async () => {
      try {
        await api.partyUpdate(p);
        setErr(null);
      } catch (e) {
        setErr((e as Error).message);
      } finally {
        dirty.current = false;
      }
    }, 250);
  };

  const toggle = async () => {
    try {
      if (party.running) await api.partyStop();
      else await api.partyStart(cfg);
      setErr(null);
    } catch (e) {
      setErr((e as Error).message);
    }
  };

  const customSpeed = !SPEEDS.some((s) => s.ms === cfg.intervalMs);

  return (
    <Sheet open={open} onClose={onClose} title="Modo fiesta">
      <button
        type="button"
        onClick={toggle}
        className={`mb-6 flex w-full items-center justify-center gap-3 rounded-2xl px-6 py-4 text-[18px] font-bold transition-transform active:scale-[0.98] ${
          party.running ? 'bg-surface-3 text-ink' : 'text-white'
        }`}
        style={party.running ? undefined : { background: 'linear-gradient(90deg,#ff3b30,#ff9500,#ffcc00,#34c759,#007aff,#af52de,#ff2d55)' }}
      >
        {party.running ? (
          <>
            <Square size={18} fill="currentColor" /> Parar la fiesta
          </>
        ) : (
          <>
            <Disc3 size={20} className="animate-spin [animation-duration:3s]" /> Que arranque
          </>
        )}
      </button>

      <Field label="Velocidad" hint={`Cambia de color cada ${(cfg.intervalMs / 1000).toLocaleString('es-AR', { maximumFractionDigits: 2 })} s.`}>
        <div className="mb-3 grid grid-cols-4 gap-1.5">
          {SPEEDS.map((s) => (
            <button
              key={s.ms}
              onClick={() => patch({ intervalMs: s.ms })}
              className={`rounded-xl px-2 py-2.5 text-[13px] font-semibold ${cfg.intervalMs === s.ms ? 'bg-amber text-amber-ink' : 'bg-surface-2 text-ink-2 hover:bg-surface-3'}`}
            >
              {s.label}
            </button>
          ))}
        </div>
        <Slider
          label={customSpeed ? 'Personalizada' : 'Ajuste fino'}
          value={Math.round(100 - ((cfg.intervalMs - 200) / (5000 - 200)) * 100)}
          display={`${(cfg.intervalMs / 1000).toLocaleString('es-AR', { maximumFractionDigits: 2 })} s`}
          gradient="linear-gradient(90deg, var(--surface-3), var(--amber))"
          onChange={(p) => patch({ intervalMs: Math.round(200 + ((100 - p) / 100) * (5000 - 200)) })}
        />
      </Field>

      <Field label="Colores">
        <Segmented
          value={cfg.hueMode}
          options={[
            { value: 'random', label: 'Al azar' },
            { value: 'palette', label: 'Mi paleta' },
          ]}
          onChange={(hueMode) => patch({ hueMode })}
        />
        {cfg.hueMode === 'random' ? (
          <div className="mt-4">
            <Slider
              label="Salto mínimo entre colores"
              value={Math.round(((cfg.minHueDistance - 10) / 170) * 100)}
              display={`${cfg.minHueDistance}°`}
              gradient="linear-gradient(90deg,#ff3b30,#ff8a30,#ffcc00,#34c759,#007aff,#af52de)"
              onChange={(p) => patch({ minHueDistance: Math.round(10 + (p / 100) * 170) })}
            />
            <p className="mt-2 text-[13px] text-muted">Más alto = cambios más bruscos y notorios. 180° es siempre el color opuesto.</p>
          </div>
        ) : (
          <div className="mt-4">
            <div className="mb-3 flex flex-wrap gap-2">
              {HUES.map((hu) => {
                const on = cfg.palette.includes(hu.h);
                return (
                  <button
                    key={hu.h}
                    type="button"
                    aria-pressed={on}
                    title={hu.name}
                    onClick={() => patch({ palette: on ? cfg.palette.filter((x) => x !== hu.h) : [...cfg.palette, hu.h].sort((a, b) => a - b) })}
                    className={`h-11 w-11 rounded-full border-4 transition-transform ${on ? 'scale-100 border-white' : 'scale-90 border-transparent opacity-50'}`}
                    style={{ background: hsvToHex({ h: hu.h, s: 1, v: 1 }) }}
                  />
                );
              })}
            </div>
            <Segmented
              value={cfg.paletteOrder}
              options={[
                { value: 'cycle', label: 'En orden' },
                { value: 'shuffle', label: 'Mezclados' },
              ]}
              onChange={(paletteOrder) => patch({ paletteOrder })}
            />
            {cfg.palette.length === 0 && <p className="mt-2 text-[13px] text-warn">Elegí al menos un color, si no usa "al azar".</p>}
          </div>
        )}
      </Field>

      <Field label="Estilo">
        <div className="flex flex-col gap-2">
          <Row label="Cada luz con un color distinto" hint="Apagado: las tres cambian juntas al mismo color.">
            <Toggle checked={cfg.perLight} onChange={(perLight) => patch({ perLight })} />
          </Row>
          <Row label="Fundido entre colores" hint="Apagado: salto seco, más boliche.">
            <Toggle checked={cfg.fade} onChange={(fade) => patch({ fade })} />
          </Row>
          <Row label="Al terminar, volver a como estaban">
            <Toggle checked={cfg.restoreOnStop} onChange={(restoreOnStop) => patch({ restoreOnStop })} />
          </Row>
        </div>
      </Field>

      <Field label="Intensidad">
        <div className="flex flex-col gap-4">
          <Slider label="Brillo" value={cfg.brightness} gradient="linear-gradient(90deg, var(--surface-3), #fff)" onChange={(brightness) => patch({ brightness: Math.max(1, brightness) })} />
          <Slider label="Saturación" value={cfg.saturation} gradient="linear-gradient(90deg,#ffffff,#ff2d55)" onChange={(saturation) => patch({ saturation })} />
        </div>
      </Field>

      {err && <p className="text-[13px] text-danger">{err}</p>}
    </Sheet>
  );
}

function Row({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-4 rounded-2xl bg-surface-2 px-4 py-3">
      <div>
        <div className="text-[15px] font-semibold">{label}</div>
        {hint && <div className="text-[12px] text-muted">{hint}</div>}
      </div>
      {children}
    </div>
  );
}
