import { motion } from 'motion/react';
import { Power } from 'lucide-react';
import { useMemo, useState } from 'react';
import { api } from '../api.ts';
import { caps, fromPct, look } from '../lib/light.ts';
import { SCENES } from '../lib/scenes.ts';
import type { LightSnapshot } from '../types.ts';
import { Chip, Slider } from './ui.tsx';

export function MasterPanel({ lights, transitionMs }: { lights: LightSnapshot[]; transitionMs: number }) {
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
      initial={{ opacity: 0, y: 10 }}
      animate={{ opacity: 1, y: 0 }}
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
        {SCENES.map((s) => (
          <Chip
            key={s.id}
            swatch={s.swatch}
            active={activeScene === s.id}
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
      </div>
      {err && <p className="mt-3 text-[13px] text-danger">{err}</p>}
    </motion.section>
  );
}
