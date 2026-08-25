import { AnimatePresence, motion } from 'motion/react';
import { ArrowLeft, ArrowRight, Check, KeyRound, Lightbulb, QrCode, ScanLine } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { api } from '../api.ts';
import { loadPrefs, savePrefs } from '../lib/prefs.ts';
import type { Found, SetupDevice } from '../types.ts';

type Props = { discovered: Found[]; hasSession: boolean; onDone: () => void; onClose?: () => void };

const STEPS = [
  { key: 'find', title: 'Buscar luces', icon: Lightbulb },
  { key: 'code', title: 'Tu código', icon: KeyRound },
  { key: 'scan', title: 'Escanear', icon: ScanLine },
  { key: 'done', title: 'Listo', icon: Check },
] as const;

export function SetupWizard({ discovered, hasSession, onDone, onClose }: Props) {
  const [step, setStep] = useState(0);
  const [userCode, setUserCode] = useState(() => loadPrefs().userCode);
  const [qr, setQr] = useState<{ token: string; qrDataUrl: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [result, setResult] = useState<SetupDevice[] | null>(null);
  const [manualOpen, setManualOpen] = useState(false);
  const [manual, setManual] = useState('');
  const pollRef = useRef<number | undefined>(undefined);

  const startQr = async () => {
    setErr(null);
    setBusy(true);
    try {
      savePrefs({ userCode: userCode.trim() });
      const r = await api.setupQr(userCode.trim());
      setQr(r);
      setStep(2);
    } catch (e) {
      setErr(humanize((e as Error).message));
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
          setStep(3);
          if (r.syncError) setErr(`La vinculación funcionó, pero no pude bajar las luces: ${r.syncError}`);
          return;
        }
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
      setStep(3);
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
      setStep(3);
    } catch (e) {
      setErr(`JSON inválido o error del server: ${(e as Error).message}`);
    }
  };

  const Icon = STEPS[step].icon;

  return (
    <div className="mx-auto max-w-[560px]">
      <div className="mb-8 flex items-center justify-between">
        <div className="flex items-center gap-3">
          <span className="grid h-11 w-11 place-items-center rounded-2xl bg-amber text-amber-ink">
            <Icon size={22} />
          </span>
          <div>
            <div className="text-[11px] font-semibold uppercase tracking-[0.14em] text-muted">
              Paso {step + 1} de {STEPS.length}
            </div>
            <div className="text-[17px] font-bold">{STEPS[step].title}</div>
          </div>
        </div>
        {onClose && (
          <button onClick={onClose} className="text-[14px] font-semibold text-muted hover:text-ink">
            Cancelar
          </button>
        )}
      </div>
      <div className="mb-8 grid grid-cols-4 gap-1.5">
        {STEPS.map((s, i) => (
          <div key={s.key} className={`h-1.5 rounded-full transition-colors ${i <= step ? 'bg-amber' : 'bg-surface-3'}`} />
        ))}
      </div>

      <AnimatePresence mode="wait">
        <motion.div key={step} initial={{ opacity: 0, x: 24 }} animate={{ opacity: 1, x: 0 }} exit={{ opacity: 0, x: -24 }} transition={{ duration: 0.25 }}>
          {step === 0 && (
            <>
              <h1 className="mb-3 text-[36px] font-extrabold leading-[1.05] tracking-tight">Buscando luces en tu WiFi</h1>
              <p className="mb-6 text-[18px] leading-relaxed text-ink-2">
                Las lámparas Tuya avisan solas en la red local. Esto encuentra cuáles hay y en qué dirección están.
              </p>
              <ul className="mb-8 flex flex-col gap-2">
                {discovered.map((d) => (
                  <li key={d.id} className="flex items-center gap-3 rounded-2xl border border-line bg-surface px-4 py-3">
                    <span className="grid h-9 w-9 place-items-center rounded-full bg-surface-2 text-amber">
                      <Lightbulb size={18} />
                    </span>
                    <div className="min-w-0">
                      <div className="num font-mono text-[15px] font-semibold">{d.ip}</div>
                      <div className="truncate font-mono text-[12px] text-muted">
                        {d.id} · v{d.version}
                      </div>
                    </div>
                  </li>
                ))}
                {!discovered.length && (
                  <li className="flex items-center gap-3 rounded-2xl border border-dashed border-line-strong px-4 py-4 text-[15px] text-muted">
                    <span className="pulse h-2.5 w-2.5 rounded-full bg-warn" /> Escuchando… tardan hasta 20 segundos en aparecer.
                  </li>
                )}
              </ul>
              <p className="mb-6 text-[15px] leading-relaxed text-muted">
                Para manejarlas hace falta la <b className="text-ink-2">clave local</b> de cada una. Se la pedimos una sola vez a Smart Life, escaneando un QR desde tu celu. Después todo queda en tu red.
              </p>
              <Primary onClick={() => setStep(1)}>
                Siguiente <ArrowRight size={18} />
              </Primary>
              {hasSession && (
                <button onClick={sync} disabled={busy} className="mt-4 w-full text-center text-[15px] font-semibold text-amber disabled:opacity-40">
                  Ya vinculé antes: bajar las luces de nuevo
                </button>
              )}
            </>
          )}

          {step === 1 && (
            <>
              <h1 className="mb-3 text-[36px] font-extrabold leading-[1.05] tracking-tight">Tu código de usuario</h1>
              <p className="mb-6 text-[18px] leading-relaxed text-ink-2">Está dentro de la app Smart Life, en tu celu:</p>
              <ol className="mb-8 flex flex-col gap-3">
                {[
                  ['Yo', 'la pestaña de abajo a la derecha'],
                  ['⚙ Ajustes', 'el engranaje arriba a la derecha'],
                  ['Cuenta y seguridad', ''],
                  ['Código de usuario', 'un código corto tipo "AbC1234"'],
                ].map(([t, h], i) => (
                  <li key={t} className="flex items-center gap-4 rounded-2xl border border-line bg-surface px-4 py-3">
                    <span className="num grid h-8 w-8 shrink-0 place-items-center rounded-full bg-surface-2 font-display text-[15px] font-bold text-amber">{i + 1}</span>
                    <div>
                      <div className="text-[17px] font-semibold">{t}</div>
                      {h && <div className="text-[13px] text-muted">{h}</div>}
                    </div>
                  </li>
                ))}
              </ol>
              <input
                autoFocus
                className="num mb-4 w-full rounded-2xl border border-line-strong bg-surface px-5 py-4 text-center font-mono text-[26px] font-bold tracking-[0.12em] outline-none placeholder:text-muted/50 focus:border-amber"
                placeholder="AbC1234"
                autoCapitalize="off"
                autoCorrect="off"
                spellCheck={false}
                value={userCode}
                onChange={(e) => setUserCode(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && userCode.trim() && void startQr()}
              />
              <Primary disabled={!userCode.trim() || busy} onClick={startQr}>
                <QrCode size={18} /> Generar QR
              </Primary>
              <div className="mt-4 flex items-center justify-between">
                <button onClick={() => setStep(0)} className="flex items-center gap-1 text-[15px] font-semibold text-muted hover:text-ink">
                  <ArrowLeft size={16} /> Atrás
                </button>
                <button onClick={() => setManualOpen((v) => !v)} className="text-[15px] font-semibold text-muted hover:text-ink">
                  Ya tengo las claves
                </button>
              </div>
              {manualOpen && (
                <div className="mt-4 rounded-2xl border border-line bg-surface p-4">
                  <p className="mb-2 text-[13px] text-muted">Pegá un JSON con id, key y nombre por lámpara:</p>
                  <textarea
                    className="mb-3 h-28 w-full rounded-xl bg-surface-2 p-3 font-mono text-[13px] outline-none"
                    placeholder='[{"id":"eb…","key":"…","name":"Living"}]'
                    value={manual}
                    onChange={(e) => setManual(e.target.value)}
                  />
                  <button onClick={saveManual} className="rounded-full bg-surface-2 px-4 py-2 text-[14px] font-semibold hover:bg-surface-3">
                    Guardar claves
                  </button>
                </div>
              )}
            </>
          )}

          {step === 2 && (
            <>
              <h1 className="mb-3 text-[36px] font-extrabold leading-[1.05] tracking-tight">Escaneá con Smart Life</h1>
              <p className="mb-6 text-[18px] leading-relaxed text-ink-2">
                En la app: pestaña <b>Yo</b> → el ícono de <b>escáner</b> arriba a la derecha → apuntá acá → <b>Confirmar</b>.
              </p>
              <div className="mb-6 flex flex-col items-center">
                {qr && <img src={qr.qrDataUrl} alt="QR para vincular" className="h-[280px] w-[280px] rounded-3xl bg-white p-3 shadow-[var(--shadow)]" />}
                <p className="mt-5 flex items-center gap-2 text-[15px] text-muted">
                  <span className="pulse h-2.5 w-2.5 rounded-full bg-amber" /> Esperando que lo escanees…
                </p>
              </div>
              <button
                onClick={() => {
                  setQr(null);
                  setStep(1);
                }}
                className="flex w-full items-center justify-center gap-1 text-[15px] font-semibold text-muted hover:text-ink"
              >
                <ArrowLeft size={16} /> Volver
              </button>
            </>
          )}

          {step === 3 && (
            <>
              <h1 className="mb-3 text-[36px] font-extrabold leading-[1.05] tracking-tight">
                {result?.length ? 'Todo listo' : 'Vinculado, pero sin luces'}
              </h1>
              <p className="mb-6 text-[18px] leading-relaxed text-ink-2">
                {result?.length
                  ? 'Ya tenés las claves. De acá en más las lámparas se manejan directo por tu red, sin pasar por internet.'
                  : 'La sesión quedó guardada. Probá bajar las luces de nuevo.'}
              </p>
              <ul className="mb-8 flex flex-col gap-2">
                {result?.map((d) => (
                  <li key={d.id} className="flex items-center gap-3 rounded-2xl border border-line bg-surface px-4 py-3">
                    <span className={`grid h-9 w-9 place-items-center rounded-full ${d.hasKey ? 'bg-good/15 text-good' : 'bg-warn/15 text-warn'}`}>
                      <Check size={18} />
                    </span>
                    <div className="min-w-0">
                      <div className="text-[17px] font-semibold">{d.name}</div>
                      <div className="truncate font-mono text-[12px] text-muted">{d.id}</div>
                    </div>
                  </li>
                ))}
              </ul>
              {result?.length ? (
                <Primary onClick={onDone}>
                  Ir a las luces <ArrowRight size={18} />
                </Primary>
              ) : (
                <Primary disabled={busy} onClick={sync}>
                  Bajar las luces de nuevo
                </Primary>
              )}
            </>
          )}
        </motion.div>
      </AnimatePresence>

      {err && <p className="mt-5 rounded-2xl border border-danger/30 bg-danger/10 px-4 py-3 text-[15px] leading-snug text-danger">{err}</p>}
    </div>
  );
}

function Primary({ children, onClick, disabled }: { children: React.ReactNode; onClick: () => void; disabled?: boolean }) {
  return (
    <button
      type="button"
      disabled={disabled}
      onClick={onClick}
      className="flex w-full items-center justify-center gap-2 rounded-2xl bg-amber px-6 py-4 text-[18px] font-bold text-amber-ink transition-transform active:scale-[0.98] disabled:opacity-40"
    >
      {children}
    </button>
  );
}

function humanize(msg: string): string {
  if (/USERCODE_INCORRECT/i.test(msg)) return 'Ese código no existe. Revisalo en Smart Life: Yo → ⚙ → Cuenta y seguridad → Código de usuario.';
  return msg;
}
