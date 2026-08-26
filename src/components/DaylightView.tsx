import { AnimatePresence, motion } from 'motion/react';
import { ArrowLeft, Compass, Droplets, MapPin, RefreshCw, Search, Sunrise, Sunset, Thermometer, Wind } from 'lucide-react';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { api } from '../api.ts';
import { cctToHsv } from '../../shared/cct.ts';
import { hsvToHex } from '../lib/light.ts';
import type { DaylightConfig, DaylightStatus, Place, PreviewPoint } from '../types.ts';
import { DayCurve, formatLux } from './DayCurve.tsx';
import { Field, Segmented, Sheet, Slider, Toggle } from './ui.tsx';
import { WeatherIcon, describeWeather } from './WeatherIcon.tsx';

const AMBIENTE = { minBrightness: 45, nightBrightness: 60, luxMin: 30, luxMax: 8000, nightLux: 15 };
const FIEL = { minBrightness: 2, nightBrightness: 4, luxMin: 10, luxMax: 10_000, nightLux: 3 };
const matches = (cfg: DaylightConfig, p: typeof AMBIENTE) =>
  cfg.minBrightness === p.minBrightness && cfg.nightBrightness === p.nightBrightness && cfg.luxMin === p.luxMin;

const DIRECT_OPTIONS = [
  { value: 0, label: 'Nada', hint: 'ventana sin sol directo' },
  { value: 0.5, label: 'Algo', hint: 'lo habitual' },
  { value: 1, label: 'Mucho', hint: 'ventana de cara al sol' },
];

