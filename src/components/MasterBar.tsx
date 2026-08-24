import { useMemo } from 'react';
import { api } from '../api.ts';
import { caps, fromPct } from '../lib/light.ts';
import type { LightSnapshot } from '../types.ts';

export function MasterBar({ lights }: { lights: LightSnapshot[] }) {
  const online = lights.filter((l) => l.online);
  const first = online[0];
  const c = useMemo(() => (first ? caps(first) : null), [first]);
  const anyOn = online.some((l) => c?.power && l.state[c.power]);

  const setAllPower = (on: boolean) => {
    if (!c?.power) return;
    void api.setAll({ [c.power]: on });
  };
  const setAllBright = (p: number) => {
    if (!c?.bright) return;
    void api.setAll({ [c.bright]: fromPct(p, c.brightRange), ...(c.mode ? { [c.mode]: 'white' } : {}) });
  };

  return (
    <div className="mb-6 flex flex-wrap items-center gap-3 rounded-2xl border border-white/10 bg-white/[0.03] p-3">
      <span className="px-2 text-sm font-semibold text-zinc-300">
        Todas <span className="text-zinc-500">({online.length}/{lights.length} online)</span>
      </span>
      <button
        disabled={!online.length}
        onClick={() => setAllPower(!anyOn)}
        className="rounded-xl bg-amber-300 px-4 py-2 text-sm font-bold text-zinc-900 disabled:opacity-40"
      >
        {anyOn ? 'Apagar todas' : 'Prender todas'}
      </button>
      <div className="ml-auto flex items-center gap-2 text-xs text-zinc-400">
        <span>Brillo</span>
        {[10, 40, 70, 100].map((p) => (
          <button
            key={p}
            disabled={!online.length}
            onClick={() => setAllBright(p)}
            className="rounded-lg bg-white/10 px-3 py-1.5 hover:bg-white/15 disabled:opacity-40"
          >
            {p}%
          </button>
        ))}
      </div>
    </div>
  );
}
