import { useEffect, useRef, useState } from 'react';
import { api } from '../api.ts';
import type { Found } from '../types.ts';

type Props = { discovered: Found[]; hasSession: boolean; onDone: () => void; onClose?: () => void };

export function Setup({ discovered, hasSession, onDone, onClose }: Props) {
  const [userCode, setUserCode] = useState(() => localStorage.getItem('luces.userCode') ?? '');
  const [qr, setQr] = useState<{ token: string; qrDataUrl: string } | null>(null);
  const [msg, setMsg] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ id: string; name: string; hasKey: boolean }[] | null>(null);
  const [manual, setManual] = useState('');
  const pollRef = useRef<number | undefined>(undefined);

  const startQr = async () => {
    setErr(null);
    setBusy(true);
    try {
      localStorage.setItem('luces.userCode', userCode.trim());
      const r = await api.setupQr(userCode.trim());
      setQr(r);
      setMsg('Escaneá el QR con Smart Life (Yo → escáner arriba a la derecha)');
    } catch (e) {
      setErr((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    if (!qr) return;
    let cancelled = false;
    const tick = async () => {
      try {
        const r = await api.setupPoll(qr.token, userCode.trim());
        if (cancelled) return;
        if (r.status === 'ok') {
          setResult(r.devices ?? []);
          setQr(null);
          setMsg(null);
          if (r.syncError) setErr(`Login OK, pero falló bajar los dispositivos: ${r.syncError}. Probá "re-sincronizar".`);
          return;
        }
        setMsg('Esperando que escanees el QR…');
      } catch (e) {
        if (!cancelled) setErr((e as Error).message);
      }
      if (!cancelled) pollRef.current = window.setTimeout(tick, 2500);
    };
    void tick();
    return () => {
      cancelled = true;
      window.clearTimeout(pollRef.current);
    };
  }, [qr, userCode]);

  const sync = async () => {
    setErr(null);
    setBusy(true);
    try {
      setResult((await api.setupSync()).devices);
    } catch (e) {
      setErr((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const saveManual = async () => {
    setErr(null);
    try {
      const parsed = JSON.parse(manual) as { id: string; key: string; name?: string }[];
      setResult((await api.setupManual(parsed)).devices);
    } catch (e) {
      setErr((e as Error).message);
    }
  };

  return (
    <div className="mx-auto max-w-xl">
      <div className="mb-6 flex items-center justify-between">
        <h1 className="text-2xl font-bold">Setup</h1>
        {onClose && (
          <button onClick={onClose} className="text-sm text-zinc-400 hover:text-zinc-200">
            volver
          </button>
        )}
      </div>

      <section className="mb-6 rounded-2xl border border-white/10 bg-white/[0.03] p-4">
        <h2 className="mb-1 font-semibold">En la red ahora</h2>
        <p className="mb-3 text-sm text-zinc-400">Dispositivos Tuya que están broadcasteando por UDP. Sin la local key no se pueden controlar.</p>
        {discovered.length ? (
          <ul className="space-y-1 font-mono text-xs text-zinc-300">
            {discovered.map((d) => (
              <li key={d.id}>
                {d.ip.padEnd(14)} {d.id} v{d.version}
              </li>
            ))}
          </ul>
        ) : (
          <p className="text-sm text-zinc-500">Todavía nada… (tardan hasta ~20 s en aparecer)</p>
        )}
      </section>

      {result ? (
        <section className="mb-6 rounded-2xl border border-emerald-500/30 bg-emerald-500/10 p-4">
          <h2 className="mb-2 font-semibold text-emerald-300">{result.length ? 'Listo. Dispositivos con key:' : 'Sesión guardada, sin dispositivos todavía'}</h2>
          <ul className="mb-4 space-y-1 text-sm">
            {result.map((d) => (
              <li key={d.id}>
                {d.hasKey ? '✅' : '⚠️'} {d.name} <span className="font-mono text-xs text-zinc-500">{d.id}</span>
              </li>
            ))}
          </ul>
          <div className="flex gap-3">
            {result.length > 0 && (
              <button onClick={onDone} className="rounded-xl bg-emerald-400 px-4 py-2 font-bold text-zinc-900">
                Ir a las luces
              </button>
            )}
            <button disabled={busy} onClick={sync} className="rounded-xl bg-white/10 px-4 py-2 text-sm disabled:opacity-40">
              Re-sincronizar
            </button>
          </div>
        </section>
      ) : (
        <section className="mb-6 rounded-2xl border border-white/10 bg-white/[0.03] p-4">
          <h2 className="mb-1 font-semibold">Vincular con Smart Life (por QR)</h2>
          <ol className="mb-4 list-decimal space-y-1 pl-5 text-sm text-zinc-400">
            <li>
              En Smart Life: <b>Yo</b> → ⚙️ (arriba a la derecha) → <b>Cuenta y seguridad</b> → <b>Código de usuario</b>.
            </li>
            <li>Pegalo acá, tocá "Generar QR".</li>
            <li>
              Escaneá el QR con Smart Life (<b>Yo</b> → ícono de escáner arriba a la derecha) y aceptá.
            </li>
          </ol>
          {!qr && (
            <div className="flex gap-2">
              <input
                className="flex-1 rounded-xl bg-white/10 px-3 py-2 font-mono outline-none"
                placeholder="código de usuario"
                value={userCode}
                onChange={(e) => setUserCode(e.target.value)}
              />
              <button
                disabled={!userCode.trim() || busy}
                onClick={startQr}
                className="rounded-xl bg-amber-300 px-4 py-2 font-bold text-zinc-900 disabled:opacity-40"
              >
                Generar QR
              </button>
            </div>
          )}
          {qr && (
            <div className="flex flex-col items-center gap-3">
              <img src={qr.qrDataUrl} alt="QR" className="h-64 w-64 rounded-xl bg-white p-2" />
              <button onClick={() => setQr(null)} className="text-xs text-zinc-500">
                cancelar
              </button>
            </div>
          )}
          {hasSession && (
            <button disabled={busy} onClick={sync} className="mt-3 text-sm text-sky-300 hover:underline disabled:opacity-40">
              Ya hay sesión guardada → re-sincronizar dispositivos
            </button>
          )}
          {msg && <p className="mt-3 text-sm text-zinc-300">{msg}</p>}
        </section>
      )}

      <details className="rounded-2xl border border-white/10 bg-white/[0.03] p-4">
        <summary className="cursor-pointer text-sm font-semibold">Ya tengo las local keys (manual)</summary>
        <p className="my-2 text-xs text-zinc-400">JSON: [{'{'}"id":"…","key":"…","name":"Living"{'}'}]</p>
        <textarea
          className="mb-2 h-28 w-full rounded-xl bg-white/10 p-2 font-mono text-xs outline-none"
          value={manual}
          onChange={(e) => setManual(e.target.value)}
        />
        <button onClick={saveManual} className="rounded-xl bg-white/10 px-3 py-1.5 text-sm">
          Guardar
        </button>
      </details>

      {err && <p className="mt-4 text-sm text-rose-400">{err}</p>}
    </div>
  );
}
