import { RefreshCw, Settings2, ShieldCheck, Smartphone, Wand2 } from 'lucide-react';
import { useState } from 'react';
import { api } from '../api.ts';
import { TRANSITIONS } from '../lib/prefs.ts';
import type { Status } from '../types.ts';
import { Field, Sheet } from './ui.tsx';

export function Header({
  status,
  onlineCount,
  total,
  transitionMs,
  onTransition,
  onSetup,
}: {
  status: Status;
  onlineCount: number;
  total: number;
  transitionMs: number;
  onTransition: (ms: number) => void;
  onSetup: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [syncMsg, setSyncMsg] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const sync = async () => {
    setBusy(true);
    setSyncMsg(null);
    try {
      const r = await api.setupSync();
      setSyncMsg(`Listo: ${r.devices.length} dispositivo${r.devices.length === 1 ? '' : 's'} actualizados.`);
    } catch (e) {
      setSyncMsg(`No se pudo: ${(e as Error).message}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <header className="mb-5 flex items-center justify-between gap-4">
      <div>
        <h1 className="text-[34px] font-extrabold leading-none tracking-tight">luces</h1>
        <p className="mt-1.5 flex items-center gap-1.5 text-[13px] text-muted">
          <ShieldCheck size={14} className="text-good" />
          <span className="num">
            Control local · {onlineCount}/{total} conectadas
          </span>
        </p>
      </div>
      <button
        onClick={() => setOpen(true)}
        aria-label="Ajustes"
        className="rounded-full border border-line bg-surface p-3 text-ink-2 transition-colors hover:text-ink"
      >
        <Settings2 size={20} />
      </button>

      <Sheet open={open} onClose={() => setOpen(false)} title="Ajustes">
        <Field label="Transición" hint="Cómo cambian brillo, temperatura y color. Lo hace esta app mandando pasos intermedios a cada lámpara.">
          <div className="grid grid-cols-2 gap-2">
            {TRANSITIONS.map((t) => (
              <button
                key={t.ms}
                onClick={() => onTransition(t.ms)}
                className={`rounded-2xl px-4 py-3 text-left transition-colors ${
                  transitionMs === t.ms ? 'bg-amber text-amber-ink' : 'bg-surface-2 text-ink-2 hover:bg-surface-3'
                }`}
              >
                <div className="flex items-center gap-2 text-[15px] font-semibold">
                  <Wand2 size={15} /> {t.label}
                </div>
                <div className={`text-[12px] ${transitionMs === t.ms ? 'text-amber-ink/80' : 'text-muted'}`}>{t.hint}</div>
              </button>
            ))}
          </div>
        </Field>

        <Field label="Desde el celu" hint="En el mismo WiFi, abrí esta dirección y agregala a la pantalla de inicio. Para usarla desde afuera: una VPN a casa (ver README).">
          <div className="flex flex-col gap-2">
            {status.hostIps.map((ip) => (
              <a
                key={ip}
                href={`http://${ip}:${status.port}`}
                className="num flex items-center gap-2 rounded-2xl bg-surface-2 px-4 py-3 font-mono text-[15px] text-ink hover:bg-surface-3"
              >
                <Smartphone size={16} className="text-muted" /> http://{ip}:{status.port}
              </a>
            ))}
          </div>
        </Field>

        <Field label="Smart Life" hint="Solo hace falta si cambiaste algo en la app de Tuya (renombraste, agregaste una luz, la re-vinculaste).">
          <div className="flex flex-wrap gap-2">
            <button
              disabled={busy || !status.session}
              onClick={sync}
              className="flex items-center gap-2 rounded-full bg-surface-2 px-4 py-2.5 text-[14px] font-semibold text-ink-2 hover:bg-surface-3 disabled:opacity-40"
            >
              <RefreshCw size={15} className={busy ? 'animate-spin' : ''} /> Re-sincronizar
            </button>
            <button
              onClick={() => {
                setOpen(false);
                onSetup();
              }}
              className="rounded-full bg-surface-2 px-4 py-2.5 text-[14px] font-semibold text-ink-2 hover:bg-surface-3"
            >
              Volver a vincular
            </button>
          </div>
          {syncMsg && <p className="mt-2 text-[13px] text-ink-2">{syncMsg}</p>}
        </Field>
      </Sheet>
    </header>
  );
}
