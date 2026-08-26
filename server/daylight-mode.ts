import { EventEmitter } from 'node:events';
import { encodeColour } from '../shared/colour.ts';
import {
  DEFAULT_DAYLIGHT, cloudFromRadiation, evaluate, PHASE_LABEL, radiationConfidence,
  type DaylightConfig, type LightTarget, type SkyLight,
} from '../shared/daylight.ts';
import { solarPosition, sunTimes, type SunTimes } from '../shared/solar.ts';
import { daylightStore } from './config.ts';
import type { Light, LightManager } from './lights.ts';
import { WeatherCache, cloudAt, shortwaveAt, type Place, type WeatherSnapshot } from './weather.ts';

const MIN_INTERVAL_S = 20;
const MAX_INTERVAL_S = 900;
/** Umbrales para no repetir órdenes que no cambian nada (evita parpadeos y tráfico). */
const CCT_EPSILON_K = 20;
const BRIGHT_EPSILON_PCT = 0.8;

export type DaylightStatus = {
  running: boolean;
  config: DaylightConfig;
  sky: (SkyLight & { azimuth: number; at: number }) | null;
  target: LightTarget | null;
  sun: SunTimes | null;
  weather: WeatherSnapshot | null;
  weatherError: string | null;
  /** Nubosidad efectiva usada (0-1) y de dónde salió. */
  cloud: { value: number; source: 'radiacion' | 'pronostico' | 'sin datos' } | null;
  phaseLabel: string | null;
};

type Sent = { on: boolean; mode: 'white' | 'colour'; cct: number; brightness: number };

export function sanitizeDaylight(input: Partial<DaylightConfig>, base: DaylightConfig): DaylightConfig {
  const c = { ...base, ...input };
  const num = (v: unknown, lo: number, hi: number, fb: number) =>
    typeof v === 'number' && Number.isFinite(v) ? Math.min(hi, Math.max(lo, v)) : fb;
  const minBrightness = num(c.minBrightness, 1, 100, DEFAULT_DAYLIGHT.minBrightness);
  return {
    version: DEFAULT_DAYLIGHT.version,
    latitude: num(c.latitude, -90, 90, DEFAULT_DAYLIGHT.latitude),
    longitude: num(c.longitude, -180, 180, DEFAULT_DAYLIGHT.longitude),
    placeName: String(c.placeName ?? DEFAULT_DAYLIGHT.placeName).slice(0, 120),
    timezone: String(c.timezone ?? DEFAULT_DAYLIGHT.timezone).slice(0, 80),
    directWeight: num(c.directWeight, 0, 1, DEFAULT_DAYLIGHT.directWeight),
    useClouds: Boolean(c.useClouds),
    heavyClouds: Boolean(c.heavyClouds),
    extendedColour: Boolean(c.extendedColour),
    minBrightness,
    maxBrightness: num(c.maxBrightness, minBrightness, 100, DEFAULT_DAYLIGHT.maxBrightness),
    luxMin: num(c.luxMin, 0.1, 1000, DEFAULT_DAYLIGHT.luxMin),
    luxMax: num(c.luxMax, 100, 120_000, DEFAULT_DAYLIGHT.luxMax),
    nightBehaviour: c.nightBehaviour === 'apagar' || c.nightBehaviour === 'fiel' ? c.nightBehaviour : 'calido',
    nightCct: num(c.nightCct, 1700, 6500, DEFAULT_DAYLIGHT.nightCct),
    nightBrightness: num(c.nightBrightness, 1, 100, DEFAULT_DAYLIGHT.nightBrightness),
    nightLux: num(c.nightLux, 0.01, 500, DEFAULT_DAYLIGHT.nightLux),
    whiteMinK: num(c.whiteMinK, 1800, 4000, DEFAULT_DAYLIGHT.whiteMinK),
    whiteMaxK: num(c.whiteMaxK, 4500, 9000, DEFAULT_DAYLIGHT.whiteMaxK),
    intervalSec: num(c.intervalSec, MIN_INTERVAL_S, MAX_INTERVAL_S, DEFAULT_DAYLIGHT.intervalSec),
    transitionMs: num(c.transitionMs, 0, 60_000, DEFAULT_DAYLIGHT.transitionMs),
  };
}

/** Rango de un DP según la especificación que bajó la nube, con respaldo razonable. */
function range(light: Light, code: string, fallback: [number, number]): [number, number] {
  try {
    const v = JSON.parse(light.cfg.functions?.[code]?.values ?? '{}') as { min?: number; max?: number };
    if (typeof v.min === 'number' && typeof v.max === 'number') return [v.min, v.max];
  } catch {
    /* sin especificación */
  }
  return fallback;
}

