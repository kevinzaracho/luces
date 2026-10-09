import { useCallback, useEffect, useState } from 'react';
import { api, subscribe } from './api.ts';
import { Header } from './components/Header.tsx';
import { LampCard } from './components/LampCard.tsx';
import { MasterPanel } from './components/MasterPanel.tsx';
import { SetupWizard } from './components/SetupWizard.tsx';
import { loadPrefs, savePrefs } from './lib/prefs.ts';
import { DaylightView } from './components/DaylightView.tsx';
import type { DaylightStatus, Found, LightSnapshot, PartyStatus, SchedulesStatus, Status } from './types.ts';

/** Un server viejo (sin horarios) no tiene que dejar la app en blanco. */
const NO_SCHEDULES: SchedulesStatus = { schedules: [], timezone: '' };

export default function App() {
  const [status, setStatus] = useState<Status | null>(null);
  const [lights, setLights] = useState<LightSnapshot[]>([]);
  const [discovered, setDiscovered] = useState<Found[]>([]);
  const [showSetup, setShowSetup] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [transitionMs, setTransitionMs] = useState(() => loadPrefs().transitionMs);
  const [party, setParty] = useState<PartyStatus | null>(null);
  const [daylight, setDaylight] = useState<DaylightStatus | null>(null);
  const [schedules, setSchedules] = useState<SchedulesStatus | null>(null);
  const [showDaylight, setShowDaylight] = useState(false);

  const load = useCallback(async () => {
    try {
      const s = await api.status();
      setStatus(s);
      setLights(s.devices);
      setDiscovered(s.discovered);
      setParty(s.party);
      setDaylight(s.daylight);
      setSchedules(s.schedules);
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
      party: (p) => setParty(p),
      daylight: (d) => setDaylight(d),
      schedules: (s) => setSchedules(s),
    });
  }, [load]);

  if (error && !status) {
    return (
      <main className="grid min-h-dvh place-items-center p-6 text-center text-[17px] text-muted">
        <p>
          No llego al server ({error}).<br />
          ¿Corriste <code className="text-ink">pnpm dev</code>?
        </p>
      </main>
    );
  }
  if (!status) return <main className="grid min-h-dvh place-items-center text-muted">cargando…</main>;

  const configured = lights.some((l) => l.hasKey);
  if (!configured || showSetup) {
    return (
      <main className="px-5 pb-16 pt-8 sm:pt-14">
        <SetupWizard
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

  const dl = daylight ?? status.daylight;
  if (showDaylight) {
    return (
      <main className="px-4 pb-16 pt-6 sm:px-6 sm:pt-10">
        <DaylightView status={dl} onClose={() => setShowDaylight(false)} attribution={status.weatherAttribution} />
      </main>
    );
  }

  const onlineCount = lights.filter((l) => l.online).length;
  return (
    <main className="mx-auto max-w-[1100px] px-4 pb-16 pt-6 sm:px-6 sm:pt-10">
      <Header
        status={status}
        onlineCount={onlineCount}
        total={lights.length}
        transitionMs={transitionMs}
        onTransition={(ms) => {
          setTransitionMs(ms);
          savePrefs({ transitionMs: ms });
        }}
        onSetup={() => setShowSetup(true)}
      />
      <MasterPanel
        lights={lights}
        transitionMs={transitionMs}
        party={party ?? status.party}
        daylight={dl}
        schedules={schedules ?? status.schedules ?? NO_SCHEDULES}
        onDaylight={() => setShowDaylight(true)}
      />
      <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
        {lights.map((l, i) => (
          <LampCard key={l.id} light={l} transitionMs={transitionMs} index={i} />
        ))}
      </div>
    </main>
  );
}