export function DaylightView({ status, onClose, attribution }: { status: DaylightStatus; onClose: () => void; attribution: { text: string; url: string } }) {
  const [preview, setPreview] = useState<PreviewPoint[]>([]);
  const [settings, setSettings] = useState(false);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const cfg = status.config;

  const loadPreview = useCallback(async () => {
    try {
      setPreview((await api.daylightPreview(15)).points);
    } catch (e) {
      setErr((e as Error).message);
    }
  }, []);

  useEffect(() => {
    void loadPreview();
  }, [loadPreview, cfg]);

  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 30_000);
    return () => clearInterval(t);
  }, []);

  const tz = cfg.timezone;
  const time = useMemo(() => new Intl.DateTimeFormat('es-AR', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23', timeZone: tz }), [tz]);
  const weekday = useMemo(() => new Intl.DateTimeFormat('es-AR', { weekday: 'short', timeZone: tz }), [tz]);
  const fmt = (ms: number | null | undefined) => (typeof ms === 'number' ? time.format(new Date(ms)) : '—');

  const toggle = async () => {
    setBusy(true);
    setErr(null);
    try {
      if (status.running) await api.daylightStop();
      else await api.daylightStart();
    } catch (e) {
      setErr((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const w = status.weather;
  const sky = status.sky;
  const target = status.target;
  const colour = target ? hsvToHex({ ...cctToHsv(target.renderedCct, target.renderedCct >= 4000), v: 1 }) : 'var(--amber)';
  const cond = w ? describeWeather(w.current.weatherCode) : null;

  return (
    <div className="mx-auto max-w-[860px]">
      <header className="mb-6 flex items-center justify-between gap-3">
        <button onClick={onClose} className="flex items-center gap-1.5 text-[15px] font-semibold text-muted hover:text-ink">
          <ArrowLeft size={17} /> Luces
        </button>
        <button onClick={() => setSettings(true)} className="text-[15px] font-semibold text-muted hover:text-ink">
          Ajustes
        </button>
      </header>

      <section className="relative mb-4 overflow-hidden rounded-card border border-line bg-surface p-5 sm:p-6">
        <div
          aria-hidden
          className="pointer-events-none absolute -right-24 -top-28 h-80 w-80 rounded-full transition-opacity duration-1000"
          style={{ background: `radial-gradient(closest-side, ${colour}, transparent 70%)`, opacity: status.running ? 0.3 : 0.08 }}
        />
        <div className="relative">
          <p className="mb-1 flex items-center gap-1.5 text-[13px] text-muted">
            <MapPin size={13} /> {cfg.placeName}
          </p>
          <h1 className="text-[34px] font-extrabold leading-none tracking-tight">Luz natural</h1>
          <p className="mt-2 max-w-[52ch] text-[15px] leading-relaxed text-ink-2">
            Las lámparas siguen al sol y al clima de afuera: calculan dónde está el sol, cuánta luz deja pasar el cielo y de qué color es.
            Ajusta las que estén prendidas; si prendés una, toma el color al toque.
          </p>

          <div className="mt-5 flex flex-wrap items-center gap-4">
            <button
              onClick={toggle}
              disabled={busy}
              className={`rounded-2xl px-6 py-3.5 text-[17px] font-bold transition-transform active:scale-[0.98] disabled:opacity-50 ${
                status.running ? 'bg-surface-3 text-ink' : 'bg-amber text-amber-ink'
              }`}
            >
              {status.running ? 'Parar' : 'Que siga al sol'}
            </button>
            {status.running && sky && target && (
              <div className="flex items-center gap-3">
                <span className="h-11 w-11 shrink-0 rounded-full border border-line-strong" style={{ background: colour, opacity: Math.max(0.25, target.brightness / 100) }} />
                <div>
                  <div className="text-[17px] font-bold leading-tight">{status.phaseLabel}</div>
                  <div className="num text-[13px] text-muted">
                    {Math.round(target.renderedCct)} K · {Math.round(target.brightness)}% · sol {sky.elevation.toFixed(1)}°
                  </div>
                </div>
              </div>
            )}
          </div>
          {err && <p className="mt-3 text-[13px] text-danger">{err}</p>}
        </div>
      </section>

      <section className="mb-4 rounded-card border border-line bg-surface p-5">
        <h2 className="mb-1 text-[19px] font-bold">El día, hora por hora</h2>
        <p className="mb-4 text-[13px] text-muted">Alto: brillo de la lámpara. Color: el color que va a tener.</p>
        <DayCurve points={preview} sun={status.sun} timezone={tz} nowMs={now} />
      </section>

      <div className="mb-4 grid gap-4 sm:grid-cols-2">
        <section className="rounded-card border border-line bg-surface p-5">
          <div className="mb-4 flex items-start justify-between">
            <h2 className="text-[19px] font-bold">Ahora afuera</h2>
            <button
              onClick={async () => {
                setBusy(true);
                await api.refreshWeather().catch(() => {});
                setBusy(false);
              }}
              className="rounded-full bg-surface-2 p-2 text-muted hover:text-ink"
              aria-label="Actualizar clima"
            >
              <RefreshCw size={15} className={busy ? 'animate-spin' : ''} />
            </button>
          </div>
          {w && cond ? (
            <>
              <div className="mb-4 flex items-center gap-4">
                <cond.Icon size={46} className="shrink-0 text-amber-soft" />
                <div>
                  <div className="num text-[34px] font-extrabold leading-none">{Math.round(w.current.temperature)}°</div>
                  <div className="text-[15px] text-ink-2">{cond.es}</div>
                </div>
              </div>
              <dl className="grid grid-cols-2 gap-x-4 gap-y-2 text-[13px]">
                <Stat icon={<Thermometer size={13} />} label="Sensación" value={`${Math.round(w.current.apparentTemperature)}°`} />
                <Stat icon={<Droplets size={13} />} label="Humedad" value={`${w.current.humidity}%`} />
                <Stat icon={<Wind size={13} />} label="Viento" value={`${Math.round(w.current.windSpeed)} km/h`} />
                <Stat
                  icon={<Compass size={13} />}
                  label="Nubes"
                  value={status.cloud ? `${Math.round(status.cloud.value * 100)}%` : `${w.current.cloudCover}%`}
                />
              </dl>
              {sky && (
                <p className="mt-4 border-t border-line pt-3 text-[13px] leading-relaxed text-muted">
                  Llegan <span className="num font-semibold text-ink-2">{formatLux(sky.illuminance)}</span>; con cielo despejado serían{' '}
                  <span className="num">{formatLux(sky.clearIlluminance)}</span>.
                  {status.cloud?.source === 'radiacion' && ' Nubosidad medida por la radiación pronosticada.'}
                </p>
              )}
            </>
          ) : (
            <p className="text-[15px] text-muted">{status.weatherError ?? 'Buscando el clima…'}</p>
          )}
        </section>

        <section className="rounded-card border border-line bg-surface p-5">
          <h2 className="mb-4 text-[19px] font-bold">El sol hoy</h2>
          <dl className="flex flex-col gap-2.5 text-[15px]">
            <SunRow icon={<Sunrise size={16} className="text-amber" />} label="Sale" value={fmt(status.sun?.sunrise)} />
            <SunRow label="Hora dorada" value={`${fmt(status.sun?.sunrise)} – ${fmt(status.sun?.goldenMorning)}`} muted />
            <SunRow label="Mediodía solar" value={fmt(status.sun?.solarNoon)} muted />
            <SunRow label="Hora dorada" value={`${fmt(status.sun?.goldenEvening)} – ${fmt(status.sun?.sunset)}`} muted />
            <SunRow icon={<Sunset size={16} className="text-amber" />} label="Se pone" value={fmt(status.sun?.sunset)} />
            <SunRow label="Hora azul" value={`${fmt(status.sun?.sunset)} – ${fmt(status.sun?.civilDusk)}`} muted />
            <SunRow label="Noche cerrada" value={fmt(status.sun?.nauticalDusk)} muted />
          </dl>
          {sky && (
            <p className="mt-4 border-t border-line pt-3 text-[13px] text-muted">
              Ahora el sol está a <span className="num text-ink-2">{sky.elevation.toFixed(1)}°</span> sobre el horizonte, azimut{' '}
              <span className="num text-ink-2">{Math.round(sky.azimuth)}°</span>.
            </p>
          )}
        </section>
      </div>

      {w && (
        <section className="mb-4 rounded-card border border-line bg-surface p-5">
          <h2 className="mb-4 text-[19px] font-bold">Próximas horas</h2>
          <div className="flex gap-2 overflow-x-auto pb-1 [scrollbar-width:none]">
            {w.hourly.filter((h) => h.time >= now - 3_600_000).slice(0, 16).map((h) => (
              <div key={h.time} className="flex min-w-[70px] shrink-0 flex-col items-center gap-1.5 rounded-2xl bg-surface-2 px-2 py-3">
                <span className="num text-[12px] text-muted">{time.format(new Date(h.time))}</span>
                <WeatherIcon code={h.weatherCode} size={20} className="text-amber-soft" />
                <span className="num text-[15px] font-bold">{Math.round(h.temperature)}°</span>
                <span className="num text-[11px] text-muted">{h.cloudCover}% nub</span>
              </div>
            ))}
          </div>
        </section>
      )}

      {w && (
        <section className="mb-4 rounded-card border border-line bg-surface p-5">
          <h2 className="mb-4 text-[19px] font-bold">Próximos días</h2>
          <ul className="flex flex-col gap-2">
            {w.daily.map((d) => (
              <li key={d.date} className="flex items-center gap-4 rounded-2xl bg-surface-2 px-4 py-3">
                <span className="w-12 text-[15px] font-semibold capitalize">{weekday.format(new Date(d.date))}</span>
                <WeatherIcon code={d.weatherCode} size={20} className="shrink-0 text-amber-soft" />
                <span className="flex-1 truncate text-[14px] text-ink-2">{describeWeather(d.weatherCode).es}</span>
                {d.precipitationProbabilityMax != null && d.precipitationProbabilityMax > 5 && (
                  <span className="num text-[13px] text-cool">{d.precipitationProbabilityMax}%</span>
                )}
                <span className="num text-[15px]">
                  <span className="font-bold">{Math.round(d.tempMax)}°</span> <span className="text-muted">{Math.round(d.tempMin)}°</span>
                </span>
              </li>
            ))}
          </ul>
        </section>
      )}

      <p className="pb-4 text-center text-[12px] text-muted">
        <a href={attribution.url} target="_blank" rel="noreferrer" className="hover:text-ink-2">
          {attribution.text}
        </a>
      </p>

      <DaylightSettings open={settings} onClose={() => setSettings(false)} cfg={cfg} />
    </div>
  );
}

function Stat({ icon, label, value }: { icon: React.ReactNode; label: string; value: string }) {
  return (
    <div className="flex items-center gap-2">
      <span className="text-muted">{icon}</span>
      <dt className="text-muted">{label}</dt>
      <dd className="num ml-auto font-semibold">{value}</dd>
    </div>
  );
}

function SunRow({ icon, label, value, muted }: { icon?: React.ReactNode; label: string; value: string; muted?: boolean }) {
  return (
    <div className="flex items-center gap-2">
      {icon ?? <span className="w-4" />}
      <dt className={muted ? 'text-muted' : 'font-semibold'}>{label}</dt>
      <dd className={`num ml-auto ${muted ? 'text-muted' : 'font-semibold'}`}>{value}</dd>
    </div>
  );
}

function DaylightSettings({ open, onClose, cfg }: { open: boolean; onClose: () => void; cfg: DaylightConfig }) {
  const [query, setQuery] = useState('');
  const [places, setPlaces] = useState<Place[]>([]);
  const [searching, setSearching] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  const esAmbiente = matches(cfg, AMBIENTE);
  const esFiel = matches(cfg, FIEL);

  const patch = async (p: Partial<DaylightConfig>) => {
    try {
      await api.daylightUpdate(p);
      setErr(null);
    } catch (e) {
      setErr((e as Error).message);
    }
  };

  const search = async () => {
    if (query.trim().length < 2) return;
    setSearching(true);
    setErr(null);
    try {
      setPlaces((await api.places(query.trim())).results);
    } catch (e) {
      setErr((e as Error).message);
    } finally {
      setSearching(false);
    }
  };

  return (
    <Sheet open={open} onClose={onClose} title="Luz natural">
      <Field label="Dónde estás" hint="Se usa para calcular el sol y buscar el clima. Sólo se mandan las coordenadas redondeadas a ~1 km.">
        <div className="mb-2 rounded-2xl bg-surface-2 px-4 py-3">
          <div className="text-[15px] font-semibold">{cfg.placeName}</div>
          <div className="num text-[12px] text-muted">
            {cfg.latitude.toFixed(2)}, {cfg.longitude.toFixed(2)} · {cfg.timezone}
          </div>
        </div>
        <div className="flex gap-2">
          <input
            className="flex-1 rounded-2xl bg-surface-2 px-4 py-3 text-[15px] outline-none"
            placeholder="Buscar una ciudad…"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => e.key === 'Enter' && void search()}
          />
          <button onClick={search} disabled={searching} className="rounded-2xl bg-surface-2 px-4 hover:bg-surface-3 disabled:opacity-40" aria-label="Buscar">
            <Search size={17} className={searching ? 'animate-pulse' : ''} />
          </button>
        </div>
        <AnimatePresence>
          {places.length > 0 && (
            <motion.ul initial={{ opacity: 0, height: 0 }} animate={{ opacity: 1, height: 'auto' }} exit={{ opacity: 0, height: 0 }} className="mt-2 flex flex-col gap-1 overflow-hidden">
              {places.map((p) => (
                <li key={`${p.latitude},${p.longitude}`}>
                  <button
                    onClick={() => {
                      void patch({
                        latitude: p.latitude,
                        longitude: p.longitude,
                        timezone: p.timezone,
                        placeName: [p.name, p.admin1, p.country].filter(Boolean).join(', '),
                      });
                      setPlaces([]);
                      setQuery('');
                    }}
                    className="w-full rounded-xl bg-surface-2 px-4 py-2.5 text-left text-[14px] hover:bg-surface-3"
                  >
                    <span className="font-semibold">{p.name}</span>
                    <span className="text-muted"> · {[p.admin1, p.country].filter(Boolean).join(', ')}</span>
                  </button>
                </li>
              ))}
            </motion.ul>
          )}
        </AnimatePresence>
      </Field>

      <Field label="Sol directo" hint="Cuánto sol entra por la ventana. Con mucho, los atardeceres se ven dorados; con nada, la luz sigue al cielo y al caer el sol se vuelve azulada.">
        <div className="grid grid-cols-3 gap-2">
          {DIRECT_OPTIONS.map((o) => (
            <button
              key={o.value}
              onClick={() => void patch({ directWeight: o.value })}
              className={`rounded-2xl px-3 py-3 text-left ${Math.abs(cfg.directWeight - o.value) < 0.01 ? 'bg-amber text-amber-ink' : 'bg-surface-2 text-ink-2 hover:bg-surface-3'}`}
            >
              <div className="text-[15px] font-semibold">{o.label}</div>
              <div className={`text-[11px] ${Math.abs(cfg.directWeight - o.value) < 0.01 ? 'text-amber-ink/75' : 'text-muted'}`}>{o.hint}</div>
            </button>
          ))}
        </div>
      </Field>

      <Field label="De noche" hint="Afuera no hay luz: podés dejar un resplandor cálido, seguir al cielo (queda azulado y tenue) o apagar.">
        <Segmented
          value={cfg.nightBehaviour}
          options={[
            { value: 'calido' as const, label: 'Cálido' },
            { value: 'fiel' as const, label: 'Fiel' },
            { value: 'apagar' as const, label: 'Apagar' },
          ]}
          onChange={(nightBehaviour) => void patch({ nightBehaviour })}
        />
      </Field>

      <Field label="Clima">
        <div className="flex flex-col gap-2">
          <Row label="Tener en cuenta las nubes" hint="Si está nublado, oscurece y enfría el color, como afuera.">
            <Toggle checked={cfg.useClouds} onChange={(useClouds) => void patch({ useClouds })} />
          </Row>
          <Row label="Nubes espesas" hint="Para cielos de tormenta bien oscuros.">
            <Toggle checked={cfg.heavyClouds} onChange={(heavyClouds) => void patch({ heavyClouds })} />
          </Row>
          <Row label="Usar color fuera del blanco" hint="Sólo para naranjas bien saturados del amanecer. En estos focos el modo color apaga los LEDs blancos y mezcla con R+G+B: da 13 veces menos luz y vira a violeta. Los celestes pálidos van siempre por el canal blanco.">
            <Toggle checked={cfg.extendedColour} onChange={(extendedColour) => void patch({ extendedColour })} />
          </Row>
        </div>
      </Field>

      <Field
        label="Qué hace el brillo"
        hint="El color sigue al cielo siempre. Esto decide si el brillo también, o si se queda en un rango con el que se puede ver adentro."
      >
        <div className="grid grid-cols-2 gap-2">
          <button
            onClick={() => void patch(AMBIENTE)}
            className={`rounded-2xl px-4 py-3 text-left ${esAmbiente ? 'bg-amber text-amber-ink' : 'bg-surface-2 text-ink-2 hover:bg-surface-3'}`}
          >
            <div className="text-[15px] font-semibold">Ambiente</div>
            <div className={`text-[11px] leading-snug ${esAmbiente ? 'text-amber-ink/75' : 'text-muted'}`}>para usar el cuarto</div>
          </button>
          <button
            onClick={() => void patch(FIEL)}
            className={`rounded-2xl px-4 py-3 text-left ${esFiel ? 'bg-amber text-amber-ink' : 'bg-surface-2 text-ink-2 hover:bg-surface-3'}`}
          >
            <div className="text-[15px] font-semibold">Fiel</div>
            <div className={`text-[11px] leading-snug ${esFiel ? 'text-amber-ink/75' : 'text-muted'}`}>de noche casi no ilumina</div>
          </button>
        </div>
      </Field>

      <Field
        label="Extremo cálido del foco"
        hint="El foco recibe un número abstracto, no kelvin: cada fabricante lo mapea distinto. La publicación de estos dice 3000 K, los genéricos parecidos suelen ser 2700 K. Cambia el número que se muestra, no la luz."
      >
        <Segmented
          value={String(cfg.whiteMinK) as '2700' | '3000'}
          options={[
            { value: '2700' as const, label: '2700 K' },
            { value: '3000' as const, label: '3000 K' },
          ]}
          onChange={(v) => void patch({ whiteMinK: Number(v) })}
        />
      </Field>

      <Field label="Límites de brillo" hint="El mínimo manda cuando afuera está oscuro; el de la noche, cuando ya no queda nada de luz.">
        <div className="flex flex-col gap-4">
          <Slider label="Mínimo" value={cfg.minBrightness} gradient="linear-gradient(90deg, var(--surface-3), #fff)" onChange={(v) => void patch({ minBrightness: Math.max(1, v) })} />
          <Slider label="De noche" value={cfg.nightBrightness} gradient="linear-gradient(90deg, var(--surface-3), #ffd79a)" onChange={(v) => void patch({ nightBrightness: Math.max(1, v) })} />
          <Slider label="Máximo" value={cfg.maxBrightness} gradient="linear-gradient(90deg, var(--surface-3), #fff)" onChange={(v) => void patch({ maxBrightness: Math.max(cfg.minBrightness, v) })} />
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
        {hint && <div className="text-[12px] leading-snug text-muted">{hint}</div>}
      </div>
      {children}
    </div>
  );
}