export class Daylight extends EventEmitter {
  readonly name = 'luz natural';
  running = false;
  config: DaylightConfig;
  weatherError: string | null = null;

  private manager: LightManager;
  private weather = new WeatherCache();
  private timer?: NodeJS.Timeout;
  private sent = new Map<string, Sent>();
  /** Luces que apagó alguien más (Google Home, la app, la tecla): no se vuelven a prender solas. */
  private externallyOff = new Set<string>();
  private lastSky: (SkyLight & { azimuth: number; at: number }) | null = null;
  private lastTarget: LightTarget | null = null;
  private lastCloud: DaylightStatus['cloud'] = null;

  constructor(manager: LightManager) {
    super();
    this.manager = manager;
    this.config = daylightStore.load();
  }

  private get place(): Place {
    return {
      name: this.config.placeName,
      latitude: this.config.latitude,
      longitude: this.config.longitude,
      timezone: this.config.timezone,
    };
  }

  status(): DaylightStatus {
    const snap = this.weather.cached;
    return {
      running: this.running,
      config: this.config,
      sky: this.lastSky,
      target: this.lastTarget,
      sun: sunTimes(new Date(), this.config.latitude, this.config.longitude),
      weather: snap,
      weatherError: this.weatherError,
      cloud: this.lastCloud,
      phaseLabel: this.lastSky ? PHASE_LABEL[this.lastSky.phase] : null,
    };
  }

  async refreshWeather(force = false): Promise<WeatherSnapshot | null> {
    const snap = await this.weather.get(this.place, force);
    this.weatherError = this.weather.lastError;
    return snap;
  }

  update(input: Partial<DaylightConfig>): DaylightConfig {
    const before = this.config;
    this.config = sanitizeDaylight(input, this.config);
    daylightStore.save(this.config);
    if (before.latitude !== this.config.latitude || before.longitude !== this.config.longitude) {
      this.weather.invalidate();
      void this.refreshWeather(true).then(() => this.emit('change'));
    }
    this.sent.clear(); // que el próximo tick reafirme todo
    this.emit('change');
    if (this.running) this.reschedule();
    return this.config;
  }

  start(input?: Partial<DaylightConfig>) {
    if (input) this.update(input);
    if (this.running) return;
    this.running = true;
    this.sent.clear();
    this.externallyOff.clear();
    // El modo ajusta las luces que están prendidas; no prende la casa entera. Una luz
    // apagada se suma sola en cuanto alguien la prende (y toma el color al instante).
    for (const l of this.manager.lights.values()) {
      const isOn = Boolean(l.state.switch_led ?? l.state.switch ?? false);
      if (l.online && !isOn) this.externallyOff.add(l.cfg.id);
    }
    this.emit('change');
    this.emit('log', `luz natural: sigue el sol en ${this.config.placeName}`);
    void this.tick();
  }

  stop() {
    if (!this.running) return;
    this.running = false;
    if (this.timer) clearTimeout(this.timer);
    this.timer = undefined;
    this.sent.clear();
    this.externallyOff.clear();
    this.emit('change');
    this.emit('log', 'luz natural: apagada');
  }

  private reschedule() {
    if (this.timer) clearTimeout(this.timer);
    if (!this.running) return;
    this.timer = setTimeout(() => void this.tick(), this.config.intervalSec * 1000);
  }

  /** Nubosidad efectiva: la radiación pronosticada es mejor señal que el % de nubes. */
  private cloudNow(snap: WeatherSnapshot | null, at: number, elevation: number): DaylightStatus['cloud'] {
    if (!snap) return { value: 0, source: 'sin datos' };
    const forecast = cloudAt(snap, at) ?? snap.current.cloudCover / 100;
    const sw = shortwaveAt(snap, at);
    const fromRadiation = sw !== null ? cloudFromRadiation(sw, elevation) : null;
    if (fromRadiation === null) return { value: forecast, source: 'pronostico' };
    const confidence = radiationConfidence(elevation);
    return {
      value: confidence * fromRadiation + (1 - confidence) * forecast,
      source: confidence > 0.5 ? 'radiacion' : 'pronostico',
    };
  }

  private async tick() {
    if (!this.running) return;
    try {
      const snap = await this.refreshWeather();
      // Se apunta a dónde va a estar el sol a mitad del fundido, no a dónde está ahora.
      const at = Date.now() + this.config.transitionMs / 2;
      const pos = solarPosition(new Date(at), this.config.latitude, this.config.longitude);
      const cloud = this.cloudNow(snap, at, pos.elevation) ?? { value: 0, source: 'sin datos' as const };
      const { sky, target } = evaluate(pos.elevation, cloud.value, this.config);

      this.lastSky = { ...sky, azimuth: pos.azimuth, at };
      this.lastTarget = target;
      this.lastCloud = cloud;

      await this.apply(target);
      this.emit('change');
    } catch (e) {
      this.emit('log', `luz natural: ${(e as Error).message}`);
    } finally {
      this.reschedule();
    }
  }

