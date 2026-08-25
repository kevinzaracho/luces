import { EventEmitter } from 'node:events';
import { encodeColour } from '../shared/colour.ts';
import { DEFAULT_PARTY, partyStore, type PartyConfig } from './config.ts';
import type { Light, LightManager } from './lights.ts';

const MIN_INTERVAL_MS = 200;
const MAX_INTERVAL_MS = 10_000;
const RESTORE_CODES = ['switch_led', 'switch', 'work_mode', 'bright_value_v2', 'bright_value', 'temp_value_v2', 'temp_value', 'colour_data_v2', 'colour_data'];

export function sanitizeParty(input: Partial<PartyConfig>, base: PartyConfig): PartyConfig {
  const c = { ...base, ...input };
  const num = (v: unknown, lo: number, hi: number, fb: number) => (typeof v === 'number' && Number.isFinite(v) ? Math.min(hi, Math.max(lo, Math.round(v))) : fb);
  return {
    intervalMs: num(c.intervalMs, MIN_INTERVAL_MS, MAX_INTERVAL_MS, DEFAULT_PARTY.intervalMs),
    hueMode: c.hueMode === 'palette' ? 'palette' : 'random',
    minHueDistance: num(c.minHueDistance, 10, 180, DEFAULT_PARTY.minHueDistance),
    palette: Array.isArray(c.palette) ? [...new Set(c.palette.map((h) => num(h, 0, 359, 0)))].slice(0, 24) : DEFAULT_PARTY.palette,
    paletteOrder: c.paletteOrder === 'shuffle' ? 'shuffle' : 'cycle',
    perLight: Boolean(c.perLight),
    fade: Boolean(c.fade),
    brightness: num(c.brightness, 1, 100, 100),
    saturation: num(c.saturation, 0, 100, 100),
    restoreOnStop: Boolean(c.restoreOnStop),
  };
}

function hueDistance(a: number, b: number): number {
  const d = Math.abs(a - b) % 360;
  return d > 180 ? 360 - d : d;
}

export class Party extends EventEmitter {
  readonly name = 'fiesta';
  config: PartyConfig;
  running = false;
  private manager: LightManager;
  private timer?: NodeJS.Timeout;
  private lastHue = new Map<string, number>();
  private paletteIdx = 0;
  private saved = new Map<string, Record<string, unknown>>();

  constructor(manager: LightManager) {
    super();
    this.manager = manager;
    this.config = partyStore.load();
  }

  status() {
    return { running: this.running, config: this.config };
  }

  update(input: Partial<PartyConfig>) {
    this.config = sanitizeParty(input, this.config);
    partyStore.save(this.config);
    if (this.running && this.config.palette.length === 0) this.config.hueMode = 'random';
    this.emit('change');
    return this.config;
  }

  start(input?: Partial<PartyConfig>) {
    if (input) this.update(input);
    if (this.running) return;
    this.running = true;
    this.saved.clear();
    for (const l of this.manager.lights.values()) {
      if (!l.online) continue;
      const snap: Record<string, unknown> = {};
      for (const code of RESTORE_CODES) if (code in l.state) snap[code] = l.state[code];
      this.saved.set(l.cfg.id, snap);
    }
    this.lastHue.clear();
    this.paletteIdx = 0;
    this.emit('change');
    this.emit('log', `fiesta: arranca (cada ${this.config.intervalMs} ms, ${this.config.hueMode})`);
    void this.tick(true);
  }

  async stop(restore = this.config.restoreOnStop) {
    if (!this.running) return;
    this.running = false;
    if (this.timer) clearTimeout(this.timer);
    this.timer = undefined;
    this.emit('change');
    this.emit('log', 'fiesta: termina');
    if (restore) {
      await Promise.allSettled(
        [...this.saved.entries()].map(([id, snap]) => {
          const l = this.manager.lights.get(id);
          if (!l || !l.online || !Object.keys(snap).length) return Promise.resolve();
          // El bulb toma el último DP del paquete como modo: si va colour_data junto con
          // work_mode=white queda en colour. Se manda solo lo que aplica al modo guardado.
          const white = snap.work_mode !== 'colour';
          const values: Record<string, unknown> = {};
          for (const [code, v] of Object.entries(snap)) {
            if (white && code.startsWith('colour_data')) continue;
            if (!white && (code.startsWith('bright_value') || code.startsWith('temp_value'))) continue;
            values[code] = v;
          }
          return l.set(values, 0);
        }),
      );
    }
    this.saved.clear();
  }

  private pickHue(id: string, groupHue?: number): number {
    if (groupHue !== undefined) return groupHue;
    const c = this.config;
    const last = this.lastHue.get(id);
    if (c.hueMode === 'palette' && c.palette.length) {
      if (c.paletteOrder === 'shuffle') {
        const options = c.palette.length > 1 && last !== undefined ? c.palette.filter((h) => h !== last) : c.palette;
        return options[Math.floor(Math.random() * options.length)];
      }
      const idx = this.paletteIdx++ % c.palette.length;
      return c.palette[idx];
    }
    if (last === undefined) return Math.floor(Math.random() * 360);
    // uniforme dentro del arco permitido (a más de minHueDistance del anterior)
    const arc = 360 - 2 * c.minHueDistance;
    const h = (last + c.minHueDistance + Math.random() * Math.max(1, arc)) % 360;
    return Math.round(hueDistance(h, last) < c.minHueDistance ? (last + 180) % 360 : h);
  }

  private async tick(first = false) {
    if (!this.running) return;
    const c = this.config;
    const lights = [...this.manager.lights.values()].filter((l) => l.online);
    const groupHue = c.perLight ? undefined : this.pickHue('__all__');
    if (!c.perLight) this.lastHue.set('__all__', groupHue!);
    const fadeMs = c.fade ? Math.max(0, Math.round(c.intervalMs * 0.85)) : 0;
    const jobs = lights.map((l: Light) => {
      const hue = this.pickHue(l.cfg.id, groupHue);
      this.lastHue.set(l.cfg.id, hue);
      const version = l.dpMap['24'] === 'colour_data_v2' || 'colour_data_v2' in l.state ? 'v2' : 'v1';
      const values: Record<string, unknown> = {
        [version === 'v2' ? 'colour_data_v2' : 'colour_data']: encodeColour(version, { h: hue, s: c.saturation / 100, v: c.brightness / 100 }),
      };
      if (first || l.state.work_mode !== 'colour') values.work_mode = 'colour';
      if (first || !l.state.switch_led) values.switch_led = true;
      return l.set(values, first ? 0 : fadeMs).catch((e: Error) => this.emit('log', `fiesta ${l.cfg.name}: ${e.message}`));
    });
    void Promise.allSettled(jobs);
    this.timer = setTimeout(() => void this.tick(), c.intervalMs);
  }
}
