import { useCallback, useEffect, useState } from 'react';
import { api, subscribe } from './api.ts';
import { LightCard } from './components/LightCard.tsx';
import { MasterBar } from './components/MasterBar.tsx';
import { Setup } from './components/Setup.tsx';
import type { Found, LightSnapshot, Status } from './types.ts';

export default function App() {
  const [status, setStatus] = useState<Status | null>(null);
  const [lights, setLights] = useState<LightSnapshot[]>([]);
  const [discovered, setDiscovered] = useState<Found[]>([]);
  const [showSetup, setShowSetup] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const s = await api.status();
      setStatus(s);
      setLights(s.devices);
      setDiscovered(s.discovered);
      setError(null);
    } catch (e) {
      setError((e as Error).message);
    }
  }, []);

  useEffect(() => {
    void load();
    return subscribe({
      snapshot: (list) => setLights(list),
      state: (snap) => setLights((prev) => (prev.some((l) => l.id === snap.id) ? prev.map((l) => (l.id === snap.id ? snap : l)) : [...prev, snap])),
      discovery: (found) => setDiscovered(found),
    });
  }, [load]);

  if (error && !status) {
    return (
      <main className="p-6 text-center text-zinc-400">
        No llego al server ({error}). ¿Corriste <code className="text-zinc-200">pnpm dev</code>?
      </main>
    );
  }
  if (!status) return <main className="p-6 text-center text-zinc-500">cargando…</main>;

  const configured = lights.some((l) => l.hasKey);
  if (!configured || showSetup) {
    return (
      <main className="p-5 pb-16">
        <Setup
          discovered={discovered}
          hasSession={status.session}
          onDone={() => {
            setShowSetup(false);
            void load();
          }}
          onClose={configured ? () => setShowSetup(false) : undefined}
        />
      </main>
    );
  }

  return (
    <main className="mx-auto max-w-4xl p-5 pb-16">
      <header className="mb-5 flex items-center justify-between">
        <h1 className="text-2xl font-bold">luces</h1>
        <button onClick={() => setShowSetup(true)} className="text-sm text-zinc-400 hover:text-zinc-200">
          setup
        </button>
      </header>
      <MasterBar lights={lights} />
      <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
        {lights.map((l) => (
          <LightCard key={l.id} light={l} />
        ))}
      </div>
    </main>
  );
}