  private async apply(target: LightTarget) {
    const jobs = [...this.manager.lights.values()]
      .filter((l) => l.online)
      .map((light) => {
        const id = light.cfg.id;
        const isOn = Boolean(light.state.switch_led ?? light.state.switch ?? false);
        const prev = this.sent.get(id);

        // Si la luz está apagada y no fui yo quien la apagó, la apagó alguien más: una
        // automatización de Google Home, la app o la tecla de la pared. No se vuelve a
        // prender sola; se retoma recién cuando alguien la prenda.
        if (!isOn && prev?.on) {
          this.externallyOff.add(id);
          this.sent.delete(id);
          this.emit('log', `luz natural: ${light.cfg.name} la apagaron por fuera, la dejo tranquila`);
          return Promise.resolve();
        }
        if (this.externallyOff.has(id)) {
          if (!isOn) return Promise.resolve();
          this.externallyOff.delete(id);
          this.emit('log', `luz natural: ${light.cfg.name} volvió a prenderse, retomo`);
        }
        const changed =
          !prev ||
          prev.on !== target.on ||
          prev.mode !== target.mode ||
          Math.abs(prev.cct - target.renderedCct) >= CCT_EPSILON_K ||
          Math.abs(prev.brightness - target.brightness) >= BRIGHT_EPSILON_PCT;
        if (!changed) return Promise.resolve();

        const values = this.valuesFor(light, target);
        this.sent.set(id, {
          on: target.on,
          mode: target.mode,
          cct: target.renderedCct,
          brightness: target.brightness,
        });
        return light
          .set(values, this.config.transitionMs)
          .catch((e: Error) => this.emit('log', `luz natural ${light.cfg.name}: ${e.message}`));
      });
    await Promise.allSettled(jobs);
  }

  private valuesFor(light: Light, target: LightTarget): Record<string, unknown> {
    const codes = new Set([...Object.values(light.dpMap), ...Object.keys(light.state)]);
    const power = ['switch_led', 'switch', 'led_switch'].find((c) => codes.has(c)) ?? 'switch_led';
    if (!target.on) return { [power]: false };

    const values: Record<string, unknown> = { [power]: true };
    const v2 = codes.has('bright_value_v2') || codes.has('colour_data_v2');
    if (target.mode === 'colour' && target.hsv) {
      if (codes.has('work_mode')) values.work_mode = 'colour';
      values[v2 ? 'colour_data_v2' : 'colour_data'] = encodeColour(v2 ? 'v2' : 'v1', target.hsv);
      return values;
    }
    if (codes.has('work_mode')) values.work_mode = 'white';
    const brightCode = v2 ? 'bright_value_v2' : 'bright_value';
    const tempCode = v2 ? 'temp_value_v2' : 'temp_value';
    const [bMin, bMax] = range(light, brightCode, v2 ? [10, 1000] : [25, 255]);
    const [tMin, tMax] = range(light, tempCode, v2 ? [0, 1000] : [0, 255]);
    values[brightCode] = Math.round(bMin + ((bMax - bMin) * target.brightness) / 100);
    const t = (target.renderedCct - this.config.whiteMinK) / (this.config.whiteMaxK - this.config.whiteMinK);
    values[tempCode] = Math.round(tMin + (tMax - tMin) * Math.min(1, Math.max(0, t)));
    return values;
  }

  /** Curva del día para el gráfico: qué va a hacer la luz en las próximas 24 h. */
  preview(stepMinutes = 15, hours = 24): { at: number; cct: number; brightness: number; elevation: number; illuminance: number; on: boolean }[] {
    const snap = this.weather.cached;
    const out = [];
    // Se alinea a la hora en punto para que el gráfico tenga marcas en horas redondas
    // y no se mueva en cada refresco.
    const start = Math.floor((Date.now() - 2 * 3_600_000) / 3_600_000) * 3_600_000;
    for (let i = 0; i <= (hours * 60) / stepMinutes; i++) {
      const at = start + i * stepMinutes * 60_000;
      const pos = solarPosition(new Date(at), this.config.latitude, this.config.longitude);
      const cloud = this.config.useClouds ? (this.cloudNow(snap, at, pos.elevation)?.value ?? 0) : 0;
      const { sky, target } = evaluate(pos.elevation, cloud, this.config);
      out.push({
        at,
        cct: target.renderedCct,
        brightness: target.on ? target.brightness : 0,
        elevation: pos.elevation,
        illuminance: sky.illuminance,
        on: target.on,
      });
    }
    return out;
  }
}
